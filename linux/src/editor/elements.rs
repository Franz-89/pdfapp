//! What was added to the pages, and the lines and images of the document that are in sight, for who does not see
//! them: an element for each, inside that of its page, with its name and its place. Nothing of them is
//! painted, and the pointer goes through them.
//!
//! The object selected has the keyboard, so that a screen reader says it: its keys go to the canvas,
//! which is around it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Weak;
use std::time::{Duration, Instant};

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::accessible::{Property, State};
use gtk::{glib, graphene, gsk};
use pdfapp_desk::editor::ObjectView;
use pdfapp_page::{ObjectId, PageKey, Point, Rect};

use super::canvas::PageView;
use super::text_element::TextElement;
use crate::session::Session;

glib::wrapper! {
    pub struct PageElement(ObjectSubclass<page::PageElement>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

glib::wrapper! {
    pub struct ObjectElement(ObjectSubclass<object::ObjectElement>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

/// Something on a page, or the text being written, which is a field.
#[derive(Clone)]
pub enum Element {
    Object(ObjectElement),
    Text(TextElement),
}

impl Element {
    fn is(&self, object: &ObjectView) -> bool {
        self.id() == object.id && matches!(self, Element::Text(_)) == object.is_writing
    }

    fn id(&self) -> ObjectId {
        match self {
            Element::Object(object) => object.id(),
            Element::Text(text) => text.id(),
        }
    }

    pub fn widget(&self) -> &gtk::Widget {
        match self {
            Element::Object(object) => object.upcast_ref(),
            Element::Text(text) => text.upcast_ref(),
        }
    }

    /// It was already in the document.
    fn is_piece(&self) -> bool {
        match self {
            Element::Object(object) => object.imp().is_piece.get(),
            Element::Text(_) => false,
        }
    }

    fn place(&self) -> Rect {
        match self {
            Element::Object(object) => object.imp().place.get(),
            Element::Text(text) => text.place(),
        }
    }
}

impl PageElement {
    pub fn new(page: PageKey) -> PageElement {
        let element: PageElement = glib::Object::new();
        element.imp().page.set(page);
        element.set_can_target(false);
        element
    }

    pub fn page(&self) -> PageKey {
        self.imp().page.get()
    }

    /// Where it was the last time that something changed, in the window of the editor.
    pub fn place(&self) -> Rect {
        self.imp().place.get()
    }

    pub fn element_of(&self, id: ObjectId) -> Option<Element> {
        let objects = self.imp().objects.borrow();
        objects.iter().find(|object| object.id() == id).cloned()
    }

    /// The text that is being written, when it is on this page.
    pub fn text(&self) -> Option<TextElement> {
        let objects = self.imp().objects.borrow();
        objects.iter().find_map(|object| match object {
            Element::Text(text) => Some(text.clone()),
            Element::Object(_) => None,
        })
    }

    /// Says how the page is now. Of its lines and images some may be left for the next time: see [`Pace`].
    pub fn show(
        &self,
        view: PageView,
        session: &Weak<Session>,
        focused: impl Fn(ObjectId) + Clone + 'static,
        pace: &mut Pace,
    ) {
        let imp = self.imp();
        if *imp.name.borrow() != view.name {
            self.update_property(&[Property::Label(&view.name)]);
            imp.name.replace(view.name);
        }
        imp.place.set(view.place);
        let origin = Point::new(view.place.left, view.place.top);
        let was = imp.objects.take();
        let mut before: HashMap<ObjectId, Element> =
            was.iter().map(|one| (one.id(), one.clone())).collect();
        let mut now: Vec<Element> = Vec::with_capacity(was.len());
        let mut is_placed = true;
        let added = view.objects.into_iter().map(|object| (object, false));
        let pieces = view.pieces.into_iter().map(|object| (object, true));
        for (object, is_piece) in added.chain(pieces) {
            let same = before.remove(&object.id);
            let (same, other) = match same {
                Some(same) if same.is(&object) => (Some(same), None),
                other => (None, other),
            };
            let is_new = same.is_none();
            // What has the keyboard, or is about to have it, cannot wait.
            let can_wait = is_piece && !object.is_selected && !object.is_writing;
            if is_new && can_wait && !pace.has_time() {
                now.extend(other);
                continue;
            }
            let element = same.unwrap_or_else(|| match object.is_writing {
                true => {
                    let text = TextElement::new(session.clone(), &object, !is_piece);
                    Element::Text(text)
                }
                false => {
                    let element = ObjectElement::new(object.id);
                    let (id, focused) = (object.id, focused.clone());
                    element.connect_has_focus_notify(move |element| {
                        if element.has_focus() {
                            focused(id);
                        }
                    });
                    Element::Object(element)
                }
            });
            // A line is another element while it is written.
            if let Some(other) = other {
                self.lose(&other);
            }
            let last = now.last().map(Element::widget);
            // Those that wait to go away are still among them.
            if is_new || !pace.is_moving && element.widget().prev_sibling().as_ref() != last {
                element.widget().insert_after(self, last);
            }
            let place = object.place.moved(Point::default() - origin);
            is_placed &= !is_new && is_about(element.place(), place);
            match &element {
                Element::Object(element) => element.show(&object, place, is_piece),
                Element::Text(text) => {
                    text.show(place, Point::new(object.place.left, object.place.top));
                }
            }
            now.push(element);
        }
        // In the order in which they were, for not to look different each time.
        for old in was {
            if before.remove(&old.id()).is_none() {
                continue;
            }
            if old.is_piece() && !pace.has_time() {
                now.push(old);
                continue;
            }
            self.lose(&old);
        }
        imp.objects.replace(now);
        if !is_placed {
            self.queue_allocate();
        }
    }

    fn lose(&self, element: &Element) {
        if element.widget().has_focus()
            && let Some(canvas) = self.parent()
        {
            canvas.grab_focus();
        }
        element.widget().unparent();
    }

    /// The page is out of sight. False when some of its lines and images are still to be taken away.
    pub fn empty(&self, pace: &mut Pace) -> bool {
        let mut objects = self.imp().objects.borrow_mut();
        while let Some(last) = objects.last() {
            if last.is_piece() && !pace.has_time() {
                return false;
            }
            last.widget().unparent();
            objects.pop();
        }
        true
    }
}

/// How much of the elements is done at a time. A page can have thousands of lines, and an element costs GTK and
/// who listens to it far more than what is painted: so none is made or taken away while the pages move,
/// and then a few in each turn.
pub struct Pace {
    pub is_moving: bool,
    since: Instant,
    done: usize,
    /// Something was left for the next time.
    pub is_short: bool,
}

/// The more there are the longer one takes, up to half a millisecond: with this, frames go on.
const AT_A_TIME: Duration = Duration::from_millis(5);
/// And these in any case, or on a slow computer it would never end.
const AT_LEAST: usize = 8;

impl Pace {
    pub fn new(is_moving: bool) -> Pace {
        Pace {
            is_moving,
            since: Instant::now(),
            done: 0,
            is_short: false,
        }
    }

    fn has_time(&mut self) -> bool {
        let has_time =
            !self.is_moving && (self.done < AT_LEAST || self.since.elapsed() < AT_A_TIME);
        self.done += 1;
        self.is_short |= !has_time;
        has_time
    }
}

/// The same but for the rounding, which is different wherever the page is.
fn is_about(one: Rect, other: Rect) -> bool {
    let sides = |of: Rect| [of.left, of.top, of.right, of.bottom];
    let mut sides = sides(one).into_iter().zip(sides(other));
    sides.all(|(one, other)| (one - other).abs() < 0.01)
}

impl ObjectElement {
    fn new(id: ObjectId) -> ObjectElement {
        let element: ObjectElement = glib::Object::new();
        element.imp().id.set(id);
        element.set_can_target(false);
        element.set_focusable(true);
        element
    }

    pub fn id(&self) -> ObjectId {
        self.imp().id.get()
    }

    fn show(&self, object: &ObjectView, place: Rect, is_piece: bool) {
        let imp = self.imp();
        imp.is_piece.set(is_piece);
        if *imp.name.borrow() != object.name {
            self.update_property(&[Property::Label(&object.name)]);
            imp.name.replace(object.name.clone());
        }
        if imp.is_selected.replace(Some(object.is_selected)) != Some(object.is_selected) {
            self.update_state(&[State::Selected(Some(object.is_selected))]);
        }
        imp.place.set(place);
    }
}

/// Places a child that has nothing to measure.
fn put(child: &impl IsA<gtk::Widget>, place: Rect) {
    child.measure(gtk::Orientation::Horizontal, -1);
    let size = place.size();
    let at = graphene::Point::new(place.left as f32, place.top as f32);
    let there = gsk::Transform::new().translate(&at);
    let (width, height) = (size.width.ceil() as i32, size.height.ceil() as i32);
    child.allocate(width.max(1), height.max(1), -1, Some(there));
}

mod page {
    use super::*;

    #[derive(Default)]
    pub struct PageElement {
        pub page: Cell<PageKey>,
        pub name: RefCell<String>,
        pub place: Cell<Rect>,
        pub objects: RefCell<Vec<super::Element>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PageElement {
        const NAME: &'static str = "DeskPageElement";
        type Type = super::PageElement;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_accessible_role(gtk::AccessibleRole::List);
        }
    }

    impl ObjectImpl for PageElement {
        fn dispose(&self) {
            for object in self.objects.take() {
                object.widget().unparent();
            }
        }
    }

    impl WidgetImpl for PageElement {
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            (0, 0, -1, -1)
        }

        fn size_allocate(&self, _: i32, _: i32, _: i32) {
            for object in &*self.objects.borrow() {
                put(object.widget(), object.place());
            }
        }

        fn snapshot(&self, _: &gtk::Snapshot) {}
    }
}

mod object {
    use super::*;

    #[derive(Default)]
    pub struct ObjectElement {
        pub id: Cell<ObjectId>,
        pub name: RefCell<String>,
        pub place: Cell<Rect>,
        pub is_selected: Cell<Option<bool>>,
        pub is_piece: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ObjectElement {
        const NAME: &'static str = "DeskObjectElement";
        type Type = super::ObjectElement;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_accessible_role(gtk::AccessibleRole::ListItem);
            // GTK does not let a screen reader give the keyboard to something, but it can do what the
            // widget says it does.
            class.install_action("object.select", None, |element, _, _| {
                element.grab_focus();
            });
        }
    }

    impl ObjectImpl for ObjectElement {}

    impl WidgetImpl for ObjectElement {
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            (0, 0, -1, -1)
        }

        fn snapshot(&self, _: &gtk::Snapshot) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn some_are_made_also_where_all_is_slow() {
        let mut pace = Pace::new(false);
        pace.since -= AT_A_TIME * 2;
        let made = (0..100).take_while(|_| pace.has_time()).count();
        assert_eq!((made, pace.is_short), (AT_LEAST, true));
        let mut pace = Pace::new(true);
        assert!(!pace.has_time() && pace.is_short);
    }
}
