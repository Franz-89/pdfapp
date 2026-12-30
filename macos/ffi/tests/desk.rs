//! What Swift relies on when it uses a desk. What a desk does has its own tests, in `pdfapp-desk`.
//!
//! There is no worker here, so the files are photos, read by a false macOS.

use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::{self, ThreadId};
use std::time::Duration;

use pdfapp_ffi::*;
use tempfile::TempDir;

struct FalsePhotos;

impl PhotoReader for FalsePhotos {
    fn size(&self, photo: String) -> Result<PageSize, PhotoError> {
        if photo.ends_with("bad.heic") {
            return Err(PhotoError::Damaged);
        }
        Ok(PageSize {
            width: 30.0,
            height: 40.0,
        })
    }

    fn draw(&self, photo: String, max_pixels: u32) -> Result<Bitmap, PhotoError> {
        // "short.heic" says it has more pixels than it gives.
        let rows = if photo.ends_with("short.heic") { 1 } else { 2 };
        Ok(Bitmap {
            width: max_pixels,
            height: 2,
            rgba: vec![9; (max_pixels * rows * 4) as usize],
        })
    }

    fn convert(&self, _photo: String, _jpeg: String) -> Result<(), PhotoError> {
        Err(PhotoError::CannotWrite)
    }
}

/// Tells on which thread it was called.
struct Bell(Mutex<Sender<ThreadId>>);

impl Waker for Bell {
    fn wake(&self) {
        let _ = self.0.lock().unwrap().send(thread::current().id());
    }
}

struct Window {
    app: Arc<DeskApp>,
    desk: Arc<Desk>,
    wakes: Receiver<ThreadId>,
    _folder: TempDir,
}

type Make = fn(String, String, Language, Option<Arc<dyn PhotoReader>>) -> Arc<DeskApp>;

fn window(make: Make, photos: Option<Arc<dyn PhotoReader>>) -> Window {
    let folder = tempfile::tempdir().unwrap();
    let settings = folder.path().join("settings.json").display().to_string();
    let app = make("/no/worker".to_owned(), settings, Language::English, photos);
    let (sender, wakes) = channel();
    let desk = app.open_desk(Arc::new(Bell(Mutex::new(sender))));
    Window {
        app,
        desk,
        wakes,
        _folder: folder,
    }
}

impl Window {
    /// Until there is nothing to do. What is new meanwhile is put together.
    fn settle(&self) -> News {
        let mut all = self.desk.news();
        while self.app.work(30) || self.wakes.try_iter().count() > 0 {
            self.desk.pump();
            let news = self.desk.news();
            all.changes.files |= news.changes.files;
            all.changes.previews |= news.changes.previews;
            all.events.extend(news.events);
            all.drawn.extend(news.drawn);
            all.not_drawn.extend(news.not_drawn);
        }
        all
    }

    fn add(&self, names: &[&str]) -> News {
        let paths = names.iter().map(|name| format!("/files/{name}")).collect();
        self.desk.add_files(paths, None);
        self.settle()
    }
}

#[test]
fn the_app_is_woken_from_another_thread_and_answers_on_its_own() {
    let window = window(DeskApp::new, Some(Arc::new(FalsePhotos)));
    window
        .desk
        .add_files(vec!["/files/a.heic".to_owned()], None);
    let is_ready = || {
        let shown = window.desk.shown();
        let file = shown.first().and_then(|&id| window.desk.file(id));
        file.is_some_and(|file| file.state == FileState::Ready)
    };
    while !is_ready() {
        let from = window.wakes.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_ne!(from, thread::current().id());
        window.desk.pump();
    }
    let changes = window.desk.news().changes;
    assert!(changes.files && changes.details && changes.options && !changes.progress);
    assert_eq!(window.desk.news(), News::default(), "told once");
}

#[test]
fn on_a_wrong_thread_everything_fails_at_once() {
    let window = window(DeskApp::by_hand, None);
    let (app, desk) = (window.app.clone(), window.desk.clone());
    let elsewhere = |act: Box<dyn FnOnce() + Send>| thread::spawn(act).join().is_err();
    let desks: [fn(&Desk); 3] = [
        |desk| desk.pump(),
        |desk| assert_eq!(desk.stage(), Stage::Tools),
        |desk| desk.add_files(vec!["/files/a.pdf".to_owned()], None),
    ];
    for act in desks {
        let desk = desk.clone();
        assert!(elsewhere(Box::new(move || act(&desk))));
    }
    assert!(elsewhere(Box::new(move || assert!(!app.work(0)))));
    // Letting it go there is no mistake: Swift may do it anywhere.
    assert!(!elsewhere(Box::new(move || drop(desk))));
    assert_eq!(window.desk.stage(), Stage::Tools, "it still works here");
}

#[test]
fn photos_go_from_the_desk_to_the_options_and_back() {
    let window = window(DeskApp::by_hand, Some(Arc::new(FalsePhotos)));
    let news = window.add(&["a.heic", "bad.heic", "notes.txt"]);
    let DeskEvent::Skipped { message } = &news.events[0] else {
        panic!("a text is left out: {:?}", news.events);
    };
    assert!(message.starts_with("1 file"), "{message}");
    let desk = &window.desk;
    let shown = desk.shown();
    let file = |at: usize| desk.file(shown[at]).unwrap();
    assert_eq!((file(0).name.as_str(), file(0).number), ("a.heic", None));
    assert_eq!(file(0).size.unwrap().height, 40.0);
    assert_eq!(Path::new(&file(1).path), Path::new("/files/bad.heic"));
    assert_eq!(file(1).state, FileState::Failed);
    assert_eq!(desk.title().title, "2 files");

    desk.search_for("IMAGES".to_owned());
    let found = desk.offered_tools();
    assert_eq!(found[0].title, None);
    desk.choose("no-such-tool".to_owned());
    assert_eq!(desk.stage(), Stage::Tools);
    desk.choose(found[0].tools[0].id.clone());
    assert_eq!((desk.stage(), desk.search().as_str()), (Stage::Options, ""));
    assert_eq!(desk.tool().unwrap().id, "images-to-pdf");
    assert_eq!(file(1).number, Some(2), "their order matters now");
    assert_eq!(desk.notes()[0].kind, AdviceKind::Failed);
    assert!(desk.accepted_kinds().images && !desk.accepted_kinds().pdf);

    desk.remove(vec![shown[1]]);
    window.settle();
    assert_eq!(desk.undo_name().as_deref(), Some("Remove"));
    desk.undo();
    window.settle();
    assert_eq!(desk.files_to_select(), [shown[1]]);
    let said = desk.shift(vec![shown[1]], false);
    assert_eq!(said.as_deref(), Some("Position 1 of 2"));
    assert_eq!(desk.shown(), [shown[1], shown[0]]);
}

#[test]
fn options_are_shown_with_their_control_and_changed_by_what_is_typed() {
    let window = window(DeskApp::by_hand, None);
    let desk = &window.desk;
    let control = |key: &str| {
        let options = desk.options();
        let option = options.into_iter().find(|option| option.key == key);
        option.map(|option| (option.control, option.problem))
    };
    desk.choose("split".to_owned());
    desk.type_option("ranges".to_owned(), "3-1".to_owned());
    let Some((OptionControl::Pages { typed }, Some(_))) = control("ranges") else {
        panic!("a range written backwards is a problem");
    };
    assert_eq!(typed, "3-1");
    desk.choose_option("mode".to_owned(), "every".to_owned());
    assert!(control("ranges").is_none());
    let Some((OptionControl::Number { min, typed, .. }, None)) = control("every") else {
        panic!("how many pages is a number");
    };
    assert_eq!((min, typed.as_str()), (1, "1"));
    desk.type_option("every".to_owned(), "many".to_owned());
    let Some((OptionControl::Number { typed, .. }, Some(_))) = control("every") else {
        panic!("a word is not a number");
    };
    assert_eq!(typed, "many");

    desk.go_back();
    desk.choose("protect".to_owned());
    let key = desk.options()[0].key.clone();
    desk.type_option(key.clone(), "secret".to_owned());
    let typed = control(&key);
    assert!(matches!(typed, Some((OptionControl::Password { typed }, _)) if typed == "secret"));
}

#[test]
fn a_picture_is_not_copied_and_lasts_as_long_as_it_is_held() {
    let window = window(DeskApp::by_hand, Some(Arc::new(FalsePhotos)));
    window.add(&["a.heic", "short.heic"]);
    let desk = &window.desk;
    let of = |file| PreviewRequest {
        file,
        page: 0,
        pixels: preview_pixels(200.0),
    };
    let wanted: Vec<_> = desk.shown().into_iter().map(of).collect();
    desk.want_previews(wanted.clone());
    let news = window.settle();
    assert!(news.changes.previews);
    assert_eq!(news.drawn, wanted[..1]);
    assert_eq!(news.not_drawn, wanted[1..]);

    let picture = desk.preview(wanted[0]).unwrap();
    assert_eq!((picture.width(), picture.height()), (256, 2));
    assert_eq!(
        picture.address(),
        desk.preview(wanted[0]).unwrap().address()
    );
    // Out of sight, or it would be drawn again: undo can bring the file back.
    desk.want_previews(Vec::new());
    desk.remove(vec![wanted[0].file]);
    window.settle();
    assert!(desk.preview(wanted[0]).is_none());
    // SAFETY: as Swift reads it, while the picture is held.
    let pixels = unsafe { std::slice::from_raw_parts(picture.address() as *const u8, 256 * 2 * 4) };
    assert!(pixels.iter().all(|&byte| byte == 9));
}

#[test]
fn the_windows_share_the_folder_of_the_results_and_leave_it_written() {
    let window = window(DeskApp::by_hand, None);
    let (sender, wakes) = channel();
    let other = window.app.open_desk(Arc::new(Bell(Mutex::new(sender))));
    let folder = window._folder.path().display().to_string();
    window.desk.set_destination(Some(folder.clone()));
    assert!(window.desk.news().changes.destination);
    window.settle();
    assert_eq!(wakes.try_iter().count(), 1);
    other.pump();
    assert!(other.news().changes.destination);
    let destination = other.destination().unwrap();
    assert_eq!(
        (destination.folder, destination.is_missing),
        (folder, false)
    );

    window.app.finish();
    let settings = std::fs::read_to_string(window._folder.path().join("settings.json")).unwrap();
    assert!(settings.contains("destination"));
    window.desk.close();
    assert_eq!(window.desk.news().events, [DeskEvent::CanClose]);
}
