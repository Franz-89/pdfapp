//! Where the pages are painted. It has no rule of its own: it shows the last [`Frame`], says how large
//! it is, and gives what was added to the pages its place in the accessibility tree.
//!
//! It is a [`gtk::Scrollable`], so the bars that scroll are those of a [`gtk::ScrolledWindow`]. Places in
//! the window of the editor are not exactly those of the widget: see [`Canvas::shift`].

use std::rc::{Rc, Weak};
use std::sync::Arc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk};
use pdfapp_desk::editor::{Damage, Frame, Mark, ObjectView, Picture, Screen, SheetState};
use pdfapp_linux::style;
use pdfapp_page::{Color, ImageRef, ObjectId, PageKey, Point, Rect};

use super::elements::{Element, Pace, PageElement};
use super::painting::{Ink, Painter, With, paint_target, solid};
use super::text_element::TextElement;
use crate::session::Session;

/// The 96ths of an inch in a point.
const PER_POINT: f64 = 96.0 / 72.0;

glib::wrapper! {
    pub struct Canvas(ObjectSubclass<imp::Canvas>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Scrollable;
}

impl Default for Canvas {
    fn default() -> Self {
        glib::Object::new()
    }
}

/// What the canvas asks of who owns it.
pub struct Asks {
    /// Its size is another.
    pub resized: Box<dyn Fn()>,
    /// The bars have been moved: how far, across and down.
    pub scrolled: Box<dyn Fn(f64, f64)>,
    /// The color of the text being written.
    pub ink: Box<dyn Fn() -> Option<Color>>,
    pub session: Weak<Session>,
    pub picture: Box<dyn Fn(ImageRef) -> Option<Arc<Picture>>>,
    /// A screen reader puts the keyboard on something of a page.
    pub focused: Box<dyn Fn(ObjectId)>,
}

/// A page of the accessibility tree, with what is on it.
pub struct PageView {
    pub page: PageKey,
    /// Such as "Page 3 of 10".
    pub name: String,
    /// In the window of the editor.
    pub place: Rect,
    /// What was added.
    pub objects: Vec<ObjectView>,
    /// The lines and images of the document that are in sight.
    pub pieces: Vec<ObjectView>,
}

impl Canvas {
    pub fn follow(&self, asks: Asks) {
        let _ = self.imp().asks.set(asks);
    }

    pub fn painter(&self) -> Rc<Painter> {
        self.imp().painter.clone()
    }

    /// Its size, for the editor. `None` as long as it has none.
    pub fn screen(&self) -> Option<Screen> {
        let surface = self.native()?.surface()?;
        let (width, height) = (self.width(), self.height());
        (width > 0 && height > 0).then(|| Screen {
            width: f64::from(width),
            height: f64::from(height),
            pixels: surface.scale(),
            per_point: PER_POINT,
        })
    }

    /// How far the origin of the editor is from that of the widget: less than a pixel. The editor puts the
    /// pages on whole pixels counting from its origin, and on a screen at 125% or 150% the corner of
    /// a widget can be in the middle of one.
    pub fn shift(&self) -> (f64, f64) {
        let place = || {
            let native = self.native()?;
            let pixels = native.surface()?.scale();
            let at = self.compute_point(&native, &graphene::Point::zero())?;
            let (left, top) = native.surface_transform();
            let to_pixel = |at: f64| {
                let at = at * pixels;
                let up = (at - 1e-3).ceil() - at;
                up.max(0.0) / pixels
            };
            Some((
                to_pixel(f64::from(at.x()) + left),
                to_pixel(f64::from(at.y()) + top),
            ))
        };
        place().unwrap_or_default()
    }

    /// From a point of the widget to one of the editor.
    pub fn to_editor(&self, x: f64, y: f64) -> Point {
        let shift = self.shift();
        Point::new(x - shift.0, y - shift.1)
    }

    pub fn is_being_placed(&self) -> bool {
        self.imp().is_being_placed.get()
    }

    /// What to paint from now on, and how far it is scrolled of how much there is.
    pub fn show(&self, frame: Frame, scroll: Point, content: pdfapp_page::Size) {
        let imp = self.imp();
        let damage = match &*imp.frame.borrow() {
            Some(before) => frame.changes_from(before),
            None => Damage::Everything,
        };
        imp.set_bars(frame.screen, scroll, content);
        if damage == Damage::Nothing {
            return;
        }
        let caret = caret_of(&frame);
        if caret != imp.frame.borrow().as_ref().and_then(caret_of) {
            imp.show_the_caret(caret.is_some());
        }
        imp.frame.replace(Some(frame));
        imp.shown.set(imp.shown.get() + 1);
        // GTK compares what it paints with the last time, and paints only what is different.
        self.queue_draw();
        if damage == Damage::Everything && imp.has_children() && !self.is_being_placed() {
            self.queue_allocate();
        }
    }

    /// How many frames were different from the one before.
    pub fn shown(&self) -> u64 {
        self.imp().shown.get()
    }

    pub fn has_frame(&self) -> bool {
        self.imp().frame.borrow().is_some()
    }

    pub fn clear(&self) {
        self.imp().frame.take();
        self.imp().painter.forget_all();
        for page in self.imp().pages.take() {
            page.unparent();
        }
        self.set_fallen(Vec::new());
        self.queue_draw();
    }

    /// The pages with something on them, or in sight, for who does not see them.
    /// False when some are left for the next time: see [`Pace`].
    pub fn show_elements(&self, pages: Vec<PageView>, is_moving: bool) -> bool {
        let mut pace = Pace::new(is_moving);
        self.imp().show_elements(pages, &mut pace);
        if !self.is_being_placed() {
            self.queue_allocate();
        }
        !pace.is_short
    }

    /// The element of something on a page.
    pub fn element_of(&self, id: ObjectId) -> Option<Element> {
        let pages = self.imp().pages.borrow();
        pages.iter().find_map(|page| page.element_of(id))
    }

    /// The letters of the text being written are different, and the rest is not.
    pub fn tell_what_is_written(&self) {
        if let Some(text) = self.text() {
            text.tell_what_changed();
        }
    }

    /// The text that is being written.
    pub fn written(&self) -> Option<ObjectId> {
        self.text().map(|text| text.id())
    }

    fn text(&self) -> Option<TextElement> {
        let pages = self.imp().pages.borrow();
        pages.iter().find_map(PageElement::text)
    }

    /// A line to read under the text being written, which is there.
    pub fn set_warning(&self, warning: Option<(&str, Rect)>) {
        let imp = self.imp();
        let is_there = warning.is_some();
        if let Some((words, under)) = warning {
            imp.warned.set(under);
            if imp.warning.label() != words {
                imp.warning.set_label(words);
            }
        }
        if imp.warning.is_visible() != is_there {
            imp.warning.set_visible(is_there);
        }
        if is_there {
            self.queue_allocate();
        }
    }

    /// The place of what an image that is held over the pages would replace.
    pub fn mark(&self, place: Option<Rect>) {
        if self.imp().marked.replace(place) != place {
            self.queue_draw();
        }
    }

    /// What is written on the pages that cannot be drawn, one for each.
    pub fn set_fallen(&self, words: Vec<(PageKey, gtk::Widget)>) {
        let mut fallen = self.imp().fallen.borrow_mut();
        for (_, old) in fallen.drain(..) {
            old.unparent();
        }
        for (_, new) in &words {
            new.set_parent(self);
        }
        *fallen = words;
        drop(fallen);
        self.queue_allocate();
    }

    pub fn fallen(&self) -> Vec<PageKey> {
        self.imp()
            .fallen
            .borrow()
            .iter()
            .map(|(page, _)| *page)
            .collect()
    }

    /// Something is to be seen of all the pages in sight.
    pub fn is_drawn(&self) -> bool {
        let frame = self.imp().frame.borrow();
        let is_there = |frame: &Frame| {
            let mut pages = frame.pages.iter();
            pages.all(|page| page.sheet != SheetState::Waiting)
        };
        frame.as_ref().is_some_and(is_there)
    }

    /// And it is no longer something smaller made larger. What is all of one color has one pixel.
    pub fn is_sharp(&self) -> bool {
        let frame = self.imp().frame.borrow();
        let is_sharp = |frame: &Frame| {
            let mut marks = frame.pages.iter().flat_map(|page| &page.marks);
            marks.all(|mark| match mark {
                Mark::Tile(tile) | Mark::Multiply(tile) => {
                    let (from, to) = (tile.from.size(), tile.to.size());
                    let scale = to.width * frame.screen.pixels / from.width;
                    (scale - 1.0).abs() < 0.01 || tile.picture.bitmap.width <= 1
                }
                _ => true,
            })
        };
        self.is_drawn() && frame.as_ref().is_some_and(is_sharp)
    }

    /// A text is being written, and is on the screen.
    pub fn has_caret(&self) -> bool {
        let frame = self.imp().frame.borrow();
        frame.as_ref().and_then(caret_of).is_some()
    }

    /// Something of the document is painted here and not by the engine, as while it is moved.
    pub fn has_something_in_hand(&self) -> bool {
        let frame = self.imp().frame.borrow();
        let mut pages = frame.iter().flat_map(|frame| &frame.pages);
        pages.any(|page| {
            let mut marks = page.marks.iter();
            marks.any(|mark| matches!(mark, Mark::Object { .. } | Mark::Caret { .. }))
        })
    }

    /// The pages in sight that cannot be drawn.
    pub fn failed(&self) -> Vec<PageKey> {
        let frame = self.imp().frame.borrow();
        let pages = frame.iter().flat_map(|frame| &frame.pages);
        let failed = pages.filter(|page| page.sheet == SheetState::Failed);
        failed.map(|page| page.page).collect()
    }
}

fn caret_of(frame: &Frame) -> Option<(Point, Point)> {
    let mut marks = frame.pages.iter().flat_map(|page| &page.marks);
    marks.find_map(|mark| match mark {
        Mark::Caret { from, to } => Some((*from, *to)),
        _ => None,
    })
}

mod imp {
    use std::cell::{Cell, OnceCell, RefCell};
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};

    use pdfapp_page::Size;

    use super::*;

    #[derive(Default)]
    pub struct Canvas {
        pub asks: OnceCell<Asks>,
        pub frame: RefCell<Option<Frame>>,
        pub painter: Rc<Painter>,
        pub is_being_placed: Cell<bool>,
        pub shown: Cell<u64>,
        /// The caret is seen, now that it blinks.
        is_caret_on: Cell<bool>,
        blinking: RefCell<Option<glib::SourceId>>,
        pub warning: gtk::Label,
        /// What the warning is about.
        pub warned: Cell<Rect>,
        pub marked: Cell<Option<Rect>>,
        /// The bars follow the editor, and not the person.
        is_following: Cell<bool>,
        bars: RefCell<[Option<(gtk::Adjustment, glib::SignalHandlerId)>; 2]>,
        pub pages: RefCell<Vec<PageElement>>,
        pub fallen: RefCell<Vec<(PageKey, gtk::Widget)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Canvas {
        const NAME: &'static str = "DeskCanvas";
        type Type = super::Canvas;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::Scrollable,);

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("canvas");
            class.set_accessible_role(gtk::AccessibleRole::Group);
        }
    }

    impl ObjectImpl for Canvas {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                let names = [
                    "hadjustment",
                    "vadjustment",
                    "hscroll-policy",
                    "vscroll-policy",
                ];
                names
                    .map(glib::ParamSpecOverride::for_interface::<gtk::Scrollable>)
                    .to_vec()
            })
        }

        fn set_property(&self, _: usize, value: &glib::Value, spec: &glib::ParamSpec) {
            match spec.name() {
                "hadjustment" => self.set_bar(0, value.get().ok().flatten()),
                "vadjustment" => self.set_bar(1, value.get().ok().flatten()),
                // It is always as large as the window.
                _ => {}
            }
        }

        fn property(&self, _: usize, spec: &glib::ParamSpec) -> glib::Value {
            let bar = |which: usize| {
                let bars = self.bars.borrow();
                bars[which].as_ref().map(|(bar, _)| bar.clone()).to_value()
            };
            match spec.name() {
                "hadjustment" => bar(0),
                "vadjustment" => bar(1),
                _ => gtk::ScrollablePolicy::Minimum.to_value(),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();
            let canvas = self.obj();
            canvas.set_focusable(true);
            canvas.set_overflow(gtk::Overflow::Hidden);
            self.warning.set_wrap(true);
            self.warning.set_xalign(0.0);
            self.warning.set_max_width_chars(48);
            self.warning.set_can_target(false);
            self.warning.set_visible(false);
            self.warning.set_css_classes(&["osd", "warning-below"]);
            self.warning.set_parent(&*canvas);
        }

        fn dispose(&self) {
            for (_, one) in self.fallen.take() {
                one.unparent();
            }
            for page in self.pages.take() {
                page.unparent();
            }
            self.warning.unparent();
            if let Some(blinking) = self.blinking.take() {
                blinking.remove();
            }
            for (bar, heard) in self.bars.take().into_iter().flatten() {
                bar.disconnect(heard);
            }
        }
    }

    impl ScrollableImpl for Canvas {}

    impl Canvas {
        fn set_bar(&self, which: usize, bar: Option<gtk::Adjustment>) {
            let bar = bar.map(|bar| {
                let this = self.obj().downgrade();
                let heard = bar.connect_value_changed(move |_| {
                    if let Some(canvas) = this.upgrade() {
                        canvas.imp().bars_moved();
                    }
                });
                (bar, heard)
            });
            let before = std::mem::replace(&mut self.bars.borrow_mut()[which], bar);
            if let Some((bar, heard)) = before {
                bar.disconnect(heard);
            }
        }

        fn bars_moved(&self) {
            if self.is_following.get() {
                return;
            }
            let value = |which: usize| {
                let bars = self.bars.borrow();
                bars[which].as_ref().map_or(0.0, |(bar, _)| bar.value())
            };
            if let Some(asks) = self.asks.get() {
                (asks.scrolled)(value(0), value(1));
            }
        }

        pub fn set_bars(&self, screen: Screen, scroll: Point, content: Size) {
            let bars = self.bars.borrow().each_ref().map(|bar| {
                let bar = bar.as_ref();
                bar.map(|(bar, _)| bar.clone())
            });
            self.is_following.set(true);
            for (bar, at, all, seen) in [
                (&bars[0], scroll.x, content.width, screen.width),
                (&bars[1], scroll.y, content.height, screen.height),
            ] {
                if let Some(bar) = bar {
                    // As large as the window but for the rounding: there is nothing to scroll.
                    let all = if all < seen + 0.5 { seen } else { all };
                    bar.configure(at, 0.0, all, seen * 0.1, seen * 0.9, seen);
                }
            }
            self.is_following.set(false);
        }

        /// It is seen at once after each change, and then blinks as everywhere in the system: for a while, not
        /// to keep the computer awake.
        pub fn show_the_caret(&self, is_there: bool) {
            if let Some(blinking) = self.blinking.take() {
                blinking.remove();
            }
            self.is_caret_on.set(is_there);
            let settings = gtk::Settings::default().filter(|_| is_there);
            let Some(settings) = settings.filter(|settings| settings.is_gtk_cursor_blink()) else {
                return;
            };
            let half =
                Duration::from_millis((settings.gtk_cursor_blink_time() / 2).max(100) as u64);
            let last = Duration::from_secs(settings.gtk_cursor_blink_timeout().max(1) as u64);
            let (start, this) = (Instant::now(), self.obj().downgrade());
            let blinking = glib::timeout_add_local(half, move || {
                let Some(canvas) = this.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                let imp = canvas.imp();
                let is_over = start.elapsed() > last;
                imp.is_caret_on.set(is_over || !imp.is_caret_on.get());
                canvas.queue_draw();
                if is_over {
                    imp.blinking.take();
                    return glib::ControlFlow::Break;
                }
                glib::ControlFlow::Continue
            });
            self.blinking.replace(Some(blinking));
        }

        pub fn has_children(&self) -> bool {
            self.warning.is_visible()
                || !self.pages.borrow().is_empty()
                || !self.fallen.borrow().is_empty()
        }

        pub fn show_elements(&self, views: Vec<PageView>, pace: &mut Pace) {
            let canvas = self.obj();
            let mut before = self.pages.take();
            let mut now = Vec::new();
            for view in views {
                let same = before.iter().position(|page| page.page() == view.page);
                let page = match same {
                    Some(place) => before.remove(place),
                    None => {
                        let page = PageElement::new(view.page);
                        page.set_parent(&*canvas);
                        page
                    }
                };
                let this = canvas.downgrade();
                let session = self
                    .asks
                    .get()
                    .map_or_else(Weak::new, |asks| asks.session.clone());
                let focused = move |id| {
                    if let Some(canvas) = this.upgrade()
                        && let Some(asks) = canvas.imp().asks.get()
                    {
                        (asks.focused)(id);
                    }
                };
                page.show(view, &session, focused, pace);
                now.push(page);
            }
            for old in before {
                if old.focus_child().is_some() {
                    canvas.grab_focus();
                }
                match old.empty(pace) {
                    true => old.unparent(),
                    false => now.push(old),
                }
            }
            // They are read in the order of the pages.
            now.sort_by_key(PageElement::page);
            let mut last: Option<PageElement> = None;
            for page in &now {
                page.insert_after(&*canvas, last.as_ref());
                last = Some(page.clone());
            }
            self.pages.replace(now);
        }

        fn place_children(&self) {
            let (left, top) = self.obj().shift();
            let frame = self.frame.borrow();
            let shown = |page: PageKey| {
                let mut pages = frame.iter().flat_map(|frame| &frame.pages);
                pages.find(|one| one.page == page).map(|one| one.place)
            };
            let move_to = |x: f64, y: f64| {
                let at = graphene::Point::new((x + left) as f32, (y + top) as f32);
                gsk::Transform::new().translate(&at)
            };
            for page in &*self.pages.borrow() {
                let place = shown(page.page()).unwrap_or(page.place());
                let size = place.size();
                page.measure(gtk::Orientation::Horizontal, -1);
                let (width, height) = (size.width.round() as i32, size.height.round() as i32);
                let there = move_to(place.left, place.top);
                page.allocate(width.max(1), height.max(1), -1, Some(there));
            }
            if self.warning.is_visible() {
                let (under, room) = (self.warned.get(), self.obj().width());
                let (_, natural, _, _) = self.warning.measure(gtk::Orientation::Horizontal, -1);
                let width = natural.min(room - 16).max(1);
                let height = self.warning.measure(gtk::Orientation::Vertical, width).1;
                // Under the text, or over it where there is no room, and never out of sight.
                let last = f64::from(self.obj().height() - height - 8);
                let below = under.bottom + 8.0;
                let top = match below > last {
                    true => (under.top - f64::from(height) - 8.0).max(8.0),
                    false => below.max(8.0),
                };
                let left = under.left.clamp(8.0, f64::from((room - width - 8).max(8)));
                let there = move_to(left.round(), top.round());
                self.warning.allocate(width, height, -1, Some(there));
            }
            for (page, words) in &*self.fallen.borrow() {
                let place = shown(*page);
                words.set_child_visible(place.is_some());
                let Some(place) = place else { continue };
                // As wide as the page lets it, in the middle.
                let least = words.measure(gtk::Orientation::Horizontal, -1);
                let width = (place.size().width as i32 - 24).clamp(least.0, least.1.max(least.0));
                let height = words.measure(gtk::Orientation::Vertical, width).1;
                let middle = place.center();
                let there = move_to(
                    (middle.x - f64::from(width) / 2.0).round(),
                    (middle.y - f64::from(height) / 2.0).round(),
                );
                words.allocate(width, height, -1, Some(there));
            }
        }
    }

    impl WidgetImpl for Canvas {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            for (_, words) in &*self.fallen.borrow() {
                words.measure(orientation, -1);
            }
            self.warning.measure(orientation, -1);
            (160, 400, -1, -1)
        }

        fn size_allocate(&self, _: i32, _: i32, _: i32) {
            self.is_being_placed.set(true);
            if let Some(asks) = self.asks.get() {
                (asks.resized)();
            }
            self.is_being_placed.set(false);
            self.place_children();
        }

        fn realize(&self) {
            self.parent_realize();
            let native = self.obj().native();
            let renderer = native.as_ref().and_then(|native| native.renderer());
            self.painter.paint_for(renderer.as_ref());
            // The window has gone to another screen.
            let surface = native.and_then(|native| native.surface());
            if let Some(surface) = surface {
                let this = self.obj().downgrade();
                surface.connect_scale_notify(move |_| {
                    if let Some(canvas) = this.upgrade() {
                        canvas.queue_allocate();
                    }
                });
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let canvas = self.obj();
            if let Some(frame) = &*self.frame.borrow() {
                let shift = canvas.shift();
                let look = adw::StyleManager::default();
                let accent = style::accent(look.is_dark()).background;
                let ink = Ink {
                    accent: gdk::RGBA::parse(accent).unwrap_or(gdk::RGBA::BLACK),
                    edge: look.is_high_contrast().then(|| canvas.color()),
                    pixel: 1.0 / frame.screen.pixels,
                    caret: self
                        .asks
                        .get()
                        .filter(|_| self.is_caret_on.get())
                        .and_then(|asks| (asks.ink)())
                        .map(solid),
                };
                let picture = |image| self.asks.get().and_then(|asks| (asks.picture)(image));
                snapshot.save();
                snapshot.translate(&graphene::Point::new(shift.0 as f32, shift.1 as f32));
                let letters = |text: &str| canvas.create_pango_layout(Some(text));
                let with = With {
                    pixels: frame.screen.pixels,
                    pictures: &picture,
                    letters: &letters,
                    accent: ink.accent,
                };
                self.painter.paint(snapshot, frame, &ink, with);
                if let Some(place) = self.marked.get() {
                    paint_target(snapshot, place, &ink.accent);
                }
                snapshot.restore();
            }
            for (_, words) in &*self.fallen.borrow() {
                canvas.snapshot_child(words, snapshot);
            }
            canvas.snapshot_child(&self.warning, snapshot);
        }

        /// Tab goes from an object to the next in the editor, and then out of here: it does not stop
        /// at each element of the tree. It stops at the buttons of the pages that cannot be drawn.
        fn focus(&self, direction: gtk::DirectionType) -> bool {
            let canvas = self.obj();
            let is_back = direction == gtk::DirectionType::TabBackward;
            if !is_back && direction != gtk::DirectionType::TabForward {
                return false;
            }
            let mut stops: Vec<gtk::Widget> = vec![canvas.clone().upcast()];
            let fallen = self.fallen.borrow();
            let fallen = fallen.iter().filter(|(_, words)| words.is_child_visible());
            stops.extend(fallen.map(|(_, words)| words.clone()));
            let child = canvas.focus_child();
            let now = match child {
                Some(child) => Some(stops.iter().position(|stop| *stop == child).unwrap_or(0)),
                None => canvas.is_focus().then_some(0),
            };
            let next = match now {
                None if is_back => stops.last(),
                None => stops.first(),
                Some(now) if is_back => now.checked_sub(1).and_then(|next| stops.get(next)),
                Some(now) => stops.get(now + 1),
            };
            next.is_some_and(|next| match next == canvas.upcast_ref::<gtk::Widget>() {
                true => canvas.grab_focus(),
                false => next.child_focus(direction),
            })
        }
    }
}
