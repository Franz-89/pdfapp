//! The sheet where a person signs, with the pointer, a finger or a pen, or with an image.

use std::cell::RefCell;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::accessible::Property;
use gtk::{gdk, gio, glib, graphene, gsk};
use pdfapp_desk::editor::{Look, Picture, SignatureSource, Signing, SigningWords};
use pdfapp_page::{Matrix, Rect};

use super::EditorView;
use super::painting::{Painter, With};
use super::pointer::places_before;
use crate::panel::words;

/// The paper, in the units of a [`Signing`]. In a narrow window it is smaller, with the same shape.
const WIDTH: f64 = 480.0;
const HEIGHT: f64 = 180.0;
const NARROWEST: i32 = 240;

pub struct SigningSheet {
    dialog: adw::Dialog,
    paper: Paper,
    remember: gtk::CheckButton,
    /// Over the sheet, for an image that cannot be read.
    messages: adw::ToastOverlay,
    view: Weak<EditorView>,
}

impl EditorView {
    /// A signature is asked for, and there is none.
    pub(super) fn ask_to_sign(self: &Rc<Self>) {
        let words = self
            .session
            .read(|desk| desk.editor().map(|editor| editor.signing_words()));
        let (Some(words), Some(window)) = (words, self.session_window()) else {
            return;
        };
        if self.sheet.borrow().is_none() {
            let sheet = SigningSheet::new(self, &words);
            sheet.dialog.present(Some(&window));
            self.sheet.replace(Some(sheet));
        }
    }

    /// Something was drawn on the sheet, and it is not on the page yet.
    pub fn is_signing(&self) -> bool {
        let sheet = self.sheet.borrow();
        sheet.as_ref().is_some_and(|sheet| !sheet.paper.is_empty())
    }

    /// Does what the button of the sheet does, when nobody can press it any more.
    pub fn finish_signing(&self) {
        let sheet = self.sheet.borrow().clone();
        if let Some(sheet) = sheet {
            sheet.sign();
        }
    }

    pub fn leave_the_sheet(&self) {
        let sheet = self.sheet.take();
        if let Some(sheet) = sheet {
            sheet.dialog.force_close();
        }
    }

    /// Where a passing message is seen now.
    pub(super) fn messages(&self) -> adw::ToastOverlay {
        let sheet = self.sheet.borrow();
        sheet
            .as_ref()
            .map_or(&self.messages, |sheet| &sheet.messages)
            .clone()
    }
}

impl SigningSheet {
    fn new(view: &Rc<EditorView>, said: &SigningWords) -> Rc<SigningSheet> {
        let paper = Paper::new(view.canvas.painter(), &said.draw_here);
        let button = |label: &str| gtk::Button::with_label(label);
        let undo = gtk::Button::builder()
            .icon_name("edit-undo-symbolic")
            .tooltip_text(&said.undo)
            .build();
        undo.update_property(&[Property::Label(&said.undo)]);
        let (clear, image) = (button(&said.clear), button(&said.use_image));
        let (cancel, sign) = (button(&said.cancel), button(&said.sign));
        sign.add_css_class("suggested-action");

        let line = gtk::Box::builder().spacing(6).build();
        line.append(&undo);
        line.append(&clear);
        image.set_hexpand(true);
        image.set_halign(gtk::Align::End);
        line.append(&image);
        let remember = gtk::CheckButton::with_label(&said.remember);
        if let Some(label) = remember.last_child().and_downcast::<gtk::Label>() {
            label.set_wrap(true);
        }
        let kept = words(&said.kept, &["caption", "dim-label"]);
        remember.update_property(&[Property::Description(&said.kept)]);
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_start(24)
            .margin_end(24)
            .margin_top(6)
            .margin_bottom(24)
            .build();
        content.append(&paper);
        content.append(&line);
        content.append(&words(&said.note, &["dim-label"]));
        content.append(&remember);
        content.append(&kept);

        // With larger text, or in a low window, there is more than can be seen.
        let all = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&content)
            .build();
        let messages = adw::ToastOverlay::new();
        messages.set_child(Some(&all));
        let header = adw::HeaderBar::builder()
            .show_start_title_buttons(false)
            .show_end_title_buttons(false)
            .build();
        header.pack_start(&cancel);
        header.pack_end(&sign);
        let bars = adw::ToolbarView::builder().content(&messages).build();
        bars.add_top_bar(&header);
        let dialog = adw::Dialog::builder()
            .title(&said.title)
            .content_width(WIDTH as i32 + 48)
            .child(&bars)
            .default_widget(&sign)
            .focus_widget(&paper)
            .build();

        let sheet = Rc::new(SigningSheet {
            dialog,
            paper,
            remember,
            messages,
            view: Rc::downgrade(view),
        });
        // Nothing in the dialog may hold the sheet, or it would never go away.
        let when_clicked = |button: &gtk::Button, run: fn(&Rc<SigningSheet>)| {
            let this = Rc::downgrade(&sheet);
            button.connect_clicked(move |_| {
                if let Some(sheet) = this.upgrade() {
                    run(&sheet);
                }
            });
        };
        when_clicked(&undo, |sheet| sheet.paper.edit(Signing::undo));
        when_clicked(&clear, |sheet| sheet.paper.edit(Signing::clear));
        when_clicked(&image, SigningSheet::choose_an_image);
        when_clicked(&cancel, |sheet| sheet.dialog.force_close());
        when_clicked(&sign, |sheet| sheet.sign());
        let need_a_line = [undo, clear, sign];
        let dialog = sheet.dialog.downgrade();
        let follow = move |paper: &Paper| {
            for button in &need_a_line {
                button.set_sensitive(!paper.is_empty());
            }
            // The button of the window closes the dialogs over it first, and the lines would be lost.
            if let Some(dialog) = dialog.upgrade() {
                dialog.set_can_close(paper.is_empty());
            }
        };
        follow(&sheet.paper);
        sheet.paper.when_it_changes(follow);
        sheet.take_the_keys();
        let view = sheet.view.clone();
        // Also with Escape.
        sheet.dialog.connect_closed(move |_| {
            if let Some(view) = view.upgrade() {
                view.sheet.take();
                view.take_the_keyboard();
            }
        });
        sheet
    }

    fn take_the_keys(self: &Rc<Self>) {
        // From the paper, which is no field that would do it by itself.
        let enter = gtk::ShortcutController::new();
        for key in ["Return", "KP_Enter"] {
            let key = gtk::ShortcutTrigger::parse_string(key);
            let sign = gtk::NamedAction::new("default.activate");
            enter.add_shortcut(gtk::Shortcut::new(key, Some(sign)));
        }
        self.paper.add_controller(enter);
        let escape = gtk::ShortcutController::new();
        escape.set_propagation_phase(gtk::PropagationPhase::Capture);
        let this = Rc::downgrade(self);
        let leave = gtk::CallbackAction::new(move |_, _| {
            if let Some(sheet) = this.upgrade() {
                sheet.dialog.force_close();
            }
            glib::Propagation::Stop
        });
        let key = gtk::ShortcutTrigger::parse_string("Escape");
        escape.add_shortcut(gtk::Shortcut::new(key, Some(leave)));
        self.dialog.add_controller(escape);
        self.dialog
            .connect_close_attempt(|dialog| dialog.error_bell());

        let keys = gtk::ShortcutController::new();
        keys.set_scope(gtk::ShortcutScope::Managed);
        let this = Rc::downgrade(self);
        let undo = gtk::CallbackAction::new(move |_, _| {
            if let Some(sheet) = this.upgrade() {
                sheet.paper.edit(Signing::undo);
            }
            glib::Propagation::Stop
        });
        let key = gtk::ShortcutTrigger::parse_string("<Control>z");
        keys.add_shortcut(gtk::Shortcut::new(key, Some(undo)));
        self.dialog.add_controller(keys);
    }

    fn sign(&self) {
        if !self.paper.is_empty() {
            self.finish(SignatureSource::Drawn(self.paper.signing()));
        }
    }

    fn finish(&self, source: SignatureSource) {
        let remember = self.remember.is_active();
        self.dialog.force_close();
        if let Some(view) = self.view.upgrade() {
            view.edit(|editor| editor.sign_with(source, remember));
        }
    }

    fn choose_an_image(self: &Rc<Self>) {
        let Some(view) = self.view.upgrade() else {
            return;
        };
        let dialog = view.image_dialog();
        let this = Rc::downgrade(self);
        let window = view.session_window();
        glib::spawn_future_local(async move {
            // An error is the person changing their mind.
            let chosen = dialog.open_future(window.as_ref()).await;
            let Some(path) = chosen.ok().and_then(|file| file.path()) else {
                return;
            };
            let begins = path.clone();
            let is_image = gio::spawn_blocking(move || begins_as_an_image(&begins)).await;
            if let Some(sheet) = this.upgrade() {
                sheet.use_image(path, is_image.unwrap_or(false));
            }
        });
    }

    /// One that cannot be read is told, and the sheet stays with what was drawn.
    fn use_image(&self, path: PathBuf, is_image: bool) {
        let source = SignatureSource::File(path);
        if is_image {
            self.finish(source);
        } else if let Some(view) = self.view.upgrade() {
            let remember = self.remember.is_active();
            view.edit(|editor| editor.sign_with(source, remember));
        }
    }
}

/// Only its first bytes: the rest is read by the engine.
fn begins_as_an_image(path: &Path) -> bool {
    let mut start = [0; 8];
    let read = std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut start));
    read.is_ok() && (start == *b"\x89PNG\r\n\x1a\n" || start.starts_with(&[0xFF, 0xD8, 0xFF]))
}

glib::wrapper! {
    /// White in every theme, as the page where the signature goes.
    pub struct Paper(ObjectSubclass<imp::Paper>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Paper {
    fn new(painter: Rc<Painter>, hint: &str) -> Paper {
        let paper: Paper = glib::Object::new();
        let imp = paper.imp();
        let _ = imp.painter.set(painter);
        imp.hint.replace(hint.to_owned());
        paper.set_focusable(true);
        paper.set_cursor_from_name(Some("crosshair"));
        paper.set_overflow(gtk::Overflow::Hidden);
        paper.update_property(&[Property::Label(hint)]);
        paper.follow_the_hand();
        paper
    }

    fn follow_the_hand(&self) {
        // Of the device that began the line: GTK gives no other to a gesture that is going on.
        let drag = gtk::GestureDrag::builder()
            .button(gdk::BUTTON_PRIMARY)
            .build();
        // The sheet would scroll under a finger.
        drag.set_propagation_phase(gtk::PropagationPhase::Capture);
        let this = self.downgrade();
        drag.connect_drag_begin(move |drag, x, y| {
            let Some(paper) = this.upgrade() else { return };
            drag.set_state(gtk::EventSequenceState::Claimed);
            paper.grab_focus();
            let (x, y) = paper.on_paper(x, y);
            paper.edit(|signing| signing.press(x, y));
        });
        let this = self.downgrade();
        drag.connect_drag_update(move |drag, across, down| {
            let (Some(paper), Some((x, y))) = (this.upgrade(), drag.start_point()) else {
                return;
            };
            let mut places = places_before(&paper, drag);
            places.push((x + across, y + down));
            paper.edit(|signing| {
                for (x, y) in places {
                    let (x, y) = paper.on_paper(x, y);
                    signing.moved(x, y);
                }
            });
        });
        let this = self.downgrade();
        drag.connect_end(move |_, _| {
            if let Some(paper) = this.upgrade() {
                paper.edit(Signing::release);
            }
        });
        self.add_controller(drag);
    }

    /// From a point of the widget to one of the sheet, which it shows larger or smaller.
    fn on_paper(&self, x: f64, y: f64) -> (f64, f64) {
        let scale = f64::from(self.width()).max(1.0) / WIDTH;
        (x / scale, y / scale)
    }

    fn edit(&self, change: impl FnOnce(&mut Signing)) {
        change(&mut self.imp().signing.borrow_mut());
        self.queue_draw();
        let follow = self.imp().on_change.borrow();
        if let Some(follow) = &*follow {
            follow(self);
        }
    }

    fn signing(&self) -> Signing {
        self.imp().signing.borrow().clone()
    }

    fn is_empty(&self) -> bool {
        self.imp().signing.borrow().is_empty()
    }

    fn when_it_changes(&self, run: impl Fn(&Paper) + 'static) {
        self.imp().on_change.replace(Some(Box::new(run)));
    }
}

glib::wrapper! {
    /// The signature that a click with the tool puts.
    pub struct Shown(ObjectSubclass<imp::Shown>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Shown {
    pub fn new(painter: Rc<Painter>, name: &str) -> Shown {
        let shown: Shown = glib::Object::new();
        let _ = shown.imp().painter.set(painter);
        shown.set_overflow(gtk::Overflow::Hidden);
        shown.set_visible(false);
        shown.update_property(&[Property::Label(name)]);
        shown
    }

    /// Nothing, when there is none or it is not the moment.
    pub fn show(&self, signature: Option<(Arc<Look>, Rect)>, picture: Option<Arc<Picture>>) {
        let imp = self.imp();
        let is_same = match (&signature, &*imp.signature.borrow()) {
            // The look is another one each time that it is asked for.
            (Some((now, _)), Some((before, _))) => now.draws == before.draws,
            (None, None) => true,
            _ => false,
        };
        if !is_same {
            self.set_visible(signature.is_some());
            imp.signature.replace(signature);
            imp.picture.replace(picture);
            self.queue_draw();
        }
    }
}

/// Pages are white in every theme, and what is on them is seen as it will be.
fn paint_paper(snapshot: &gtk::Snapshot, place: &graphene::Rect) {
    snapshot.append_color(&gdk::RGBA::WHITE, place);
}

fn edge_of(place: &graphene::Rect) -> gsk::RoundedRect {
    gsk::RoundedRect::from_rect(*place, 6.0)
}

fn paint_its_edge(snapshot: &gtk::Snapshot, place: &graphene::Rect) {
    let is_sharp = adw::StyleManager::default().is_high_contrast();
    let edge = gdk::RGBA::new(0.0, 0.0, 0.0, if is_sharp { 0.8 } else { 0.25 });
    snapshot.append_border(&edge_of(place), &[1.0; 4], &[edge; 4]);
}

mod imp {
    use std::cell::OnceCell;

    use super::*;

    type OnChange = Box<dyn Fn(&super::Paper)>;

    #[derive(Default)]
    pub struct Paper {
        pub painter: OnceCell<Rc<Painter>>,
        pub signing: RefCell<Signing>,
        pub hint: RefCell<String>,
        pub on_change: RefCell<Option<OnChange>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Paper {
        const NAME: &'static str = "DeskPaper";
        type Type = super::Paper;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("signing-paper");
            class.set_accessible_role(gtk::AccessibleRole::Img);
        }
    }

    impl ObjectImpl for Paper {}

    impl WidgetImpl for Paper {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, other: i32) -> (i32, i32, i32, i32) {
            if orientation == gtk::Orientation::Horizontal {
                return (NARROWEST, WIDTH as i32, -1, -1);
            }
            let width = if other < 0 { WIDTH } else { f64::from(other) };
            let height = (width * HEIGHT / WIDTH).round() as i32;
            (height, height, -1, -1)
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let paper = self.obj();
            let (width, height) = (paper.width() as f32, paper.height() as f32);
            let place = graphene::Rect::new(0.0, 0.0, width, height);
            let scale = f64::from(width) / WIDTH;
            let sheet = gtk::Snapshot::new();
            paint_paper(&sheet, &place);
            // Where to stand on.
            let (left, down) = (32.0 * scale as f32, 45.0 * scale as f32);
            let line = graphene::Rect::new(left, height - down, width - 2.0 * left, 1.0);
            sheet.append_color(&gdk::RGBA::new(0.0, 0.0, 0.0, 0.18), &line);
            let signing = self.signing.borrow();
            if signing.is_empty() {
                let hint = paper.create_pango_layout(Some(&self.hint.borrow()));
                let (wide, high) = hint.pixel_size();
                let at = graphene::Point::new(
                    ((width - wide as f32) / 2.0).round(),
                    ((height - high as f32) / 2.0).round(),
                );
                sheet.save();
                sheet.translate(&at);
                sheet.append_layout(&hint, &gdk::RGBA::new(0.0, 0.0, 0.0, 0.6));
                sheet.restore();
            }
            snapshot.push_rounded_clip(&edge_of(&place));
            if let (Some(below), Some(painter)) = (sheet.to_node(), self.painter.get()) {
                let to_window = Matrix {
                    a: scale,
                    d: scale,
                    ..Matrix::IDENTITY
                };
                let letters = |text: &str| paper.create_pango_layout(Some(text));
                let with = With {
                    pixels: f64::from(paper.scale_factor()),
                    pictures: &|_| None,
                    letters: &letters,
                    accent: gdk::RGBA::BLACK,
                };
                painter.paint_looks(snapshot, &below, &signing.looks(), to_window, with);
            }
            snapshot.pop();
            paint_its_edge(snapshot, &place);
        }
    }

    #[derive(Default)]
    pub struct Shown {
        pub painter: OnceCell<Rc<Painter>>,
        pub signature: RefCell<Option<(Arc<Look>, Rect)>>,
        pub picture: RefCell<Option<Arc<Picture>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Shown {
        const NAME: &'static str = "DeskShownSignature";
        type Type = super::Shown;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("shown-signature");
            class.set_accessible_role(gtk::AccessibleRole::Img);
        }
    }

    impl ObjectImpl for Shown {}

    impl WidgetImpl for Shown {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let size = match orientation {
                gtk::Orientation::Horizontal => 120,
                _ => 84,
            };
            (size, size, -1, -1)
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            const AROUND: f64 = 10.0;
            let shown = self.obj();
            let (width, height) = (f64::from(shown.width()), f64::from(shown.height()));
            let place = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
            let sheet = gtk::Snapshot::new();
            paint_paper(&sheet, &place);
            snapshot.push_rounded_clip(&edge_of(&place));
            if let (Some((look, bounds)), Some(below), Some(painter)) = (
                &*self.signature.borrow(),
                sheet.to_node(),
                self.painter.get(),
            ) {
                let size = bounds.size();
                let scale = ((width - 2.0 * AROUND) / size.width.max(1.0))
                    .min((height - 2.0 * AROUND) / size.height.max(1.0));
                let to_window = Matrix {
                    a: scale,
                    d: scale,
                    e: (width - size.width * scale) / 2.0 - bounds.left * scale,
                    f: (height - size.height * scale) / 2.0 - bounds.top * scale,
                    ..Matrix::IDENTITY
                };
                let picture = self.picture.borrow();
                let letters = |text: &str| shown.create_pango_layout(Some(text));
                let with = With {
                    pixels: f64::from(shown.scale_factor()),
                    pictures: &|_| picture.clone(),
                    letters: &letters,
                    accent: gdk::RGBA::BLACK,
                };
                let looks = std::slice::from_ref(look);
                painter.paint_looks(snapshot, &below, looks, to_window, with);
            }
            snapshot.pop();
            paint_its_edge(snapshot, &place);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::begins_as_an_image;

    #[test]
    fn an_image_is_known_by_how_it_begins() {
        let folder = std::env::temp_dir().join(format!("pdfapp-signing-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let begins = |bytes: &[u8]| {
            let path = folder.join("a.png");
            std::fs::write(&path, bytes).unwrap();
            begins_as_an_image(&path)
        };
        assert!(begins(b"\x89PNG\r\n\x1a\n and the rest"));
        assert!(begins(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 16, 0x4A, 0x46]));
        assert!(!begins(b"not an image"));
        assert!(!begins(b"\x89PNG"));
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(!begins_as_an_image(&folder.join("a.png")));
    }
}
