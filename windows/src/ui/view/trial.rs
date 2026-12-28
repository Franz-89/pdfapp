use super::super::element::{ButtonKind, Length, Node, TextStyle};
use super::super::geometry::{point, size};
use super::super::layout::tests::Typewriter;
use super::*;
use std::time::Instant;

struct Many {
    names: Vec<usize>,
    selected: Option<usize>,
    enabled: bool,
}
impl App for Many {
    fn title(&self) -> String {
        "Many".into()
    }
    fn view(&self) -> Node {
        let rows = self
            .names
            .iter()
            .map(|n| {
                let row = Node::row(format!("row{n}"), format!("Document number {n}.pdf"))
                    .detail("12 pages");
                match self.selected {
                    Some(s) => row.selected(s == *n),
                    None => row,
                }
            })
            .collect();
        Node::column(vec![
            Node::button("before", "Before", ButtonKind::Primary),
            Node::scroll("area", "Rows", Node::list("rows", "Rows", rows)).enabled(self.enabled),
            Node::text("t", "x", TextStyle::Body),
        ])
        .width(Length::Fill)
        .height(Length::Fill)
    }
    fn handle(&mut self, _: Event) {}
}

#[test]
fn trial_speed() {
    for n in [300, 1000, 5000, 10000] {
        for selected in [None, Some(3)] {
            let app = Many {
                names: (0..n).collect(),
                selected,
                enabled: true,
            };
            let mut view = View::new();
            view.show(&app, size(900.0, 700.0), &mut Typewriter);
            view.set_focus(&"row3".into());
            let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
            let t = Instant::now();
            for _ in 0..5 {
                view.show(&app, size(900.0, 700.0), &mut Typewriter);
            }
            let show = ms(t) / 5.0;
            let t = Instant::now();
            let _ = app.view();
            let build = ms(t);
            let t = Instant::now();
            view.stops();
            let stops = ms(t);
            let t = Instant::now();
            view.pointer_moved(point(100.0, 300.0));
            let moved = ms(t);
            let t = Instant::now();
            view.key_down(Key::Down);
            let down = ms(t);
            let t = Instant::now();
            view.wheel(point(100.0, 300.0), 100.0);
            let wheel = ms(t);
            println!(
                "{n} selected {selected:?}: show {show:.2} ms (tree {build:.2}, stops {stops:.2}); pointer {moved:.3}; arrow {down:.2}; wheel {wheel:.3}"
            );
        }
    }
}

#[test]
fn trial_removed_row() {
    let mut app = Many {
        names: (0..300).collect(),
        selected: None,
        enabled: true,
    };
    let mut view = View::new();
    view.show(&app, size(900.0, 700.0), &mut Typewriter);
    view.set_focus(&"row150".into());
    println!("scrolled {}", view.scrolled(&"area".into()));
    app.names.retain(|n| *n != 150);
    view.show(&app, size(900.0, 700.0), &mut Typewriter);
    println!(
        "after removing row150: focus {:?} scrolled {}",
        view.focus(),
        view.scrolled(&"area".into())
    );
}

#[test]
fn trial_disabled_scroll() {
    let app = Many {
        names: (0..3).collect(),
        selected: None,
        enabled: false,
    };
    let mut view = View::new();
    view.show(&app, size(900.0, 700.0), &mut Typewriter);
    let at = view.item(&"row1".into()).unwrap().rect.center();
    view.pointer_down(at);
    view.pointer_up(at);
    println!(
        "area enabled {} row enabled {} events {:?}",
        view.element(&"area".into()).unwrap().is_enabled(),
        view.element(&"row1".into()).unwrap().is_enabled(),
        view.take_events()
    );
}

struct Nested(usize);
impl App for Nested {
    fn title(&self) -> String {
        "n".into()
    }
    fn view(&self) -> Node {
        let mut node = Node::button("b", "B", ButtonKind::Primary);
        for i in 0..self.0 {
            node = if i % 2 == 0 {
                Node::column(vec![node]).padding([1.0; 4])
            } else {
                Node::line(vec![node]).padding([1.0; 4])
            };
        }
        node
    }
    fn handle(&mut self, _: Event) {}
}
struct Counting(usize);
impl Measure for Counting {
    fn text(&mut self, t: &str, s: TextStyle, r: f32) -> Size {
        self.0 += 1;
        Typewriter.text(t, s, r)
    }
}
#[test]
fn trial_depth() {
    for d in [1, 4, 8, 16] {
        let mut c = Counting(0);
        View::new().show(&Nested(d), size(900.0, 700.0), &mut c);
        println!("depth {d}: one text measured {} times", c.0);
    }
    let app = Many {
        names: (0..5000).collect(),
        selected: None,
        enabled: true,
    };
    let mut c = Counting(0);
    View::new().show(&app, size(900.0, 700.0), &mut c);
    println!("5000 rows with detail: {} measures", c.0);
}
