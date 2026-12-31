use std::fmt::Write;
use std::time::Instant;

use super::*;

/// From the top, each 60 by 20.
fn strips(x: i32, y: i32, count: i32) -> String {
    let one = |index: i32| format!("q 60 0 0 20 {x} {} cm /R Do Q ", y - index * 20);
    (0..count).map(one).collect()
}

#[test]
fn strips_change_as_one_picture() {
    let other = "q 60 0 0 20 20 150 cm /I Do Q";
    let before = strips(20, 90, 4) + other;
    let pieces = pictures(&open(&document(&[before.as_bytes()], "")), 0);
    let pixels = pieces.iter().map(|one| one.picture().unwrap().pixels);
    assert_eq!(pixels.collect::<Vec<_>>(), [(9, 12), (3, 3)]);
    let moved = strips(100, 100, 4) + other;
    check(&before, &[(0, Do::Move(80.0, -10.0))], moved);
    let new = format!("q 60 0 0 30 20 55 cm /New Do Q {other}");
    check(&before, &[(0, Do::Replace)], new);
    check(&before, &[(0, Do::Delete)], other);
}

#[test]
fn strips_come_out_of_a_crop_together() {
    const CROP: &str = "10 10 80 100 re W n 1 1 0 rg 0 0 200 200 re f";
    let line = "0 0 1 rg 0 50 200 5 re f";
    let before = format!("q {CROP} {} {line} Q", strips(20, 70, 4));
    let after = format!(
        "q {CROP} Q {} q 10 10 80 100 re W n {line} Q",
        strips(110, 100, 4)
    );
    let changes = [(0, Do::Move(90.0, -30.0))];
    check(&before, &changes, &after);
    let pdf = document(&[before.as_bytes()], "");
    let words = content(&changed(&pdf, &[(0, 0, changes[0].1)]), 0);
    assert_eq!(words.matches("re W n").count(), 2, "one way out: {words}");
    // Each one after the matrix of the one before, which what follows needs too.
    let before = format!(
        "q {CROP} 60 0 0 20 20 70 cm /R Do 1 0 0 1 0 -1 cm /R Do 1 0 0 1 0 -1 cm /R Do \
         0 0 1 rg 0 0 .1 .25 re f Q"
    );
    let after = format!("q {CROP} 0 0 1 rg 20 30 6 5 re f Q {}", strips(110, 100, 3));
    check(&before, &[(0, Do::Move(90.0, -30.0))], after);
}

/// A scan can be cut in lines of a pixel: the content is read once, not once for each.
#[test]
fn a_picture_in_thousands_of_strips_takes_a_moment() {
    let mut content = String::from("q 10 10 100 180 re W n 0 0 9 9 re f ");
    for index in 0..10_000 {
        let y = 180.0 - f64::from(index) * 0.01;
        let _ = write!(content, "q 60 0 0 .01 20 {y} cm /R Do Q ");
    }
    content.push('Q');
    let pdf = document(&[content.as_bytes()], "");
    assert_eq!(pictures(&open(&pdf), 0).len(), 1);
    for what in [Do::Move(90.0, 0.0), Do::Replace, Do::Delete] {
        let start = Instant::now();
        foreseen(&pdf, 0, 0, what);
        changed(&pdf, &[(0, 0, what)]);
        let time = start.elapsed();
        assert!(time.as_secs() < 10, "{what:?} {time:?}");
    }
}
