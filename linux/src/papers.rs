//! The picture of a desk without documents: some sheets, which open when something is about to
//! be dropped on them.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk};

glib::wrapper! {
    pub struct Papers(ObjectSubclass<imp::Papers>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for Papers {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl Papers {
    pub fn set_open(&self, is_open: bool) {
        self.imp().move_to(if is_open { 1.0 } else { 0.0 });
    }
}

mod imp {
    use std::cell::{Cell, RefCell};

    use super::*;

    const SIZE: (i32, i32) = (170, 140);
    const SHEET: (f32, f32) = (86.0, 114.0);

    #[derive(Default)]
    pub struct Papers {
        openness: Cell<f64>,
        opening: RefCell<Option<adw::TimedAnimation>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Papers {
        const NAME: &'static str = "DeskPapers";
        type Type = super::Papers;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("papers");
            class.set_accessible_role(gtk::AccessibleRole::Presentation);
        }
    }

    impl ObjectImpl for Papers {}

    impl Papers {
        pub fn move_to(&self, to: f64) {
            if let Some(opening) = self.opening.take() {
                opening.pause();
            }
            let papers = self.obj().downgrade();
            let open = adw::CallbackAnimationTarget::new(move |openness| {
                if let Some(papers) = papers.upgrade() {
                    papers.imp().openness.set(openness);
                    papers.queue_draw();
                }
            });
            let opening =
                adw::TimedAnimation::new(&*self.obj(), self.openness.get(), to, 180, open);
            opening.play();
            self.opening.replace(Some(opening));
        }

        /// One sheet around the origin. The one on top has something written.
        fn draw(&self, snapshot: &gtk::Snapshot, is_written: bool) {
            let (width, height) = SHEET;
            let is_dark = adw::StyleManager::default().is_dark();
            let gray = |level: f32| gdk::RGBA::new(level, level, level, 1.0);
            let (paper, line) = if is_dark {
                (gray(0.27), gray(0.42))
            } else {
                (gray(1.0), gray(0.86))
            };
            let page = graphene::Rect::new(-width / 2.0, -height / 2.0, width, height);
            let outline = gsk::RoundedRect::from_rect(page, 6.0);
            let shadow = |alpha| gdk::RGBA::new(0.0, 0.0, 0.0, alpha);
            snapshot.append_outset_shadow(&outline, &shadow(0.18), 0.0, 1.0, 0.0, 6.0);
            snapshot.append_outset_shadow(&outline, &shadow(0.12), 0.0, 0.0, 1.0, 0.0);
            snapshot.push_rounded_clip(&outline);
            snapshot.append_color(&paper, &page);
            snapshot.pop();
            if !is_written {
                return;
            }
            // The first line has the green of the app, which is the color of this element.
            let lines = [
                (-0.28, 0.30, 6.0, self.obj().color()),
                (-0.08, 0.64, 4.0, line),
                (0.07, 0.64, 4.0, line),
                (0.22, 0.42, 4.0, line),
            ];
            for (y, length, thickness, color) in lines {
                let line = graphene::Rect::new(
                    -width * 0.32,
                    height * y - thickness / 2.0,
                    width * length,
                    thickness,
                );
                snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(line, thickness / 2.0));
                snapshot.append_color(&color, &line);
                snapshot.pop();
            }
        }
    }

    impl WidgetImpl for Papers {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let size = match orientation {
                gtk::Orientation::Horizontal => SIZE.0,
                _ => SIZE.1,
            };
            (size, size, -1, -1)
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let openness = self.openness.get() as f32;
            let center = (self.obj().width() as f32, self.obj().height() as f32);
            let shift = 13.0 * openness;
            for (index, (angle, x)) in [
                (9.0 + 9.0 * openness, shift),
                (-7.0 - 9.0 * openness, -shift),
                (0.0, 0.0),
            ]
            .into_iter()
            .enumerate()
            {
                snapshot.save();
                snapshot.translate(&graphene::Point::new(center.0 / 2.0 + x, center.1 / 2.0));
                snapshot.rotate(angle);
                self.draw(snapshot, index == 2);
                snapshot.restore();
            }
        }
    }
}
