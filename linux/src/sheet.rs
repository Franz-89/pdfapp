//! A document as a sheet of paper: its first page, turned as the tool will turn it, with the
//! marks on its corners.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk};

/// The shape of a page not known yet: A4, the most common.
const A4: (f32, f32) = (595.0, 842.0);
/// How far around a sheet its ring goes: the line, and a little space inside.
const RING: f32 = 6.0;
/// How long turning takes, in milliseconds.
const TURN: u32 = 200;

glib::wrapper! {
    pub struct Sheet(ObjectSubclass<imp::Sheet>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for Sheet {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl Sheet {
    /// The room for the page, which stands on its bottom.
    pub fn set_room(&self, width: i32, height: i32) {
        if self.imp().room.replace((width, height)) != (width, height) {
            self.queue_resize();
        }
    }

    /// The size of the page, or `None` when it is not known.
    pub fn set_page(&self, size: Option<(f32, f32)>) {
        if self.imp().page.replace(size) != size {
            self.queue_allocate();
            self.queue_draw();
        }
    }

    pub fn has_picture(&self) -> bool {
        self.imp().picture.borrow().is_some()
    }

    pub fn set_picture(&self, picture: Option<gdk::Texture>) {
        self.imp().picture.replace(picture);
        self.queue_draw();
    }

    /// Clockwise, in degrees.
    pub fn set_angle(&self, angle: u16, is_animated: bool) {
        let imp = self.imp();
        let to = f64::from(angle);
        if imp.target.replace(to) == to && is_animated {
            return;
        }
        if let Some(turning) = imp.turning.take() {
            turning.pause();
        }
        // The short way round.
        let from = to - shortest(imp.angle.get(), to);
        if !is_animated || from == to {
            return imp.turn(to);
        }
        let sheet = self.downgrade();
        let turn = adw::CallbackAnimationTarget::new(move |angle| {
            if let Some(sheet) = sheet.upgrade() {
                sheet.imp().turn(angle);
            }
        });
        // It is over at once when the system asks for no animations.
        let turning = adw::TimedAnimation::new(self, from, to, TURN, turn);
        turning.play();
        imp.turning.replace(Some(turning));
    }

    /// What is drawn on the page when there is nothing to see of it.
    pub fn set_symbol(&self, icon: Option<&str>) {
        let symbol = &self.imp().symbol;
        symbol.set_icon_name(icon);
        symbol.set_visible(icon.is_some());
    }

    /// Its place in the result.
    pub fn set_number(&self, number: Option<&str>) {
        let label = &self.imp().number;
        label.set_label(number.unwrap_or_default());
        label.set_visible(number.is_some());
    }

    pub fn set_marks(&self, has_warning: bool, is_signed: bool) {
        self.imp().warning.set_visible(has_warning);
        self.imp().signature.set_visible(is_signed);
    }

    /// The page alone, smaller or larger than here, as when it is dragged. Gives the size it takes.
    pub fn draw_alone(&self, snapshot: &gtk::Snapshot, scale: f32) -> (f32, f32) {
        self.imp().draw_alone(snapshot, scale)
    }

    /// The button on its corner.
    pub fn remove_button(&self) -> gtk::Button {
        self.imp().remove.clone()
    }
}

/// How much to turn from an angle to another, from -180 to 180.
fn shortest(from: f64, to: f64) -> f64 {
    (to - from + 180.0).rem_euclid(360.0) - 180.0
}

mod imp {
    use std::cell::{Cell, RefCell};

    use pdfapp_linux::icons;

    use super::*;

    #[derive(Default)]
    pub struct Sheet {
        pub room: Cell<(i32, i32)>,
        pub page: Cell<Option<(f32, f32)>>,
        pub picture: RefCell<Option<gdk::Texture>>,
        pub angle: Cell<f64>,
        pub target: Cell<f64>,
        pub turning: RefCell<Option<adw::TimedAnimation>>,
        pub symbol: gtk::Image,
        pub number: gtk::Label,
        pub warning: gtk::Image,
        pub signature: gtk::Image,
        pub remove: gtk::Button,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Sheet {
        const NAME: &'static str = "DeskSheet";
        type Type = super::Sheet;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            // Not "sheet": libadwaita calls so a part of its dialogs, which would take the style.
            class.set_css_name("paper");
            // What it shows is in the name of the document.
            class.set_accessible_role(gtk::AccessibleRole::Presentation);
        }
    }

    impl ObjectImpl for Sheet {
        fn constructed(&self) {
            self.parent_constructed();
            self.number.add_css_class("number");
            self.warning.set_icon_name(Some(icons::WARNING));
            self.warning.add_css_class("warning");
            self.signature.set_icon_name(Some(icons::SIGNED));
            self.signature.add_css_class("signature");
            self.remove.set_icon_name("window-close-symbolic");
            self.remove.set_css_classes(&["osd", "circular", "remove"]);
            // The keyboard has Delete, which works on all the selected documents.
            self.remove.set_focusable(false);
            for child in self.children() {
                child.set_visible(false);
                child.set_parent(&*self.obj());
            }
        }

        fn dispose(&self) {
            self.children().iter().for_each(|child| child.unparent());
        }
    }

    impl Sheet {
        fn children(&self) -> [gtk::Widget; 5] {
            [
                self.symbol.clone().upcast(),
                self.number.clone().upcast(),
                self.warning.clone().upcast(),
                self.signature.clone().upcast(),
                self.remove.clone().upcast(),
            ]
        }

        pub fn turn(&self, angle: f64) {
            self.angle.set(angle);
            self.obj().queue_allocate();
            self.obj().queue_draw();
        }

        /// The center of the page, its size before turning it, and the room it takes.
        fn place(&self) -> ((f32, f32), (f32, f32), (f32, f32)) {
            let (width, height) = self.room.get();
            let (width, height) = (width as f32, height as f32);
            let (across, down) = self.page.get().unwrap_or(A4);
            let (across, down) = (across.max(1.0), down.max(1.0));
            let scale = |across: f32, down: f32| (width / across).min(height / down);
            let angle = self.angle.get().to_radians();
            let (sine, cosine) = (angle.sin().abs() as f32, angle.cos().abs() as f32);
            // On its side it has another size: from one to the other while it turns.
            let share = sine * sine;
            let scale = scale(across, down) * (1.0 - share) + scale(down, across) * share;
            let (across, down) = (across * scale, down * scale);
            let taken = (across * cosine + down * sine, across * sine + down * cosine);
            let center = (width / 2.0, height - taken.1 / 2.0);
            (center, (across, down), taken)
        }
    }

    impl Sheet {
        fn draw_page(&self, snapshot: &gtk::Snapshot, page: &graphene::Rect) {
            let paper = match self.page.get() {
                Some(_) => gdk::RGBA::WHITE,
                None => gdk::RGBA::new(0.92, 0.92, 0.92, 1.0),
            };
            snapshot.append_color(&paper, page);
            if let Some(picture) = &*self.picture.borrow() {
                // The filter for small pictures mixes in one of half the size, which blurs those
                // that are only a little larger than the sheet.
                let across = page.width() * self.obj().scale_factor() as f32;
                let is_much_larger = picture.width() as f32 > across * 2.0;
                // Without a graphics card GTK paints a picture with a filter at a pixel for each unit of the
                // window, and then enlarges it: on a screen at 200% it would be blurred.
                let renderer = self.obj().native().and_then(|native| native.renderer());
                let is_cairo = renderer.is_some_and(|one| one.is::<gsk::CairoRenderer>());
                match is_much_larger && !is_cairo {
                    true => {
                        let filter = gsk::ScalingFilter::Trilinear;
                        snapshot.append_scaled_texture(picture, filter, page);
                    }
                    false => snapshot.append_texture(picture, page),
                }
            }
        }

        /// The page alone, as it is turned, and the size it takes.
        pub fn draw_alone(&self, snapshot: &gtk::Snapshot, scale: f32) -> (f32, f32) {
            let (_, (width, height), taken) = self.place();
            let taken = (taken.0 * scale, taken.1 * scale);
            snapshot.save();
            snapshot.translate(&graphene::Point::new(taken.0 / 2.0, taken.1 / 2.0));
            snapshot.scale(scale, scale);
            snapshot.rotate(self.angle.get() as f32);
            let page = graphene::Rect::new(-width / 2.0, -height / 2.0, width, height);
            self.draw_page(snapshot, &page);
            let edge = gdk::RGBA::new(0.0, 0.0, 0.0, 0.35);
            let outline = gsk::RoundedRect::from_rect(page, 0.0);
            snapshot.append_border(&outline, &[1.0; 4], &[edge; 4]);
            snapshot.restore();
            taken
        }
    }

    impl WidgetImpl for Sheet {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            for child in self.children() {
                child.measure(orientation, -1);
            }
            let room = self.room.get();
            let size = match orientation {
                gtk::Orientation::Horizontal => room.0,
                _ => room.1,
            };
            (size, size, -1, -1)
        }

        fn size_allocate(&self, _: i32, _: i32, _: i32) {
            let (center, _, taken) = self.place();
            let (left, right) = (center.0 - taken.0 / 2.0, center.0 + taken.0 / 2.0);
            let (top, bottom) = (center.1 - taken.1 / 2.0, center.1 + taken.1 / 2.0);
            let places = [
                center,
                (left + 2.0, top + 2.0),
                (right - 2.0, bottom - 4.0),
                (left + 4.0, bottom - 4.0),
                (right - 1.0, top + 1.0),
            ];
            // In the order of the children.
            for (child, (x, y)) in self.children().into_iter().zip(places) {
                if !child.is_visible() {
                    continue;
                }
                let (_, size) = child.preferred_size();
                let x = x - size.width() as f32 / 2.0;
                let y = y - size.height() as f32 / 2.0;
                let move_there =
                    gsk::Transform::new().translate(&graphene::Point::new(x.round(), y.round()));
                child.allocate(size.width(), size.height(), -1, Some(move_there));
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let ((x, y), (width, height), taken) = self.place();
            snapshot.save();
            snapshot.translate(&graphene::Point::new(x, y));
            snapshot.rotate(self.angle.get() as f32);
            let page = graphene::Rect::new(-width / 2.0, -height / 2.0, width, height);
            let outline = gsk::RoundedRect::from_rect(page, 2.0);
            let shadow = |alpha| gdk::RGBA::new(0.0, 0.0, 0.0, alpha);
            snapshot.append_outset_shadow(&outline, &shadow(0.22), 0.0, 1.0, 0.0, 5.0);
            // A white page on a white desk still has an edge.
            let is_sharp = adw::StyleManager::default().is_high_contrast();
            let edge = shadow(if is_sharp { 0.8 } else { 0.12 });
            snapshot.append_outset_shadow(&outline, &edge, 0.0, 0.0, 1.0, 0.0);
            snapshot.push_rounded_clip(&outline);
            self.draw_page(snapshot, &page);
            snapshot.pop();
            snapshot.restore();
            // In the grid of the pages the styles give a color to the ring of those selected.
            let ring = self.obj().color();
            if ring.alpha() > 0.0 {
                let around = graphene::Rect::new(
                    x - taken.0 / 2.0 - RING,
                    y - taken.1 / 2.0 - RING,
                    taken.0 + 2.0 * RING,
                    taken.1 + 2.0 * RING,
                );
                let outline = gsk::RoundedRect::from_rect(around, RING);
                snapshot.append_border(&outline, &[RING - 2.0; 4], &[ring; 4]);
            }
            for child in self.children() {
                self.obj().snapshot_child(&child, snapshot);
            }
        }
    }
}
