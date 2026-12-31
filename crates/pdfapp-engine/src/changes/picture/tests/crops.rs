use super::*;

#[test]
fn its_own_crop_goes_with_a_picture() {
    let rest = "1 0 0 rg 0 0 5 5 re f";
    let page = |by: &str| {
        format!("q 1 0 0 1 {by} cm q 30 30 20 20 re W n 60 0 0 60 20 20 cm /I Do Q Q {rest}")
    };
    check(page("0 0"), &[(0, Do::Move(70.0, -80.0))], page("70 80"));
    // Around the middle of what is seen of it.
    let twice = format!("q 20 20 40 40 re W n 120 0 0 120 0 0 cm /I Do Q {rest}");
    check(page("0 0"), &[(0, Do::Scale(2.0))], twice);
    // The new one goes where the old one was seen.
    let new = format!("q 20 0 0 10 30 35 cm /New Do Q {rest}");
    check(page("0 0"), &[(0, Do::Replace)], new);
}

#[test]
fn a_new_picture_fills_a_shape() {
    let shape = "60 90 m 90 60 l 60 30 l 30 60 l 45 75 l h W n";
    let page =
        |by: &str| format!("q 1 0 0 1 {by} cm {shape} q 60 0 0 60 30 30 cm /I Do Q Q 0 0 5 5 re f");
    // As high as the shape, and twice as wide.
    let new = format!("q {shape} 120 0 0 60 0 30 cm /New Do Q 0 0 5 5 re f");
    check(page("0 0"), &[(0, Do::Replace)], &new);
    check(page("0 0"), &[(0, Do::ReplaceTurned)], &new);
    check(page("0 0"), &[(0, Do::Move(80.0, -70.0))], page("80 70"));
    // Shared with something else.
    let line = "0 0 1 rg 0 55 99 5 re f";
    let page = |picture: &str| format!("q {shape} 1 1 0 rg 0 0 99 99 re f {picture} {line} Q");
    let before = page("q 60 0 0 60 30 30 cm /I Do Q");
    let moved = format!(
        "q {shape} 1 1 0 rg 0 0 99 99 re f Q \
         q 1 0 0 1 80 70 cm {shape} 60 0 0 60 30 30 cm /I Do Q q {shape} {line} Q"
    );
    check(&before, &[(0, Do::Move(80.0, -70.0))], moved);
    let new = page("q 120 0 0 60 0 30 cm /New Do Q");
    check(&before, &[(0, Do::Replace)], new);
}

/// A crop with something else in it, as the cell of a table.
const CELL: &str = "20 20 60 60 re W n 1 1 0 rg 0 0 200 200 re f";

#[test]
fn a_picture_comes_out_of_a_crop_in_its_layer() {
    let after = format!(
        "q {CELL} Q q 40 0 0 40 60 65 cm /I Do Q \
         q 20 20 60 60 re W n 1 1 0 rg 40 60 60 9 re f Q 90 90 60 9 re f"
    );
    let changes = [(0, Do::Move(30.0, -35.0))];
    let before =
        format!("q {CELL} 5 w q 40 0 0 40 30 30 cm /I Do Q 40 60 60 9 re f Q 90 90 60 9 re f");
    check(before, &changes, &after);
    // With two crops, and without a state of its own.
    let before = format!(
        "q 10 10 150 150 re W n {CELL} 1 0 0 1 0 0 cm 40 0 0 40 30 30 cm /I Do \
         .25 .75 1.5 .225 re f Q 90 90 60 9 re f"
    );
    check(before, &changes, &after);
    // What the crop hid of it stays hidden.
    let before = format!("q {CELL} q 80 0 0 80 0 0 cm /I Do Q Q");
    let after = format!("q {CELL} Q q 100 90 60 60 re W n 80 0 0 80 80 70 cm /I Do Q");
    check(before, &[(0, Do::Move(80.0, -70.0))], after);
}

#[test]
fn a_picture_that_stays_in_its_crop_is_written_where_it_was() {
    let before = format!("q {CELL} q 20 0 0 20 30 30 cm /I Do Q 40 40 60 5 re f Q");
    let pdf = document(&[before.as_bytes()], "");
    let words = content(&changed(&pdf, &[(0, 0, Do::Move(10.0, -10.0))]), 0);
    assert_eq!(words.matches("re W n").count(), 1, "{words}");
}

/// What `/F` looks like, with something else in the place of its image.
fn form(at: &str, image: &str) -> String {
    format!(
        "q 1 0 0 1 {at} cm q 0 0 60 60 re W n 0 0 1 RG 5 5 50 50 re S Q {image} \
         1 0 0 rg 15 15 6 6 re f Q "
    )
}

#[test]
fn a_picture_in_a_form_changes_only_where_it_is_asked() {
    let before = "q 1 0 0 1 10 10 cm /F Do Q q 1 0 0 1 110 110 cm /F Do Q";
    let image = |at: &str| format!("q 30 0 0 30 {at} cm /I Do Q");
    let same = form("110 110", &image("15 15"));
    for (what, picture) in [
        (Do::Move(5.0, -5.0), image("20 20")),
        (Do::Move(40.0, -30.0), image("55 45")),
        (Do::Delete, String::new()),
    ] {
        check(before, &[(0, what)], form("10 10", &picture) + &same);
    }
    let both = [(0, Do::Move(40.0, -30.0)), (1, Do::Move(-40.0, 30.0))];
    let after = form("10 10", &image("55 45")) + &form("110 110", &image("-25 -15"));
    check(before, &both, after);
}

/// The box of the form becomes larger for the picture, and goes on cutting the rest.
#[test]
fn what_a_form_does_not_show_stays_hidden() {
    let rest = |picture: &str| {
        format!(
            "q 1 0 0 1 60 60 cm q 0 0 60 60 re W n 0 0 1 rg -20 45 100 9 re f Q {picture} \
             0 0 60 60 re W n 1 0 0 rg 20 -20 9 100 re f Q"
        )
    };
    let after = rest("q 30 0 0 30 55 45 cm /I Do Q");
    check(
        "q 1 0 0 1 60 60 cm /C Do Q",
        &[(0, Do::Move(40.0, -30.0))],
        after,
    );
}

/// What follows is written with the spaces and the width that were set before the picture.
#[test]
fn the_state_of_the_text_is_put_back() {
    let start = "q 20 20 60 60 re W n 1 1 0 rg 0 0 200 200 re f 0 g \
                 BT /T 9 Tf 60 Tz 1 0 0 1 22 82 Tm 0 -14 TD 9 3 (a b) \" ET";
    let end = "BT 1 0 0 1 22 40 Tm (c d) Tj T* (g h) Tj ET Q";
    let before = format!("{start} q 40 0 0 40 30 30 cm /I Do Q {end}");
    let after = format!(
        "{start} Q q 40 0 0 40 90 90 cm /I Do Q \
         q 20 20 60 60 re W n BT /T 9 Tf 60 Tz 9 Tw 3 Tc 14 TL ET {end}"
    );
    check(before, &[(0, Do::Move(60.0, -60.0))], after);
}

#[test]
fn a_form_with_only_a_picture_moves_whole() {
    let page = |at: &str| format!("0 1 1 rg 0 0 200 90 re f q /Half gs 1 0 0 1 {at} cm /A Do Q");
    let by = Do::Move(100.0, -45.0);
    check(page("20 20"), &[(0, by)], page("120 65"));
    let pdf = document(&[page("20 20").as_bytes()], "");
    let words = content(&changed(&pdf, &[(0, 0, by)]), 0);
    assert!(words.contains("/A Do"), "it is copied: {words}");
}

/// The outer form is turned, with its box: the picture comes out of both, and of a crop of the page.
#[test]
fn a_picture_in_a_form_in_a_form() {
    let before = "q 0 0 120 200 re W n /N Do 0 0 1 rg 100 0 200 5 re f Q";
    let outer = "q 0 0 120 200 re W n .8 .6 -.6 .8 60 0 cm 0 0 90 90 re W n";
    let inner = "q 1 0 0 1 10 10 cm 0 0 60 60 re W n";
    let after = format!(
        "{outer} 0 1 0 rg 0 0 9 9 re f {inner} 0 0 1 RG 5 5 50 50 re S Q Q \
         q 24 18 -18 24 125 95 cm /I Do Q \
         {outer} {inner} 1 0 0 rg 15 15 6 6 re f Q 2 2 86 86 re S Q \
         q 0 0 120 200 re W n 0 0 1 rg 100 0 200 5 re f Q"
    );
    check_on("", before, &[(0, Do::Move(60.0, -60.0))], after, 120);
    // One that has no list of its own.
    let after = "0 1 0 rg 0 0 9 9 re f q 30 0 0 30 85 65 cm /I Do Q";
    check("/B Do", &[(0, Do::Move(70.0, -50.0))], after);
}

/// As a browser writes it: the crop of the page is around something that is half transparent.
#[test]
fn a_picture_comes_out_with_its_opacity() {
    let below = "0 1 1 rg 0 0 200 200 re f";
    let before = format!("{below} q 10 10 90 90 re W n q /Half gs 1 0 0 1 15 15 cm /F Do Q Q");
    let moved = form("15 15", "q 30 0 0 30 105 105 cm /I Do Q");
    let after = format!("{below} /Half gs {moved}");
    check(before, &[(0, Do::Move(90.0, -90.0))], after);
}

#[test]
fn states_that_are_not_closed_or_not_open() {
    let page =
        |at: &str| format!("Q Q q 5 w q 40 0 0 20 {at} cm /I Do Q Q Q 0 0 9 9 re S q 0 0 1 rg");
    check(page("30 30"), &[(0, Do::Move(50.0, -50.0))], page("80 80"));
    let crop = "0 0 100 100 re W n";
    let before = format!("Q {crop} 2 0 0 2 0 0 cm Q 20 0 0 10 10 10 cm /I Do 0 0 1 .1 re f");
    let after = format!("q 40 0 0 20 90 90 cm /I Do Q {crop} 20 20 40 2 re f");
    check(before, &[(0, Do::Move(70.0, -70.0))], after);
}

#[test]
fn what_something_else_hides_of_a_picture_stays_where_it_is() {
    let refused = |content: &str| {
        let pieces = pictures(&open(&document(&[content.as_bytes()], "")), 0);
        assert_eq!(pieces.len(), 1);
        pieces[0].refused.len()
    };
    let picture = "160 0 0 120 10 10 cm /I Do";
    let letters = "BT 7 Tr /T 90 Tf 20 40 Td (OO) Tj ET";
    // Only for it when nothing else is in the same state.
    assert_eq!(refused(&format!("q /Light gs {picture} Q 0 0 9 9 re f")), 0);
    for hidden_by in ["/Light gs", letters] {
        let page = |picture: &str| format!("q {hidden_by} {picture} 0 0 9 9 re f Q");
        let before = page(&format!("q {picture} Q"));
        assert_eq!(refused(&before), 3, "{hidden_by}");
        check(before, &[(0, Do::Delete)], page(""));
    }
}

#[test]
fn many_changes_on_one_page() {
    let before = format!(
        "q {CELL} q 20 0 0 20 25 25 cm /I Do Q q 20 0 0 20 50 25 cm /M Do Q \
         q 20 0 0 20 25 50 cm /I Do Q 40 70 60 5 re f Q \
         q 1 0 0 1 120 10 cm /F Do Q q 20 0 0 20 5 170 cm /I Do Q"
    );
    let after = format!(
        "q {CELL} Q q 20 0 0 20 95 95 cm /I Do Q q 20 0 0 20 30 90 cm /M Do Q \
         q 20 20 60 60 re W n q 20 0 0 10 25 55 cm /New Do Q 1 1 0 rg 40 70 60 5 re f Q {}",
        form("120 10", "q 30 0 0 30 0 80 cm /I Do Q")
    );
    let changes = [
        (0, Do::Move(70.0, -70.0)),
        (1, Do::Move(-20.0, -65.0)),
        (2, Do::Replace),
        (3, Do::Move(-15.0, -65.0)),
        (4, Do::Delete),
    ];
    check(before, &changes, after);
}
