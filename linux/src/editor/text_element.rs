//! The text being written, for a screen reader: a text field with its letters, its caret, what is selected,
//! its lines and where each is.

use std::cell::{Cell, OnceCell, RefCell};
use std::ops::Range;
use std::rc::Weak;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::accessible::{Property, State};
use gtk::{AccessibleTextGranularity as By, glib, graphene};
use pdfapp_desk::editor::ObjectView;
use pdfapp_page::{ObjectId, Part, Point, Rect, Typing};

use super::typing::{bounds, in_bytes, in_characters};
use crate::session::Session;

glib::wrapper! {
    pub struct TextElement(ObjectSubclass<imp::TextElement>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::AccessibleText, gtk::Buildable, gtk::ConstraintTarget;
}

impl TextElement {
    pub fn new(session: Weak<Session>, object: &ObjectView, has_lines: bool) -> TextElement {
        let element: TextElement = glib::Object::new();
        let _ = element.imp().session.set(session);
        element.imp().id.set(object.id);
        element.set_can_target(false);
        element.set_focusable(true);
        element.update_property(&[
            Property::Label(&object.name),
            // A line of the document stays one.
            Property::MultiLine(has_lines),
        ]);
        element.update_state(&[State::Selected(Some(true))]);
        element
    }

    pub fn id(&self) -> ObjectId {
        self.imp().id.get()
    }

    pub fn place(&self) -> Rect {
        self.imp().place.get()
    }

    /// `corner` is where its box starts in the window of the editor.
    pub fn show(&self, place: Rect, corner: Point) {
        self.imp().place.set(place);
        self.imp().corner.set(corner);
        self.tell_what_changed();
    }

    /// Only the part that is different, or a screen reader would say everything again at each letter.
    pub fn tell_what_changed(&self) {
        let imp = self.imp();
        let change = |typing: &Typing| {
            let before = imp.text.borrow();
            let (removed, added) = difference(&before, typing.text());
            let letters = typing.text()[added].to_owned();
            Some((removed, letters, typing.head().index, typing.selection()))
        };
        let Some((removed, letters, caret, selection)) = imp.with(change) else {
            return;
        };
        let start = in_characters(&imp.text.borrow(), removed.start) as u32;
        // Whoever is told that something goes away asks what it was: it is still there until then.
        if !removed.is_empty() {
            let count = imp.text.borrow()[removed.clone()].chars().count() as u32;
            let what = gtk::AccessibleTextContentChange::Remove;
            self.update_contents(what, start, start + count);
        }
        imp.text.borrow_mut().replace_range(removed, &letters);
        if !letters.is_empty() {
            let count = letters.chars().count() as u32;
            let what = gtk::AccessibleTextContentChange::Insert;
            self.update_contents(what, start, start + count);
        }
        if imp.caret.replace(caret) != caret {
            self.update_caret_position();
        }
        let before = imp.selection.replace(selection.clone());
        // Where nothing is selected it is only the caret, which has been told.
        if before != selection && !(before.is_empty() && selection.is_empty()) {
            self.update_selection_bound();
        }
    }
}

/// What to take away from a text and then what to add, in bytes, to make another of it.
fn difference(before: &str, now: &str) -> (Range<usize>, Range<usize>) {
    let (long, short) = (before.as_bytes(), now.as_bytes());
    let same = long.iter().zip(short).take_while(|(a, b)| a == b).count();
    // Two characters can begin alike, and end alike.
    let start = before.floor_char_boundary(same);
    let ends = long[start..].iter().rev().zip(short[start..].iter().rev());
    let same = ends.take_while(|(a, b)| a == b).count();
    let end = before.ceil_char_boundary(long.len() - same);
    (start..end, start..short.len() - (long.len() - end))
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct TextElement {
        pub session: OnceCell<Weak<Session>>,
        pub id: Cell<ObjectId>,
        pub place: Cell<Rect>,
        pub corner: Cell<Point>,
        /// As it was told last.
        pub text: RefCell<String>,
        pub caret: Cell<usize>,
        pub selection: RefCell<Range<usize>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TextElement {
        const NAME: &'static str = "DeskTextElement";
        type Type = super::TextElement;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::Accessible, gtk::AccessibleText);

        fn class_init(class: &mut Self::Class) {
            class.set_accessible_role(gtk::AccessibleRole::TextBox);
        }
    }

    impl ObjectImpl for TextElement {}
    impl AccessibleImpl for TextElement {}

    impl WidgetImpl for TextElement {
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            (0, 0, -1, -1)
        }

        fn snapshot(&self, _: &gtk::Snapshot) {}
    }

    impl TextElement {
        pub fn with<T>(&self, read: impl FnOnce(&Typing) -> Option<T>) -> Option<T> {
            let session = self.session.get()?.upgrade()?;
            session.read(|desk| read(desk.editor()?.typing()?))
        }

        fn select(&self, anchor: usize, head: usize) -> bool {
            let session = self.session.get().and_then(Weak::upgrade);
            let Some(session) = session else { return false };
            let place = |characters| in_bytes(&self.text.borrow(), characters);
            let (anchor, head) = (place(anchor), place(head));
            let done = session.run(|desk| desk.edit(|editor| editor.select_text(anchor, head)));
            done.is_some()
        }
    }

    fn told(text: &str) -> glib::Bytes {
        glib::Bytes::from(text.as_bytes())
    }

    impl AccessibleTextImpl for TextElement {
        fn caret_position(&self) -> u32 {
            in_characters(&self.text.borrow(), self.caret.get()) as u32
        }

        fn contents(&self, start: u32, end: u32) -> Option<glib::Bytes> {
            let text = self.text.borrow();
            let start = in_bytes(&text, start as usize);
            let end = in_bytes(&text, end as usize).max(start);
            Some(told(&text[start..end]))
        }

        fn contents_at(&self, offset: u32, by: By) -> Option<(u32, u32, glib::Bytes)> {
            let text = self.text.borrow();
            let at = in_bytes(&text, offset as usize);
            let range = self.with(|typing| {
                Some(match by {
                    By::Character => at..in_bytes(&text, offset as usize + 1),
                    By::Word => typing.word_at(at),
                    By::Line => {
                        let ends = typing.boundaries(Part::Line, pdfapp_desk::editor::fonts());
                        // At the end of the text, where the caret nearly always is, it is the last line, as in
                        // the fields of GTK. After Return the last line is empty.
                        let is_after_it = at == text.len() && !text.ends_with('\n');
                        let starts = ends.iter().rev();
                        let start = starts
                            .copied()
                            .find(|&end| end < at + usize::from(!is_after_it));
                        let end = ends.iter().find(|&&end| end > at);
                        start.unwrap_or(0)..end.copied().unwrap_or(text.len())
                    }
                    _ => typing.paragraph_at(at),
                })
            })?;
            // It can be asked about the text of a moment ago.
            let part = text.get(range.clone())?;
            let place = |bytes| in_characters(&text, bytes) as u32;
            Some((place(range.start), place(range.end), told(part)))
        }

        fn selection(&self) -> Vec<gtk::AccessibleTextRange> {
            let (text, selection) = (self.text.borrow(), self.selection.borrow());
            if selection.is_empty() {
                return Vec::new();
            }
            let start = in_characters(&text, selection.start);
            let end = in_characters(&text, selection.end);
            vec![gtk::AccessibleTextRange::new(start, end - start)]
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
            let text = self.text.borrow();
            let range = in_bytes(&text, start as usize)..in_bytes(&text, end as usize);
            let session = self.session.get()?.upgrade()?;
            let quads = session.read(|desk| Some(desk.editor()?.text_quads(range)))?;
            let corner = self.corner.get();
            let place = bounds(&quads)?.moved(Point::default() - corner);
            Some(crate::editor::painting::rect(place))
        }

        fn offset(&self, at: &graphene::Point) -> Option<u32> {
            let corner = self.corner.get();
            let at = Point::new(f64::from(at.x()), f64::from(at.y())) + corner;
            let session = self.session.get()?.upgrade()?;
            let index = session.read(|desk| desk.editor()?.text_at(at))?;
            Some(in_characters(&self.text.borrow(), index) as u32)
        }

        fn set_caret_position(&self, position: u32) -> bool {
            self.select(position as usize, position as usize)
        }

        fn set_selection(&self, _: usize, range: gtk::AccessibleTextRange) -> bool {
            self.select(range.start(), range.start() + range.length())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::difference;

    #[test]
    fn only_what_changed_is_told() {
        assert_eq!(difference("ciao", "ciaòo"), (3..3, 3..5));
        assert_eq!(difference("aaa", "aa"), (2..3, 2..2));
        assert_eq!(difference("Mario Rossi", "Mario Bianchi"), (6..10, 6..12));
        // They begin with the same byte, and then end with the same one.
        assert_eq!(difference("xèy", "xéy"), (1..3, 1..3));
        assert_eq!(difference("à", "aĠ"), (0..2, 0..3));
        assert_eq!(difference("", "è"), (0..0, 0..2));
    }
}
