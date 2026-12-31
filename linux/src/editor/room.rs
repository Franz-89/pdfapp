//! Holds the editor in the room that there is.
//!
//! What is over an overlay gets at least the height that it would need at its narrowest. There some words
//! above the pages, such as what came of saving, take a line each, and the bar below the pages would end under
//! the edge of the window. This one asks for no height, and gives its child the one of the window.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;

glib::wrapper! {
    pub struct Room(ObjectSubclass<imp::Room>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Room {
    pub fn with(child: &impl IsA<gtk::Widget>) -> Room {
        let room: Room = glib::Object::new();
        child.set_parent(&room);
        room
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Room;

    #[glib::object_subclass]
    impl ObjectSubclass for Room {
        const NAME: &'static str = "DeskRoom";
        type Type = super::Room;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            // Not "presentation", which takes away also what is inside.
            class.set_accessible_role(gtk::AccessibleRole::Generic);
        }
    }

    impl ObjectImpl for Room {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_overflow(gtk::Overflow::Hidden);
        }

        fn dispose(&self) {
            if let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Room {
        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let Some(child) = self.obj().first_child() else {
                return (0, 0, -1, -1);
            };
            let (least, natural, _, _) = child.measure(orientation, for_size);
            match orientation {
                gtk::Orientation::Horizontal => (least, natural, -1, -1),
                _ => (0, natural, -1, -1),
            }
        }

        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            if let Some(child) = self.obj().first_child() {
                let least = child.measure(gtk::Orientation::Vertical, width).0;
                child.allocate(width, height.max(least), -1, None);
            }
        }
    }
}
