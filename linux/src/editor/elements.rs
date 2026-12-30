//! What was added to the pages, for who does not see it: an element for each object, inside that of its
//! page, with its name and its place. Nothing of them is painted, and the pointer goes through them.
//!
//! The object selected has the keyboard, so that a screen reader says it: its keys go to the canvas,
//! which is around it.

use std::cell::{Cell, RefCell};

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::accessible::{Property, State};
use gtk::{glib, graphene, gsk};
use pdfapp_desk::editor::ObjectView;
use pdfapp_page::{ObjectId, PageKey, Point, Rect};

use super::canvas::PageView;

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

    pub fn element_of(&self, id: ObjectId) -> Option<ObjectElement> {
        let objects = self.imp().objects.borrow();
        objects.iter().find(|object| object.id() == id).cloned()
    }

    pub fn show(&self, view: PageView, focused: impl Fn(ObjectId) + Clone + 'static) {
        let imp = self.imp();
        if *imp.name.borrow() != view.name {
            self.update_property(&[Property::Label(&view.name)]);
            imp.name.replace(view.name);
        }
        imp.place.set(view.place);
        let mut before = imp.objects.take();
        let mut now: Vec<ObjectElement> = Vec::new();
        for object in view.objects {
            let same = before.iter().position(|one| one.id() == object.id);
            let element = match same {
                Some(place) => before.remove(place),
                None => {
                    let element = ObjectElement::new(object.id);
                    let (id, focused) = (object.id, focused.clone());
                    element.connect_has_focus_notify(move |element| {
                        if element.has_focus() {
                            focused(id);
                        }
                    });
                    element
                }
            };
            element.insert_after(self, now.last());
            let origin = Point::new(view.place.left, view.place.top);
            element.show(&object, object.place.moved(Point::default() - origin));
            now.push(element);
        }
        for old in before {
            if old.has_focus()
                && let Some(canvas) = self.parent()
            {
                canvas.grab_focus();
            }
            old.unparent();
        }
        imp.objects.replace(now);
        self.queue_allocate();
    }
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

    fn show(&self, object: &ObjectView, place: Rect) {
        let imp = self.imp();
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
        pub objects: RefCell<Vec<super::ObjectElement>>,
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
                object.unparent();
            }
        }
    }

    impl WidgetImpl for PageElement {
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            (0, 0, -1, -1)
        }

        fn size_allocate(&self, _: i32, _: i32, _: i32) {
            for object in &*self.objects.borrow() {
                put(object, object.imp().place.get());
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
