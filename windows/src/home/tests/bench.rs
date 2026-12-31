//! The window without Windows and with a false engine: the names of the files say what they
//! are, and how many pages: "12 a.pdf" has twelve.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use pdfapp_core::{
    Area, Bitmap, DocInfo, ErrorCode, FileOutcome, InputFile, JobEvent, JobSpec, PageChanges,
    PageLayers, PageSize, PdfError, Query, Secret,
};
use pdfapp_desk::RunningJob;
use pdfapp_page::{
    Action, Color as Ink, Letter, Letters, Line, Matrix, PageKey, Path as Shape, Picture as Image,
    Piece, PieceId, PieceKind, Pieces, Point as At, Quad, Rect as Place, Refusal, Style, WhyNot,
    Written,
};

use super::super::*;
use crate::ui::layout::tests::Typewriter;
use crate::ui::{Copied, Element, Held, Key, MenuItem, Pasted, Point, Put, View};

pub type OnEvent = Box<dyn Fn(JobEvent) + Send + Sync>;

#[derive(Default)]
pub struct Engine {
    /// The pages that were drawn and how large.
    pub drawn: Mutex<Vec<(u32, u32)>>,
    pub cannot_draw: Mutex<Vec<u32>>,
    pub job: Mutex<Option<(JobSpec, OnEvent)>>,
    /// The lines and the images that are in every document.
    pub pieces: Mutex<Vec<Piece>>,
}

/// Of a line made by [`line`], and all those of the alphabet: each is a square, as wide as half of the size.
fn letters_of(line: &Line) -> Letters {
    let mut known: Vec<char> = line.text.chars().collect();
    known.extend("abcdefghijklmnopqrstuvwxyz 0123456789".chars());
    known.sort_unstable();
    known.dedup();
    let square = Shape::polygon(Quad::from(Place::new(0.0, -0.5, 0.4, 0.0)).0);
    let letter = |&letter: &char| Letter {
        text: letter.to_string(),
        outline: Some(square.clone()),
        width: 0.5,
    };
    let style = Style {
        letters: known.iter().map(letter).collect(),
        shape: Matrix::IDENTITY.after(line.size, line.size, At::default()),
        spacing: 0.0,
        color: Ink::BLACK,
        similar: Default::default(),
    };
    let written = line.text.chars().enumerate().map(|(at, letter)| Written {
        style: 0,
        letter: known.binary_search(&letter).unwrap() as u32,
        at: At::new(line.size / 2.0 * at as f64, 0.0),
    });
    Letters::new(vec![style], written.collect()).unwrap()
}

fn piece(index: u32, place: Place, kind: PieceKind) -> Piece {
    Piece {
        id: PieceId {
            page: PageKey(0),
            index,
        },
        quad: place.into(),
        kind,
        refused: Vec::new(),
    }
}

/// A line of the first page, in letters of 12 points.
pub fn line(index: u32, words: &str, left: f64, top: f64) -> Piece {
    let wide = 6.0 * words.chars().count() as f64;
    let line = Line {
        text: words.into(),
        size: 12.0,
        is_one_size: true,
        color: Some(Ink::BLACK),
        is_one_color: true,
        is_cut: false,
        start: At::new(left, top + 11.0),
        angle: 0.0,
    };
    let place = Place::new(left, top, left + wide, top + 14.0);
    piece(index, place, PieceKind::Line(line))
}

/// A line that can be moved and not written in.
pub fn fixed_line(index: u32, words: &str, left: f64, top: f64) -> Piece {
    Piece {
        refused: vec![Refusal {
            action: Action::Retype,
            why: WhyNot::UnknownLetters,
        }],
        ..line(index, words, left, top)
    }
}

pub fn image(index: u32, place: Place) -> Piece {
    let picture = Image {
        pixels: (300, 200),
        whole: place.into(),
        is_page: place.size().width > 500.0,
        is_shaped: false,
    };
    piece(index, place, PieceKind::Picture(picture))
}

struct Job;

impl RunningJob for Job {
    fn cancel(&self) {}
}

impl Service for Engine {
    fn inspect(&self, file: &InputFile) -> Result<DocInfo, PdfError> {
        let name = file.path.file_name().unwrap().to_string_lossy();
        let is_open = file.password.as_ref().map(Secret::reveal) == Some("right");
        if name.starts_with("locked") && !is_open {
            let code = match file.password {
                Some(_) => ErrorCode::WrongPassword,
                None => ErrorCode::PasswordRequired,
            };
            return Err(PdfError::new(code, ""));
        }
        if name.starts_with("broken") {
            return Err(PdfError::new(ErrorCode::DamagedPdf, ""));
        }
        let (width, height) = if name.starts_with("wide") {
            (842.0, 595.0)
        } else {
            (595.0, 842.0)
        };
        let digits = name.split(|letter: char| !letter.is_ascii_digit());
        let count = digits
            .into_iter()
            .next()
            .and_then(|count| count.parse().ok());
        // Another program can write it again with other pages: "count:7".
        let written = std::fs::read_to_string(&file.path).unwrap_or_default();
        let written = written.strip_prefix("count:");
        let count = written.and_then(|count| count.parse().ok()).or(count);
        Ok(DocInfo {
            pages: vec![PageSize { width, height }; count.unwrap_or(3)],
            encrypted: name.starts_with("locked"),
            restricted: false,
            damaged: false,
            signed: name.starts_with("signed"),
            pdfa: false,
            tagged: false,
            needs_adobe: false,
        })
    }

    /// An image file, whatever is in it.
    fn picture(&self, _: &InputFile, _: u32) -> Result<Bitmap, PdfError> {
        Ok(Bitmap {
            width: 4,
            height: 2,
            rgba: vec![200; 32],
        })
    }

    /// Every page has its colour.
    fn render(&self, _: &InputFile, page: u32, pixels: u32) -> Result<Bitmap, PdfError> {
        self.drawn.lock().unwrap().push((page, pixels));
        if self.cannot_draw.lock().unwrap().contains(&page) {
            return Err(PdfError::new(ErrorCode::DamagedPdf, ""));
        }
        Ok(Bitmap {
            width: 2,
            height: 3,
            rgba: vec![page as u8; 24],
        })
    }

    /// White, as large as asked.
    fn render_area(
        &self,
        _: &InputFile,
        area: Area,
        _: &Query,
    ) -> Result<Option<Bitmap>, PdfError> {
        if self.cannot_draw.lock().unwrap().contains(&area.page) {
            return Err(PdfError::new(ErrorCode::DamagedPdf, ""));
        }
        let (width, height) = (area.width, area.height);
        let rgba = vec![255; (width * height * 4) as usize];
        Ok(Some(Bitmap {
            width,
            height,
            rgba,
        }))
    }

    fn render_changed(
        &self,
        file: &InputFile,
        area: Area,
        _: &PageChanges,
        query: &Query,
    ) -> Result<Option<Bitmap>, PdfError> {
        self.render_area(file, area, query)
    }

    fn render_with(
        &self,
        file: &InputFile,
        page: u32,
        pixels: u32,
        _: &PageChanges,
    ) -> Result<Bitmap, PdfError> {
        self.render(file, page, pixels)
    }

    fn pieces(&self, _: &InputFile, page: u32) -> Result<Pieces, PdfError> {
        let mut pieces = self.pieces.lock().unwrap().clone();
        pieces.retain(|piece| piece.id.page.0 == page);
        Ok(Pieces {
            pieces,
            is_complete: true,
        })
    }

    fn letters(
        &self,
        _: &InputFile,
        piece: PieceId,
        _: &Query,
    ) -> Result<Option<Letters>, PdfError> {
        let pieces = self.pieces.lock().unwrap();
        let found = pieces.iter().find(|one| one.id == piece);
        let line = found.and_then(Piece::line).expect("a line of the page");
        Ok(Some(letters_of(line)))
    }

    fn picture_of(
        &self,
        _: &InputFile,
        _: PieceId,
        _: f64,
        _: &Query,
    ) -> Result<Option<Bitmap>, PdfError> {
        Ok(Some(Bitmap {
            width: 2,
            height: 2,
            rgba: vec![90; 16],
        }))
    }

    fn copy_of(
        &self,
        file: &InputFile,
        piece: PieceId,
        scale: f64,
        query: &Query,
    ) -> Result<Option<Bitmap>, PdfError> {
        self.picture_of(file, piece, scale, query)
    }

    fn page_layers(&self, _: &InputFile, _: u32) -> Result<PageLayers, PdfError> {
        Ok(PageLayers {
            multiply: false,
            above: false,
            exact: true,
        })
    }

    fn submit(&self, job: JobSpec, on_event: OnEvent) -> Result<Box<dyn RunningJob>, PdfError> {
        *self.job.lock().unwrap() = Some((job, on_event));
        Ok(Box::new(Job))
    }

    fn release(&self, _: &Path) {}
}

pub struct Window {
    pub home: Home,
    pub view: View,
    pub engine: Arc<Engine>,
    pub background: Background,
    pub tasks: Vec<Task>,
    /// What was copied last.
    pub copied: Option<Copied>,
    /// Another program has the clipboard.
    pub is_clipboard_held: bool,
    /// Another one each time that something is copied.
    clipboard_number: u32,
    copies_since: u32,
    pub folder: tempfile::TempDir,
    /// Of the screen.
    pub scale: f32,
}

pub const NONE: Held = Held {
    ctrl: false,
    shift: false,
    alt: false,
};

impl Window {
    pub fn new(names: &[&str]) -> Window {
        Window::sized(names, WINDOW, 1.0, Lang::En)
    }

    pub fn sized(names: &[&str], size: Size, text_scale: f32, lang: Lang) -> Window {
        Window::over(Engine::default(), names, size, text_scale, lang)
    }

    pub fn over(engine: Engine, names: &[&str], size: Size, text_scale: f32, lang: Lang) -> Window {
        let folder = tempfile::tempdir().unwrap();
        let engine = Arc::new(engine);
        let background = Background::by_hand();
        let files = names.iter().map(|name| place(&folder, name)).collect();
        let mut home = Home::with_background(
            lang,
            engine.clone(),
            Preferences::load(folder.path().join("settings.json")),
            Arc::new(|| {}),
            files,
            background.clone(),
        );
        home.fit(Room { size, text_scale });
        let mut window = Window {
            home,
            view: View::new(),
            engine,
            background,
            tasks: Vec::new(),
            copied: None,
            is_clipboard_held: false,
            clipboard_number: 0,
            copies_since: 0,
            folder,
            scale: 1.0,
        };
        window.settle();
        window
    }

    /// Everything that is on its way arrives.
    pub fn settle(&mut self) {
        for _ in 0..6 {
            for event in self.view.take_events() {
                self.home.keyboard_on(self.view.focus().cloned());
                self.home.handle(event);
            }
            self.background.run_all();
            self.home.keyboard_on(self.view.focus().cloned());
            self.home.pump();
            self.show();
            for (grid, sight) in self.view.in_sight(1.0) {
                self.home.in_sight(&grid, &sight);
            }
            self.perform();
        }
    }

    /// Something else is copied, in any program.
    pub fn copy_elsewhere(&mut self, text: &str) {
        self.clipboard_number += 1;
        self.copied = Some(Copied {
            text: text.to_owned(),
            ..Copied::default()
        });
    }

    /// What the app has asked of the window.
    pub fn perform(&mut self) {
        {
            let tasks = self.home.take_tasks();
            for task in &tasks {
                match task {
                    Task::Focus(id) => {
                        self.view.set_focus(id);
                    }
                    Task::Show(id) => self.view.show_cell(id),
                    Task::Enter => self.view.enter(),
                    Task::StartAgain(grid) => self.view.start_again(grid),
                    Task::WillCopy => self.copies_since = self.clipboard_number,
                    Task::Copy {
                        copied,
                        cuts,
                        is_late,
                    } => {
                        let is_overtaken = *is_late && self.copies_since != self.clipboard_number;
                        let how = if self.is_clipboard_held {
                            Put::Busy
                        } else if is_overtaken {
                            Put::Overtaken
                        } else {
                            self.clipboard_number += 1;
                            self.copied = Some(copied.clone());
                            Put::Done
                        };
                        let cuts = *cuts;
                        self.home.handle(Event::Copied { cuts, how });
                    }
                    Task::Paste { only_text } => {
                        let Some(copied) = &self.copied else { continue };
                        let clip = copied.clip.clone().filter(|_| !only_text);
                        let text = || Pasted::Text(copied.text.clone());
                        let pasted = clip.map_or_else(text, Pasted::Clip);
                        self.home.handle(Event::Pasted(pasted));
                    }
                    _ => {}
                }
            }
            self.tasks.extend(tasks);
        }
    }

    pub fn show(&mut self) {
        // As the window does: whatever was owed to it is shown now.
        self.home.take_news();
        let size = self.home.room.size;
        self.view.set_scale(self.scale);
        self.view.show(&self.home, size, &mut Typewriter);
        if let Some(place) = self.view.board_place()
            && self.home.fit_board(place, self.scale)
        {
            self.view.show(&self.home, size, &mut Typewriter);
        }
        self.view.see(self.home.board());
    }

    pub fn does(&mut self, event: Event) {
        self.home.keyboard_on(self.view.focus().cloned());
        self.home.handle(event);
        self.settle();
    }

    pub fn element(&self, id: &str) -> Option<&Element> {
        self.view.element(&id.into())
    }

    pub fn has(&self, id: &str) -> bool {
        self.element(id).is_some()
    }

    pub fn name(&self, id: &str) -> &str {
        self.element(id).unwrap_or_else(|| panic!("no {id}")).name()
    }

    /// As with the mouse: only what can be used.
    pub fn press(&mut self, id: &str) {
        let element = self.element(id).unwrap_or_else(|| panic!("no {id}"));
        assert!(element.is_enabled(), "{id} is disabled");
        self.view.use_element(&id.into());
        self.settle();
    }

    /// After having seen where the keyboard is.
    pub fn key(&mut self, key: Key) {
        self.key_with(key, NONE);
    }

    pub fn key_with(&mut self, key: Key, held: Held) {
        self.view.rested();
        self.key_at_once(key, held);
    }

    pub fn key_at_once(&mut self, key: Key, held: Held) {
        self.view.key_down(key, held);
        self.view.key_up(key);
        self.settle();
    }

    /// As the mouse does: `is_second` when it comes within a moment of another.
    pub fn click(&mut self, at: Point, is_second: bool) {
        if is_second {
            self.view.pointer_twice(at, NONE);
        } else {
            self.view.pointer_down(at, NONE);
        }
        self.settle();
        self.view.pointer_up(at, NONE);
        self.settle();
    }

    /// Within a moment of another, but Windows does not call it a double click: the third time,
    /// or after a hand that has moved.
    pub fn click_again(&mut self, at: Point) {
        self.view.pointer_again(at, NONE);
        self.settle();
        self.view.pointer_up(at, NONE);
        self.settle();
    }

    pub fn middle(&self, id: &str) -> Point {
        self.view.item(&id.into()).unwrap().visible().center()
    }

    pub fn pressing(&mut self, key: ShortcutKey, held: Held) {
        let shortcut = Shortcut {
            key,
            held,
            in_field: false,
        };
        if self.home.takes(shortcut) {
            self.does(Event::Pressing(shortcut));
        }
    }

    pub fn files(&self) -> Vec<String> {
        let shown = self.home.desk.shown().iter();
        shown
            .map(|id| self.home.desk.file(*id).unwrap().name)
            .collect()
    }

    pub fn select(&mut self, places: &[usize]) {
        let keys = places.iter().map(|at| self.home.keys.at(*at).unwrap());
        let keys = keys.collect();
        self.does(Event::Chosen(FILES.into(), keys));
    }

    /// The job ends: each file has a result, but the broken ones.
    pub fn finish_job(&mut self) {
        let (job, on_event) = self.engine.job.lock().unwrap().take().expect("a job");
        for (index, input) in job.inputs.iter().enumerate() {
            let name = input.path.file_name().unwrap().to_string_lossy();
            let is_broken = name.starts_with("broken");
            let output = place(&self.folder, &format!("result {index}.pdf"));
            on_event(JobEvent::File(FileOutcome {
                inputs: vec![input.path.clone()],
                outputs: if is_broken { vec![] } else { vec![output] },
                error: is_broken.then(|| PdfError::new(ErrorCode::DamagedPdf, "")),
                notices: vec![],
                bytes_before: 1000,
                bytes_after: 400,
            }));
        }
        on_event(JobEvent::Finished { cancelled: false });
        self.settle();
    }

    pub fn menu(&mut self) -> Vec<(u32, String, bool)> {
        let tasks = std::mem::take(&mut self.tasks);
        let menu = tasks.into_iter().rev().find_map(|task| match task {
            Task::Menu(items, _) => Some(items),
            _ => None,
        });
        fn lines(items: Vec<MenuItem>) -> Vec<(u32, String, bool)> {
            let line = |item| match item {
                MenuItem::Command {
                    number,
                    name,
                    is_enabled,
                    ..
                } => vec![(number, name, is_enabled)],
                MenuItem::Menu { items, .. } => lines(items),
                MenuItem::Line => Vec::new(),
            };
            items.into_iter().flat_map(line).collect()
        }
        lines(menu.expect("a menu"))
    }
}

pub fn place(folder: &tempfile::TempDir, name: &str) -> PathBuf {
    let path = folder.path().join(name);
    std::fs::write(&path, name).unwrap();
    path
}

pub const CTRL: Held = Held { ctrl: true, ..NONE };
pub const SHIFT: Held = Held {
    shift: true,
    ..NONE
};
pub const ALT_SHIFT: Held = Held { alt: true, ..SHIFT };
