//! Our own box: drawing, caret and rules from Rust; the system only gives text.
use std::cell::{Cell, RefCell};

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, pango};
use pdfapp_page::{FontId, Fonts, Matrix, Point, Segment, TextLayout};
use typing_trial::{Motion, Typing, WordStop, cases};

pub const SIZE: f64 = 12.0;

mod imp {
    use super::*;

    pub struct Page {
        pub typing: RefCell<Typing>,
        pub fonts: Fonts,
        pub zoom: Cell<f64>,
        pub turn: Cell<f64>,
        pub width: Cell<f64>,
        pub im: gtk::IMMulticontext,
        pub said: RefCell<String>,
    }

    impl Default for Page {
        fn default() -> Page {
            Page {
                typing: RefCell::new(Typing::new("", WordStop::End)),
                fonts: Fonts::new(),
                zoom: Cell::new(2.0),
                turn: Cell::new(0.0),
                width: Cell::new(200.0),
                im: gtk::IMMulticontext::new(),
                said: RefCell::default(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Page {
        const NAME: &'static str = "TrialPage";
        type Type = super::Page;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::Accessible, gtk::AccessibleText);
        fn class_init(class: &mut Self::Class) {
            class.set_accessible_role(gtk::AccessibleRole::TextBox);
        }
    }

    impl ObjectImpl for Page {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_up();
        }
    }

    impl WidgetImpl for Page {
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            (500, 500, -1, -1)
        }
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let page = self.obj();
            let bounds = graphene::Rect::new(0.0, 0.0, page.width() as f32, page.height() as f32);
            let c = snapshot.append_cairo(&bounds);
            c.set_source_rgb(1.0, 1.0, 1.0);
            c.paint().unwrap();
            let layout = page.lay();
            let t = self.typing.borrow();
            let quad = |r: pdfapp_page::Rect, to: Matrix| {
                for (i, p) in [
                    Point::new(r.left, r.top),
                    Point::new(r.right, r.top),
                    Point::new(r.right, r.bottom),
                    Point::new(r.left, r.bottom),
                ]
                .into_iter()
                .enumerate()
                {
                    let p = to.apply(p);
                    if i == 0 {
                        c.move_to(p.x, p.y)
                    } else {
                        c.line_to(p.x, p.y)
                    }
                }
                c.fill().unwrap();
            };
            let to = page.to_widget();
            c.set_source_rgb(0.7, 0.8, 1.0);
            for r in t.rects(t.selection(), &layout) {
                quad(r, to)
            }
            c.set_source_rgb(0.0, 0.0, 0.0);
            let font = FontId::default();
            for g in layout.lines.iter().flat_map(|l| &l.glyphs) {
                let p = |p: Point| to.apply(g.at + p * SIZE);
                for s in &self.fonts.outline(font, g.glyph).segments {
                    match *s {
                        Segment::Move(a) => {
                            let a = p(a);
                            c.move_to(a.x, a.y)
                        }
                        Segment::Line(a) => {
                            let a = p(a);
                            c.line_to(a.x, a.y)
                        }
                        Segment::Curve(a, b, e) => {
                            let (a, b, e) = (p(a), p(b), p(e));
                            c.curve_to(a.x, a.y, b.x, b.y, e.x, e.y)
                        }
                        Segment::Close => c.close_path(),
                    }
                }
                c.fill().unwrap();
            }
            if let Some(m) = t.marked() {
                for r in t.rects(m, &layout) {
                    quad(
                        pdfapp_page::Rect::new(r.left, r.bottom - 1.0, r.right, r.bottom - 0.3),
                        to,
                    )
                }
            }
            let k = layout.caret(t.head());
            quad(pdfapp_page::Rect::new(k.x, k.top, k.x + 0.5, k.bottom), to);
        }
    }

    impl AccessibleImpl for Page {}

    impl AccessibleTextImpl for Page {
        fn caret_position(&self) -> u32 {
            let t = self.typing.borrow();
            chars(t.text(), t.head().index)
        }
        fn contents(&self, start: u32, end: u32) -> Option<glib::Bytes> {
            let t = self.typing.borrow();
            Some(bytes(&t.text()[byte(t.text(), start)..byte(t.text(), end)]))
        }
        fn contents_at(
            &self,
            offset: u32,
            by: gtk::AccessibleTextGranularity,
        ) -> Option<(u32, u32, glib::Bytes)> {
            let t = self.typing.borrow();
            let text = t.text();
            let at = byte(text, offset);
            let range = match by {
                gtk::AccessibleTextGranularity::Character => at..byte(text, offset + 1),
                gtk::AccessibleTextGranularity::Word => t.word_at(at),
                gtk::AccessibleTextGranularity::Line => {
                    let l = self.obj().lay();
                    l.lines[l
                        .caret(pdfapp_page::TextPosition {
                            index: at,
                            at_line_end: false,
                        })
                        .line]
                        .text
                        .clone()
                }
                _ => t.paragraph_at(at),
            };
            Some((
                chars(text, range.start),
                chars(text, range.end),
                bytes(&text[range]),
            ))
        }
        fn selection(&self) -> Vec<gtk::AccessibleTextRange> {
            let t = self.typing.borrow();
            let s = t.selection();
            if s.is_empty() {
                return Vec::new();
            }
            let start = chars(t.text(), s.start) as usize;
            vec![gtk::AccessibleTextRange::new(
                start,
                chars(t.text(), s.end) as usize - start,
            )]
        }
        fn attributes(
            &self,
            _: u32,
        ) -> Vec<(gtk::AccessibleTextRange, glib::GString, glib::GString)> {
            Vec::new()
        }
        fn default_attributes(&self) -> Vec<(glib::GString, glib::GString)> {
            Vec::new()
        }
        fn extents(&self, start: u32, end: u32) -> Option<graphene::Rect> {
            let t = self.typing.borrow();
            let r = *t
                .rects(
                    byte(t.text(), start)..byte(t.text(), end),
                    &self.obj().lay(),
                )
                .first()?;
            Some(self.obj().on_widget(r))
        }
        fn offset(&self, p: &graphene::Point) -> Option<u32> {
            let at = self.obj().in_box(f64::from(p.x()), f64::from(p.y()));
            Some(chars(
                self.typing.borrow().text(),
                self.obj().lay().position(at).index,
            ))
        }
    }
}

fn bytes(text: &str) -> glib::Bytes {
    let mut b = text.as_bytes().to_vec();
    if std::env::var_os("NO_ZERO").is_none() {
        b.push(0)
    }
    glib::Bytes::from_owned(b)
}
fn chars(text: &str, at: usize) -> u32 {
    text[..at].chars().count() as u32
}
fn byte(text: &str, at: u32) -> usize {
    text.char_indices()
        .nth(at as usize)
        .map_or(text.len(), |(i, _)| i)
}

glib::wrapper! {
    pub struct Page(ObjectSubclass<imp::Page>) @extends gtk::Widget, @implements gtk::Accessible, gtk::AccessibleText, gtk::Buildable, gtk::ConstraintTarget;
}

impl Page {
    pub fn new(turn: f64) -> Page {
        let page: Page = glib::Object::new();
        page.imp().turn.set(turn);
        page
    }
    pub fn lay(&self) -> TextLayout {
        cases::lay(
            &self.imp().fonts,
            self.imp().typing.borrow().text(),
            SIZE,
            self.imp().width.get(),
        )
    }
    fn to_widget(&self) -> Matrix {
        let (z, a) = (self.imp().zoom.get(), self.imp().turn.get().to_radians());
        let left = if self.imp().turn.get() == 0.0 {
            20.0
        } else {
            250.0
        };
        Matrix {
            a: z * a.cos(),
            b: z * a.sin(),
            c: -z * a.sin(),
            d: z * a.cos(),
            e: left,
            f: 20.0,
        }
    }
    fn in_box(&self, x: f64, y: f64) -> Point {
        let m = self.to_widget();
        let (x, y, d) = (x - m.e, y - m.f, m.a * m.d - m.b * m.c);
        Point::new((m.d * x - m.c * y) / d, (m.a * y - m.b * x) / d)
    }
    fn on_widget(&self, r: pdfapp_page::Rect) -> graphene::Rect {
        let to = self.to_widget();
        let around = pdfapp_page::Rect::around(
            [
                (r.left, r.top),
                (r.right, r.top),
                (r.right, r.bottom),
                (r.left, r.bottom),
            ]
            .map(|(x, y)| to.apply(Point::new(x, y))),
        )
        .unwrap();
        graphene::Rect::new(
            around.left as f32,
            around.top as f32,
            (around.right - around.left) as f32,
            (around.bottom - around.top) as f32,
        )
    }

    fn change(&self, change: impl FnOnce(&mut Typing, &TextLayout)) {
        let layout = self.lay();
        let before = self.imp().typing.borrow().text().to_owned();
        change(&mut self.imp().typing.borrow_mut(), &layout);
        let after = self.imp().typing.borrow().text().to_owned();
        if before != after {
            // Only what changed, or the reader says everything again at each letter.
            let same = before
                .chars()
                .zip(after.chars())
                .take_while(|(a, b)| a == b)
                .count();
            let tail = before
                .chars()
                .rev()
                .zip(after.chars().rev())
                .take_while(|(a, b)| a == b)
                .count()
                .min(before.chars().count().min(after.chars().count()) - same);
            let (from, old, new) = (
                same as u32,
                (before.chars().count() - tail) as u32,
                (after.chars().count() - tail) as u32,
            );
            if old > from {
                // GTK asks for the text that goes away while it is told: it must still be there.
                let now = std::mem::replace(
                    &mut *self.imp().typing.borrow_mut(),
                    Typing::new(&before, WordStop::End),
                );
                self.update_contents(gtk::AccessibleTextContentChange::Remove, from, old);
                *self.imp().typing.borrow_mut() = now;
            }
            if new > from {
                self.update_contents(gtk::AccessibleTextContentChange::Insert, from, new)
            }
        }
        self.update_caret_position();
        self.update_selection_bound();
        let layout = self.lay();
        let k = layout.caret(self.imp().typing.borrow().head());
        let r = self.on_widget(pdfapp_page::Rect::new(k.x, k.top, k.x + 1.0, k.bottom));
        self.imp().im.set_cursor_location(&gdk::Rectangle::new(
            r.x() as i32,
            r.y() as i32,
            r.width().ceil() as i32,
            r.height().ceil() as i32,
        ));
        let t = self.imp().typing.borrow();
        println!(
            "{:?} sel {:?} marked {:?} missing {:?}",
            t.text(),
            t.selection(),
            t.marked(),
            layout.missing
        );
        self.queue_draw();
    }

    fn set_up(&self) {
        self.set_focusable(true);
        self.update_property(&[
            gtk::accessible::Property::MultiLine(true),
            gtk::accessible::Property::Label("Text on the page"),
        ]);
        let im = &self.imp().im;
        im.set_client_widget(Some(self));
        let keys = gtk::EventControllerKey::new();
        keys.set_im_context(Some(im));
        let me = self.downgrade();
        im.connect_commit(move |_, s| {
            if let Some(p) = me.upgrade() {
                p.change(|t, _| t.insert(s, None))
            }
        });
        let me = self.downgrade();
        im.connect_preedit_changed(move |im| {
            if let Some(p) = me.upgrade() {
                let (s, _, at) = im.preedit_string();
                let at = byte(&s, at as u32);
                if !s.is_empty() || p.imp().typing.borrow().marked().is_some() {
                    p.change(|t, _| t.set_marked(&s, at..at, None))
                }
            }
        });
        let me = self.downgrade();
        im.connect_retrieve_surrounding(move |im| {
            if let Some(p) = me.upgrade() {
                let t = p.imp().typing.borrow();
                im.set_surrounding_with_selection(
                    t.text(),
                    t.head().index as i32,
                    (t.selection().start + t.selection().end - t.head().index) as i32,
                );
            }
            true
        });
        let me = self.downgrade();
        im.connect_delete_surrounding(move |_, offset, n| {
            if let Some(p) = me.upgrade() {
                p.change(|t, _| {
                    let at = chars(t.text(), t.head().index) as i32 + offset;
                    let range =
                        byte(t.text(), at.max(0) as u32)..byte(t.text(), (at + n).max(0) as u32);
                    t.insert("", Some(range));
                });
            }
            true
        });
        let me = self.downgrade();
        keys.connect_key_pressed(move |_, key, _, mods| {
            let Some(p) = me.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let (ctrl, shift) = (
                mods.contains(gdk::ModifierType::CONTROL_MASK),
                mods.contains(gdk::ModifierType::SHIFT_MASK),
            );
            use gdk::Key;
            let motion = match (key, ctrl) {
                (Key::Left | Key::BackSpace, false) => Motion::Left,
                (Key::Right | Key::Delete, false) => Motion::Right,
                (Key::Left | Key::BackSpace, true) => Motion::WordLeft,
                (Key::Right | Key::Delete, true) => Motion::WordRight,
                (Key::Up, _) => Motion::Up,
                (Key::Down, _) => Motion::Down,
                (Key::Home, false) => Motion::LineStart,
                (Key::End, false) => Motion::LineEnd,
                (Key::Home, true) => Motion::TextStart,
                (Key::End, true) => Motion::TextEnd,
                (Key::Return, _) => {
                    p.change(|t, _| t.insert("\n", None));
                    return glib::Propagation::Stop;
                }
                (Key::a, true) => {
                    p.change(|t, _| t.select_all());
                    return glib::Propagation::Stop;
                }
                (Key::z, true) => {
                    p.change(|t, _| drop(t.undo()));
                    return glib::Propagation::Stop;
                }
                (Key::v, true) => {
                    let q = p.clone();
                    p.clipboard()
                        .read_text_async(gtk::gio::Cancellable::NONE, move |s| {
                            if let Ok(Some(s)) = s {
                                q.change(|t, _| t.insert(&s, None))
                            }
                        });
                    return glib::Propagation::Stop;
                }
                _ => return glib::Propagation::Proceed,
            };
            p.change(|t, l| {
                if matches!(key, Key::BackSpace | Key::Delete) {
                    t.delete(motion, l)
                } else {
                    t.go(motion, shift, l)
                }
            });
            glib::Propagation::Stop
        });
        self.add_controller(keys);
        let focus = gtk::EventControllerFocus::new();
        let c = im.clone();
        focus.connect_enter(move |_| c.focus_in());
        let c = im.clone();
        focus.connect_leave(move |_| c.focus_out());
        self.add_controller(focus);
        let click = gtk::GestureClick::new();
        let me = self.downgrade();
        click.connect_pressed(move |g, n, x, y| {
            if let Some(p) = me.upgrade() {
                p.grab_focus();
                p.imp().im.reset();
                let shift = g
                    .current_event_state()
                    .contains(gdk::ModifierType::SHIFT_MASK);
                let at = p.in_box(x, y);
                p.change(|t, l| t.press(at, n as u32, shift, l));
            }
        });
        self.add_controller(click);
        let drag = gtk::GestureDrag::new();
        let me = self.downgrade();
        drag.connect_drag_update(move |g, dx, dy| {
            if let (Some(p), Some((x, y))) = (me.upgrade(), g.start_point()) {
                let at = p.in_box(x + dx, y + dy);
                if dx.abs() + dy.abs() > 3.0 {
                    p.change(|t, l| t.press(at, 1, true, l))
                }
            }
        });
        self.add_controller(drag);
        let _ = pango::SCALE;
        let _ = &self.imp().said;
    }
}
