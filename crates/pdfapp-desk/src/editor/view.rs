//! Where the pages are in the window. The only place that turns a point of the window in a point of
//! a page, and back.

use std::ops::Range;

use pdfapp_core::PageSize;
use pdfapp_page::{Matrix, PageKey, Point, Rect, Size};

/// The part of the window where the pages are, in the units of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub width: f64,
    pub height: f64,
    /// Pixels of the screen in a unit of the window: 2 on most Macs, 1.25 for a screen at 125%.
    pub pixels: f64,
    /// Units of the window in a point of the page at 100%: 1 on the Mac, 96/72 where a unit is a
    /// 96th of an inch, as on Windows and Linux.
    pub per_point: f64,
}

/// A zoom that follows the size of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fit {
    Width,
    /// The whole page.
    Page,
}

/// Around and between the pages, in units of the window at every zoom.
const GAP: f64 = 16.0;

pub(crate) const MIN_ZOOM: f64 = 0.25;
pub(crate) const MAX_ZOOM: f64 = 8.0;

/// Something that stays where it is in the window while the zoom or the window change: a point of a
/// page and, when it is between two pages or beside them, how far it is from the nearest edge, in
/// units of the window. What is around the pages has the same size at every zoom.
#[derive(Clone, Copy, Debug)]
struct Anchor {
    page: PageKey,
    on_page: Point,
    beside: Point,
}

/// The pages one below the other, the zoom, and how far they are scrolled.
#[derive(Clone, Debug)]
pub struct View {
    screen: Screen,
    sizes: Vec<Size>,
    /// The heights of the pages before each, added up.
    before: Vec<f64>,
    widest: f64,
    zoom: f64,
    fit: Option<Fit>,
    /// The page that the fit is about: another can be of another size.
    fitted: PageKey,
    /// The point of the whole that is in the top left corner of the window.
    scroll: Point,
}

fn is_length(value: f64) -> bool {
    value.is_finite() && value > 0.0
}

impl View {
    pub(crate) fn new(pages: &[PageSize]) -> View {
        let size = |page: &PageSize| {
            Size::new(
                f64::from(page.width).max(1e-3),
                f64::from(page.height).max(1e-3),
            )
        };
        let sizes: Vec<Size> = pages.iter().map(size).collect();
        let mut before = vec![0.0];
        for size in &sizes {
            before.push(before[before.len() - 1] + size.height);
        }
        View {
            screen: Screen {
                width: 800.0,
                height: 600.0,
                pixels: 1.0,
                per_point: 1.0,
            },
            widest: sizes.iter().fold(0.0, |most, size| most.max(size.width)),
            sizes,
            before,
            zoom: 1.0,
            fit: Some(Fit::Width),
            fitted: PageKey(0),
            scroll: Point::default(),
        }
    }

    // --- What is seen ------------------------------------------------------------------------------

    pub fn screen(&self) -> Screen {
        self.screen
    }

    pub fn page_count(&self) -> usize {
        self.sizes.len()
    }

    /// In points. Nothing for a page that does not exist.
    pub fn page_size(&self, page: PageKey) -> Option<Size> {
        self.sizes.get(page.0 as usize).copied()
    }

    /// 1 for 100%.
    pub fn zoom(&self) -> f64 {
        self.zoom
    }

    pub fn fit(&self) -> Option<Fit> {
        self.fit
    }

    /// The smallest and the largest zoom. A page larger than any window can be made smaller than
    /// 25%, to see it whole.
    pub fn zooms(&self) -> (f64, f64) {
        let whole = self
            .sizes
            .iter()
            .map(|&size| self.zoom_for(size, Fit::Page));
        (whole.fold(MIN_ZOOM, f64::min).max(1e-3), MAX_ZOOM)
    }

    /// Units of the window in a point of the page.
    pub fn scale(&self) -> f64 {
        self.zoom * self.screen.per_point
    }

    /// The size of all the pages together, for the bars that scroll.
    pub fn content(&self) -> Size {
        let count = self.sizes.len() as f64;
        Size::new(
            self.widest * self.scale() + 2.0 * GAP,
            self.before[self.sizes.len()] * self.scale() + (count + 1.0) * GAP,
        )
    }

    pub fn scroll(&self) -> Point {
        self.scroll
    }

    /// Where the whole starts in the window. What is smaller than the window is in the middle.
    fn origin(&self) -> Point {
        let content = self.content();
        let along = |content: f64, screen: f64, scroll: f64| {
            if content <= screen {
                (screen - content) / 2.0
            } else {
                -scroll
            }
        };
        Point::new(
            along(content.width, self.screen.width, self.scroll.x),
            along(content.height, self.screen.height, self.scroll.y),
        )
    }

    /// The size of a page in pixels, as the engine draws it at this scale.
    pub(crate) fn pixels_of(&self, page: PageKey) -> (u32, u32) {
        let size = self.sizes[page.0 as usize];
        let scale = self.scale() * self.screen.pixels;
        let side = |length: f64| (length * scale).round().max(1.0) as u32;
        (side(size.width), side(size.height))
    }

    /// Where a page is in the window, on whole pixels of the screen.
    pub fn place(&self, page: PageKey) -> Rect {
        let index = (page.0 as usize).min(self.sizes.len() - 1);
        let origin = self.origin();
        let (wide, high) = self.pixels_of(PageKey(index as u32));
        let pixel = 1.0 / self.screen.pixels;
        let (width, height) = (f64::from(wide) * pixel, f64::from(high) * pixel);
        let on_pixel = |at: f64| (at / pixel).round() * pixel;
        let left = on_pixel(origin.x + (self.content().width - width) / 2.0);
        let top = origin.y + (index as f64 + 1.0) * GAP + self.before[index] * self.scale();
        let top = on_pixel(top);
        Rect::new(left, top, left + width, top + height)
    }

    /// From points of a page to the window. Exactly as its picture is stretched on whole pixels.
    pub fn to_window(&self, page: PageKey) -> Matrix {
        let place = self.place(page);
        let size = self.page_size(page).unwrap_or(Size::new(1.0, 1.0));
        Matrix {
            a: place.size().width / size.width,
            b: 0.0,
            c: 0.0,
            d: place.size().height / size.height,
            e: place.left,
            f: place.top,
        }
    }

    /// Where a point of the window is on a page, also when it is out of it.
    pub fn to_page(&self, page: PageKey, at: Point) -> Point {
        let to_window = self.to_window(page);
        Point::new(
            (at.x - to_window.e) / to_window.a,
            (at.y - to_window.f) / to_window.d,
        )
    }

    /// The pages in sight, also in part.
    pub fn visible(&self) -> Range<u32> {
        let count = self.sizes.len();
        let first = first_where(count, |page| self.place(page).bottom > 0.0);
        let last = first_where(count, |page| self.place(page).top >= self.screen.height);
        first as u32..last.max(first) as u32
    }

    /// The page under a point of the window, or the nearest one.
    pub fn page_near(&self, at: Point) -> PageKey {
        let below = first_where(self.sizes.len(), |page| self.place(page).bottom >= at.y);
        let below = below.min(self.sizes.len() - 1);
        let page = PageKey(below as u32);
        if below > 0 {
            let above = PageKey(below as u32 - 1);
            let (over, under) = (self.place(above).bottom, self.place(page).top);
            if at.y < under && at.y - over < under - at.y {
                return above;
            }
        }
        page
    }

    /// The one in the middle of the window: its number is the one to show.
    pub fn current_page(&self) -> PageKey {
        self.page_near(Point::new(
            self.screen.width / 2.0,
            self.screen.height / 2.0,
        ))
    }

    // --- Changing it -------------------------------------------------------------------------------

    /// False when nothing is different.
    pub(crate) fn set_screen(&mut self, screen: Screen) -> bool {
        let is_real = [screen.width, screen.height, screen.pixels, screen.per_point]
            .into_iter()
            .all(is_length);
        if !is_real || screen == self.screen {
            return false;
        }
        // What was at the top stays at the top, and who is at one of the two ends stays there.
        let anchor = self.anchor(Point::new(self.screen.width / 2.0, 0.0));
        let most = self.content().height - self.screen.height;
        let is_at_start = self.scroll.y <= 0.0;
        let is_at_end = most > 0.0 && self.scroll.y >= most - 0.01;
        self.screen = screen;
        self.follow_fit();
        self.bring(anchor, Point::new(screen.width / 2.0, 0.0));
        if is_at_start {
            self.scroll.y = 0.0;
        } else if is_at_end {
            self.scroll.y = f64::MAX;
        }
        self.stay_inside();
        true
    }

    /// A page before it is put on whole pixels: rounding at every step would make things drift.
    fn exact_place(&self, page: PageKey) -> Rect {
        let index = page.0 as usize;
        let (origin, scale) = (self.origin(), self.scale());
        let size = self.sizes[index];
        let (width, height) = (size.width * scale, size.height * scale);
        let left = origin.x + (self.content().width - width) / 2.0;
        let top = origin.y + (index as f64 + 1.0) * GAP + self.before[index] * scale;
        Rect::new(left, top, left + width, top + height)
    }

    fn anchor(&self, at: Point) -> Anchor {
        let page = self.page_near(at);
        let place = self.exact_place(page);
        let nearest = Point::new(
            at.x.clamp(place.left, place.right),
            at.y.clamp(place.top, place.bottom),
        );
        Anchor {
            page,
            on_page: (nearest - Point::new(place.left, place.top)) * (1.0 / self.scale()),
            beside: at - nearest,
        }
    }

    fn follow_fit(&mut self) {
        if let Some(fit) = self.fit {
            let size = self.sizes[self.fitted.0 as usize];
            let (least, most) = self.zooms();
            self.zoom = self.zoom_for(size, fit).clamp(least, most);
        }
    }

    fn zoom_for(&self, size: Size, fit: Fit) -> f64 {
        let along =
            |window: f64, page: f64| (window - 2.0 * GAP).max(1.0) / (page * self.screen.per_point);
        let width = along(self.screen.width, size.width);
        match fit {
            Fit::Width => width,
            Fit::Page => width.min(along(self.screen.height, size.height)),
        }
    }

    /// Scrolls until something is at a point of the window, or as near as it can be.
    fn bring(&mut self, anchor: Anchor, at: Point) {
        let place = self.exact_place(anchor.page);
        let corner = Point::new(place.left, place.top);
        let now = corner + anchor.on_page * self.scale() + anchor.beside;
        self.scroll_by(now - at);
    }

    /// Scrolls the pages up and to the left.
    pub(crate) fn scroll_by(&mut self, by: Point) {
        if by.is_finite() {
            self.scroll = self.scroll + by;
        }
        self.stay_inside();
    }

    fn stay_inside(&mut self) {
        let content = self.content();
        let most = |content: f64, screen: f64| (content - screen).max(0.0);
        self.scroll = Point::new(
            self.scroll
                .x
                .clamp(0.0, most(content.width, self.screen.width)),
            self.scroll
                .y
                .clamp(0.0, most(content.height, self.screen.height)),
        );
    }

    /// The point of the page that is there stays where it is.
    pub(crate) fn zoom_at(&mut self, zoom: f64, at: Point) {
        if !zoom.is_finite() || !at.is_finite() {
            return;
        }
        let (least, most) = self.zooms();
        let anchor = self.anchor(at);
        self.zoom = zoom.clamp(least, most);
        self.fit = None;
        self.bring(anchor, at);
    }

    pub(crate) fn set_fit(&mut self, fit: Fit) {
        let page = self.current_page();
        (self.fit, self.fitted) = (Some(fit), page);
        self.follow_fit();
        self.go_to(page);
    }

    /// From any zoom to the width of the page that is there, and from that to twice as much. The point
    /// stays where it is, or as near as it can.
    pub(crate) fn smart_zoom(&mut self, at: Point) {
        if !at.is_finite() {
            return;
        }
        let anchor = self.anchor(at);
        let page = anchor.page;
        let before = self.zoom;
        let (least, most) = self.zooms();
        let fitting = self.zoom_for(self.sizes[page.0 as usize], Fit::Width);
        let fitting = fitting.clamp(least, most);
        if (before / fitting - 1.0).abs() < 0.01 {
            return self.zoom_at(before * 2.0, at);
        }
        (self.fit, self.fitted) = (Some(Fit::Width), page);
        self.follow_fit();
        self.bring(anchor, at);
    }

    /// The top of a page at the top of the window.
    pub(crate) fn go_to(&mut self, page: PageKey) {
        let page = PageKey(page.0.min(self.sizes.len() as u32 - 1));
        let start = Anchor {
            page,
            on_page: Point::default(),
            beside: Point::default(),
        };
        self.bring(start, Point::new(self.exact_place(page).left, GAP));
    }

    /// Scrolls as little as needed to show a rectangle of the window.
    pub(crate) fn reveal(&mut self, place: Rect) {
        let along = |start: f64, end: f64, screen: f64| {
            let margin = 24.0_f64.min(screen / 4.0);
            if end - start > screen - 2.0 * margin || start < margin {
                start - margin
            } else {
                (end - screen + margin).max(0.0)
            }
        };
        self.scroll_by(Point::new(
            along(place.left, place.right, self.screen.width),
            along(place.top, place.bottom, self.screen.height),
        ));
    }
}

/// The first page of which something is so, when it is so of all those after it.
fn first_where(count: usize, is_so: impl Fn(PageKey) -> bool) -> usize {
    let (mut low, mut high) = (0, count);
    while low < high {
        let middle = (low + high) / 2;
        if is_so(PageKey(middle as u32)) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    low
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(pages: &[(f32, f32)]) -> View {
        let sizes: Vec<PageSize> = pages
            .iter()
            .map(|&(width, height)| PageSize { width, height })
            .collect();
        let mut view = View::new(&sizes);
        view.set_screen(Screen {
            width: 1000.0,
            height: 700.0,
            pixels: 2.0,
            per_point: 1.0,
        });
        view
    }

    fn near(one: Point, other: Point) -> bool {
        (one - other).length() < 0.51
    }

    #[test]
    fn a_point_of_the_window_comes_back_from_the_page() {
        let mut view = view(&[
            (595.0, 842.0),
            (842.0, 595.0),
            (3.0, 9.0),
            (14_400.0, 200.0),
        ]);
        for zoom in [0.25, 0.77, 1.0, 3.3, 8.0] {
            view.zoom_at(zoom, Point::new(400.0, 300.0));
            for scroll in [0.0, 333.3, 1e9] {
                view.scroll_by(Point::new(scroll, scroll));
                for page in 0..4 {
                    let at = Point::new(123.4, 567.8);
                    let on_page = view.to_page(PageKey(page), at);
                    let back = view.to_window(PageKey(page)).apply(on_page);
                    assert!((back - at).length() < 1e-6, "{page} {zoom}");
                }
                view.scroll_by(Point::new(-1e9, -1e9));
            }
        }
    }

    #[test]
    fn pages_are_one_below_the_other_on_whole_pixels() {
        let mut view = view(&[(595.0, 842.0), (300.0, 100.0), (595.0, 842.0)]);
        view.zoom_at(1.37, Point::new(0.0, 0.0));
        let places: Vec<Rect> = (0..3).map(|page| view.place(PageKey(page))).collect();
        for pair in places.windows(2) {
            assert!((pair[1].top - pair[0].bottom - GAP).abs() <= 0.51);
        }
        for place in &places {
            for side in [place.left, place.top, place.right, place.bottom] {
                assert_eq!((side * 2.0).fract(), 0.0);
            }
        }
        // All in the middle of the widest.
        assert!((places[1].center().x - places[0].center().x).abs() < 0.51);
    }

    #[test]
    fn zooming_keeps_what_is_under_the_pointer() {
        let mut view = view(&[(595.0, 842.0); 20]);
        view.zoom_at(1.0, Point::new(0.0, 0.0));
        view.scroll_by(Point::new(0.0, 5000.0));
        let at = Point::new(480.0, 333.0);
        let page = view.page_near(at);
        for zoom in [1.1, 2.0, 5.0, 8.0, 3.0] {
            let before = view.to_page(page, at);
            view.zoom_at(zoom, at);
            let after = view.to_window(page).apply(before);
            // Pages narrower than the window stay in the middle of it.
            let is_wide = view.content().width > 1000.0;
            let sideways = if is_wide { after.x } else { at.x };
            assert!(near(Point::new(sideways, after.y), at), "{zoom}: {after:?}");
        }
        view.zoom_at(100.0, at);
        assert_eq!(view.zoom(), 8.0);
        view.zoom_at(0.0, at);
        assert_eq!(view.zoom(), 0.25);
        view.zoom_at(f64::NAN, at);
        assert_eq!(view.zoom(), 0.25);
    }

    #[test]
    fn fitting_follows_the_window_until_the_zoom_is_changed() {
        let mut view = view(&[(500.0, 1000.0), (500.0, 1000.0)]);
        view.set_fit(Fit::Width);
        assert!((view.place(PageKey(0)).size().width - 968.0).abs() <= 1.0);
        view.set_fit(Fit::Page);
        let place = view.place(PageKey(0));
        assert!((place.size().height - 668.0).abs() <= 1.0 && place.top >= GAP - 0.51);
        let mut screen = view.screen();
        screen.height = 1032.0;
        view.set_screen(screen);
        assert!((view.zoom() - 1.0).abs() < 1e-9);
        view.zoom_at(2.0, Point::new(0.0, 0.0));
        screen.height = 500.0;
        view.set_screen(screen);
        assert_eq!((view.zoom(), view.fit()), (2.0, None));
        assert!(!view.set_screen(Screen {
            width: f64::NAN,
            ..screen
        }));
    }

    #[test]
    fn an_enormous_page_can_be_seen_whole_and_a_tiny_one_is_not_blown_up() {
        let mut large = view(&[(14_400.0, 14_400.0)]);
        large.set_fit(Fit::Page);
        assert!(large.zoom() < MIN_ZOOM);
        let place = large.place(PageKey(0));
        assert!(place.top >= 0.0 && place.bottom <= 700.0);
        let mut tiny = view(&[(8.0, 8.0)]);
        tiny.set_fit(Fit::Page);
        assert_eq!(tiny.zoom(), MAX_ZOOM);
        let center = tiny.place(PageKey(0)).center();
        assert!(near(center, Point::new(500.0, 350.0)));
    }

    #[test]
    fn the_pages_in_sight_among_thousands() {
        let mut view = view(&[(595.0, 842.0); 5000]);
        view.zoom_at(1.0, Point::new(0.0, 0.0));
        assert_eq!(view.visible(), 0..1);
        view.go_to(PageKey(3000));
        assert_eq!(view.visible(), 3000..3001);
        assert_eq!(view.current_page(), PageKey(3000));
        view.scroll_by(Point::new(0.0, 400.0));
        assert_eq!(view.visible(), 3000..3002);
        view.go_to(PageKey(9999));
        assert_eq!(view.visible().end, 5000);
        assert_eq!(view.page_near(Point::new(0.0, 1e9)), PageKey(4999));
        assert_eq!(view.page_near(Point::new(0.0, -1e9)), PageKey(0));
    }

    #[test]
    fn what_is_out_of_sight_is_brought_into_it() {
        let mut view = view(&[(595.0, 842.0); 3]);
        view.zoom_at(4.0, Point::new(0.0, 0.0));
        let part = |view: &View| {
            let to_window = view.to_window(PageKey(1));
            let corner = to_window.apply(Point::new(500.0, 700.0));
            Rect::new(corner.x, corner.y, corner.x + 40.0, corner.y + 40.0)
        };
        let before = part(&view);
        view.reveal(before);
        let after = part(&view);
        assert!(after.left >= 0.0 && after.right <= 1000.0);
        assert!(after.top >= 0.0 && after.bottom <= 700.0);
        let scroll = view.scroll();
        view.reveal(after);
        assert!(near(view.scroll(), scroll), "already in sight");
    }

    #[test]
    fn a_double_tap_goes_to_the_width_and_then_twice_as_much() {
        let mut view = view(&[(595.0, 842.0), (1190.0, 842.0)]);
        view.zoom_at(0.5, Point::new(0.0, 0.0));
        let at = Point::new(480.0, 300.0);
        let page = view.page_near(at);
        let under = view.to_page(page, at);
        view.smart_zoom(at);
        assert_eq!(view.fit(), Some(Fit::Width));
        assert!((view.place(page).size().width - 968.0).abs() <= 1.0);
        let there = view.to_window(page).apply(under);
        assert!((0.0..=700.0).contains(&there.y) && (0.0..=1000.0).contains(&there.x));
        let (width, under) = (view.zoom(), view.to_page(page, at));
        view.smart_zoom(at);
        assert!((view.zoom() - 2.0 * width).abs() < 1e-9);
        assert!(near(view.to_window(page).apply(under), at));
        view.smart_zoom(at);
        assert!((view.zoom() - width).abs() < 1e-9, "and back");
    }

    /// The page at the top can be of another size than the one that was fitted.
    #[test]
    fn a_window_a_little_wider_changes_the_zoom_a_little() {
        let mut view = view(&[(595.0, 842.0), (2400.0, 1700.0), (595.0, 842.0)]);
        view.go_to(PageKey(1));
        view.set_fit(Fit::Width);
        let before = view.zoom();
        for step in 1..5 {
            let mut screen = view.screen();
            screen.width += 1.0;
            view.set_screen(screen);
            let expected = before * (968.0 + f64::from(step)) / 968.0;
            assert!((view.zoom() - expected).abs() < 1e-6, "{}", view.zoom());
        }
    }

    /// What is at the top stays there when the window is made narrower or lower.
    #[test]
    fn resizing_the_window_keeps_what_is_at_the_top() {
        let mut view = view(&[(595.0, 842.0); 9]);
        // The zoom follows the window, so everything moves.
        view.set_fit(Fit::Width);
        view.scroll_by(Point::new(0.0, 5432.0));
        let top = |view: &View| {
            let at = Point::new(view.screen().width / 2.0, 0.0);
            let page = view.page_near(at);
            (page, view.to_page(page, at).y)
        };
        let before = top(&view);
        for (width, height) in [(700.0, 700.0), (1500.0, 300.0), (400.0, 1200.0)] {
            let screen = Screen {
                width,
                height,
                ..view.screen()
            };
            view.set_screen(screen);
            let after = top(&view);
            assert_eq!(after.0, before.0);
            assert!((after.1 - before.1).abs() < 1.0, "{after:?} {before:?}");
        }
    }

    fn resized(view: &mut View, width: f64, height: f64) {
        let screen = Screen {
            width,
            height,
            ..view.screen()
        };
        view.set_screen(screen);
    }

    #[test]
    fn a_document_opens_at_its_top_and_stays_there() {
        for page in [(595.0, 842.0), (300.0, 100.0), (2000.0, 1000.0)] {
            for fit in [Some(Fit::Width), Some(Fit::Page), None] {
                let mut view = view(&[page; 5]);
                assert_eq!(view.scroll().y, 0.0, "opening");
                match fit {
                    Some(fit) => view.set_fit(fit),
                    None => view.zoom_at(1.7, Point::new(0.0, 0.0)),
                }
                view.scroll_by(Point::new(0.0, -1e9));
                for (width, height) in [(1300.0, 900.0), (700.0, 500.0), (1301.0, 1200.0)] {
                    resized(&mut view, width, height);
                    assert_eq!(view.scroll().y, 0.0, "{page:?} {fit:?} {width}");
                }
            }
        }
    }

    #[test]
    fn who_is_at_the_end_stays_at_the_end() {
        for fit in [Some(Fit::Width), None] {
            let mut view = view(&[(595.0, 842.0); 5]);
            match fit {
                Some(fit) => view.set_fit(fit),
                None => view.zoom_at(1.7, Point::new(0.0, 0.0)),
            }
            view.scroll_by(Point::new(0.0, 1e9));
            for (width, height) in [(1300.0, 900.0), (700.0, 500.0), (1301.0, 1200.0)] {
                resized(&mut view, width, height);
                let end = view.content().height - height;
                assert!((view.scroll().y - end).abs() < 1e-6, "{fit:?} {width}");
            }
        }
    }

    /// Between two pages and beside them nothing grows with the zoom.
    #[test]
    fn zooming_about_a_point_in_a_gap_comes_back() {
        let mut view = view(&[(1595.0, 842.0); 6]);
        view.zoom_at(1.0, Point::new(0.0, 0.0));
        view.scroll_by(Point::new(300.0, 2.0 * 842.0));
        // The middle of the space between two pages.
        let gap = view.place(PageKey(2)).top - GAP / 2.0;
        let gap = Point::new(400.0, gap);
        assert!((0.0..700.0).contains(&gap.y));
        let before = view.scroll();
        for zoom in [1.3, 2.9, 7.7, 0.9, 1.0] {
            view.zoom_at(zoom, gap);
            let middle = view.place(PageKey(2)).top - GAP / 2.0;
            assert!((middle - gap.y).abs() <= 0.51, "{zoom}: {middle}");
        }
        assert!(
            (view.scroll() - before).length() < 1e-6,
            "{:?}",
            view.scroll()
        );
        // Many small steps, as with two fingers, do not drift.
        for _ in 0..500 {
            view.zoom_at(view.zoom() * 1.003, gap);
        }
        for _ in 0..500 {
            view.zoom_at(view.zoom() / 1.003, gap);
        }
        assert!(
            (view.scroll() - before).length() < 1e-3,
            "{:?}",
            view.scroll()
        );
    }
}
