//! How long the work done at every frame takes: `cargo run --release -p pdfapp-page --example speed`.
//! See docs/bench.md.

use std::hint::black_box;
use std::time::{Duration, Instant};

use pdfapp_page::*;

const RUNS: usize = 200;

/// Says the median and the longest of many times, in milliseconds.
fn measure(name: &str, mut work: impl FnMut()) {
    let mut times: Vec<Duration> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            work();
            start.elapsed()
        })
        .collect();
    times.sort();
    let ms = |time: Duration| time.as_secs_f64() * 1000.0;
    println!(
        "{name:<58} {:>8.3} ms {:>8.3} ms",
        ms(times[RUNS / 2]),
        ms(times[RUNS - 1])
    );
}

fn object(id: u64, place: Rect, content: Content) -> Object {
    Object {
        id: ObjectId(id),
        page: PageKey(0),
        placement: Placement::new(place),
        opacity: 1.0,
        content,
    }
}

/// A page with as many objects of every kind.
fn page_of(count: u64) -> Vec<Object> {
    let stroke = Stroke {
        color: Color::BLACK,
        width: 2.0,
    };
    (0..count)
        .map(|i| {
            let (x, y) = ((i % 20) as f64 * 28.0, (i / 20) as f64 * 32.0);
            let place = Rect::new(x, y, x + 120.0, y + 40.0);
            let id = ObjectId(i + 1);
            let wave: Vec<Point> = (0..200)
                .map(|t| Point::new(x + f64::from(t), y + 20.0 * (f64::from(t) / 9.0).sin()))
                .collect();
            let mut object = match i % 5 {
                0 => object(
                    id.0,
                    place,
                    Content::Text(TextBox::new("Approved by Mario Rossi, 12 May")),
                ),
                1 => object(
                    id.0,
                    place,
                    Content::Shape(Shape {
                        kind: ShapeKind::Ellipse,
                        stroke: Some(stroke),
                        fill: Some(Color::HIGHLIGHT),
                    }),
                ),
                2 => Object::highlight(id, PageKey(0), &[place.into()], Color::HIGHLIGHT)
                    .expect("a real place"),
                3 => Object::ink(id, PageKey(0), &[wave], stroke, 0.75).expect("real points"),
                _ => object(id.0, place, Content::Image(ImageRef(0))),
            };
            object.placement.angle = (i % 7) as f64 * 10.0;
            object
        })
        .collect()
}

fn main() {
    println!("{:<58} {:>11} {:>11}", "", "median", "longest");
    let words = "The quick brown fox jumps over the lazy dog, è già ora. ";
    let long: String = words.chars().cycle().take(2000).collect();
    let text = TextBox::new(long);

    measure("fonts made, none used", || {
        black_box(Fonts::new());
    });
    measure("first text with new fonts", || {
        black_box(Fonts::new().layout(&TextBox::new("Approved"), 300.0));
    });
    let fonts = Fonts::new();
    measure("2,000 characters laid out in a box", || {
        black_box(fonts.layout(&text, 300.0));
    });
    let mut accents = text.clone();
    accents.text = "e\u{301}Ж ω日".chars().cycle().take(2000).collect();
    measure(
        "2,000 characters: accents, mixed scripts, missing ones",
        || {
            black_box(fonts.layout(&accents, 300.0));
        },
    );
    for (name, end) in [
        ("a key in a text of 100,000 bytes, in one paragraph", " "),
        ("a key in a text of 100,000 bytes, in many paragraphs", "\n"),
    ] {
        let paragraph = words.repeat(8) + end;
        let mut longest = TextBox::new(paragraph.repeat(MAX_TEXT / paragraph.len()));
        longest
            .text
            .truncate(longest.text.floor_char_boundary(99_000));
        let place = Rect::new(50.0, 50.0, 350.0, 100.0);
        let mut object = object(1, place, Content::Text(TextBox::new("")));
        let mut typing = Typing::new(longest, place.size().width, WordStop::End);
        typing.select(50_000, 50_000);
        // All that an app asks after a key: the box, the letters, the caret, and where they are.
        measure(name, || {
            assert_eq!(typing.insert("x", None), 0);
            object.fit_height(typing.layout(&fonts).height);
            black_box(typing.draw(&object.placement, 1.0, &fonts));
            let caret = typing.selection();
            black_box(typing.rects(caret.clone(), &fonts));
            black_box(typing.to_utf16(caret));
        });
    }
    let objects = page_of(500);
    measure("500 objects of every kind drawn", || {
        for object in &objects {
            black_box(draw(object, &fonts));
        }
    });
    measure("what is under the pointer, 500 objects", || {
        black_box(hit(
            &objects,
            PageKey(0),
            &[ObjectId(1)],
            Point::new(560.0, 800.0),
            5.0,
            &fonts,
        ));
    });
    let bounds: Vec<Rect> = objects.iter().map(|o| o.placement.bounds()).collect();
    let page = Size::new(595.0, 842.0);
    measure("guides against 500 objects", || {
        black_box(align(bounds[7], page, &bounds, 4.0));
    });
    let list = EditList::new(objects);
    let json = serde_json::to_string(&list).expect("it has a JSON form");
    measure("list of 500 objects read from JSON", || {
        black_box(serde_json::from_str::<EditList>(&json).expect("it was just written"));
    });
}
