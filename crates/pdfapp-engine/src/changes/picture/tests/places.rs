use super::*;

#[test]
fn a_picture_moves_grows_and_turns_around_its_middle() {
    let page = |picture: &str| format!("0 1 0 rg 0 0 50 50 re f {picture} 1 0 0 rg 0 0 9 9 re f");
    let at = |place: &str| page(&format!("q {place} cm /I Do Q"));
    let before = at("40 0 0 20 30 30");
    for (what, place) in [
        (Do::Move(60.0, -80.5), "40 0 0 20 90 110.5"),
        (Do::Scale(0.5), "20 0 0 10 40 35"),
        (Do::Scale(2.0), "80 0 0 40 10 20"),
        (Do::Turn(90.0), "0 -40 20 0 40 60"),
        (Do::Turn(180.0), "-40 0 0 -20 70 50"),
        // Three to the right for each four down.
        (Do::Turn(4f64.atan2(3.0).to_degrees()), "24 -32 16 12 30 50"),
    ] {
        check(&before, &[(0, what)], at(place));
    }
    check(&before, &[(0, Do::Delete)], page(""));
}

#[test]
fn a_picture_that_is_turned_or_mirrored_stays_so() {
    let page = |place: &str| format!("q {place} cm /I Do Q");
    for (before, after) in [
        ("0 40 -20 0 60 30", "0 40 -20 0 90 20"),
        ("-40 0 0 20 90 60", "-40 0 0 20 120 50"),
        ("40 0 0 -20 50 80", "40 0 0 -20 80 70"),
        ("30 10 -10 20 50 60", "30 10 -10 20 80 50"),
    ] {
        check(page(before), &[(0, Do::Move(30.0, 10.0))], page(after));
    }
}

/// To the right and down on the page as it is seen is somewhere else on the page as it is written.
#[test]
fn a_page_can_be_turned() {
    let page = |at: &str| format!("q 40 0 0 20 {at} cm /I Do Q");
    for (rotation, at) in [(90, "110 100"), (180, "80 110"), (270, "70 80")] {
        let entries = format!("/Rotate {rotation}");
        let changes = [(0, Do::Move(10.0, 20.0))];
        check_on(&entries, page("90 90"), &changes, page(at), 0);
    }
    // It is upright for who looks, whatever the page.
    let before = "q 60 0 0 60 40 40 cm /I Do Q";
    let after = "q 0 -60 30 0 55 100 cm /New Do Q";
    check_on("/Rotate 270", before, &[(0, Do::Replace)], after, 0);
}

#[test]
fn a_new_picture_is_whole_and_upright() {
    let after = "q 60 0 0 30 40 55 cm /New Do Q";
    for old in ["60 0 0 60 40 40", "0 60 -60 0 100 40", "-60 0 0 60 100 40"] {
        let before = format!("q {old} cm /I Do Q");
        check(&before, &[(0, Do::Replace)], after);
        check(&before, &[(0, Do::ReplaceTurned)], after);
    }
    // What hides a part of it is as large as the new one.
    let before = "q /Light gs 60 0 0 60 40 40 cm /I Do Q";
    let with_mask = "q 1 0 0 .5 0 35 cm /Light gs 60 0 0 60 40 40 cm /New Do Q";
    check(before, &[(0, Do::Replace)], with_mask);
    // Nothing of the old one stays: its mask, its paint.
    for old in ["/M", "/S"] {
        let before = format!("/Pattern cs /P scn q 60 0 0 60 40 40 cm {old} Do Q");
        check(before, &[(0, Do::Replace)], after);
    }
}

#[test]
fn what_makes_a_picture_transparent_goes_with_it() {
    let below = "0 1 1 rg 0 0 200 90 re f";
    for (state, name) in [("/Half gs", "/I"), ("/Mixed gs", "/I"), ("", "/M")] {
        let page = |at: &str| format!("{below} q {state} 40 0 0 40 {at} cm {name} Do Q");
        let changes = [(0, Do::Move(100.0, -45.0))];
        check(page("20 20"), &changes, page("120 65"));
    }
    // A drawing that hides a part of it, too, when it is only for it.
    let page = |at: &str| format!("{below} q 1 0 0 1 {at} cm /Light gs 40 0 0 40 40 40 cm /I Do Q");
    check(page("0 0"), &[(0, Do::Move(60.0, -45.0))], page("60 45"));
}

#[test]
fn a_stencil_keeps_its_paint() {
    for paint in ["1 0 1 rg", "/Pattern cs /P scn"] {
        let page = |at: &str| format!("{paint} q 40 0 0 40 {at} cm /S Do Q 0 0 9 9 re f");
        check(
            page("20 20"),
            &[(0, Do::Move(100.0, -45.0))],
            page("120 65"),
        );
    }
}

/// What comes right after its bytes stays, whatever it is made of.
#[test]
fn a_picture_written_in_the_content() {
    let texts: [&[u8]; 5] = [
        b"",
        b"BT /T 20 Tf 10 90 Td (plain) Tj ET",
        b"BT /T 20 Tf 10 90 Td (caff\xe8 \xe0\xe9\xf9) Tj ET",
        b"BT /T 20 Tf 10 90 Td (\x00A\x04\x10\xfe\xff\x81\x40) Tj ET",
        b"BT /T 20 Tf 10 90 Td <00410410FEFF> Tj ET",
    ];
    // Twelve bytes that look like their end, and a length that only their end tells.
    let known: &[u8] = b"BI /W 4 /H 3 /BPC 8 /CS /G ID \x00\xff EI Q q\x80\x10\x20\nEI";
    let unknown: &[u8] = b"BI /W 3 /H 3 /BPC 8 /CS /G /F /AHx ID ff00aa55 20c04080 e0> EI";
    for image in [known, unknown] {
        for (text, gap) in texts.iter().flat_map(|text| [(text, " "), (text, "\n")]) {
            let page = |at: &str, image: &[u8]| {
                let start = format!("1 w q 40 0 0 40 {at} cm ");
                [start.as_bytes(), image, gap.as_bytes(), b"Q ", text].concat()
            };
            let before = page("20 20", image);
            check(&before, &[(0, Do::Delete)], page("20 20", b""));
            let changes = [(0, Do::Move(100.0, -45.0))];
            check(&before, &changes, page("120 65", image));
            // With nothing between it and the text.
            let bare = |image: &[u8]| [b"9 0 0 9 1 1 cm ", image, gap.as_bytes(), text].concat();
            check(bare(image), &[(0, Do::Delete)], bare(b""));
        }
    }
}

/// Words that were apart stay so, also where a content has no space between two of them.
#[test]
fn what_is_beside_a_picture_stays_apart() {
    for (before, after) in [
        (
            "q 40 0 0 20 30 30 cm/I Do/Half gs 0 0 1 1 re f Q",
            "/Half gs 30 30 40 20 re f",
        ),
        (
            "40 0 0 20 30 30 cm[]0 d/I Do[]0 d 0 0 1 1 re f",
            "30 30 40 20 re f",
        ),
    ] {
        check(before, &[(0, Do::Delete)], after);
    }
    let before = "40 0 0 20 30 30 cm/I Do/Half gs 0 0 .2 .4 re f";
    let after = "q 40 0 0 20 90 110 cm /I Do Q /Half gs 30 30 8 8 re f";
    check(before, &[(0, Do::Move(60.0, -80.0))], after);
}

#[test]
fn strips_are_one_picture() {
    let strips = |x: i32, y: i32| -> String {
        let one = |index: i32| format!("q 60 0 0 20 {x} {} cm /I Do Q ", y - index * 20);
        (0..4).map(one).collect()
    };
    let other = "q 60 0 0 20 20 150 cm /I Do Q";
    let before = strips(20, 90) + other;
    let pieces = pictures(&open(&document(&[before.as_bytes()], "")), 0);
    let pixels = pieces.iter().map(|one| one.picture().unwrap().pixels);
    assert_eq!(pixels.collect::<Vec<_>>(), [(3, 12), (3, 3)]);
    let moved = strips(100, 100) + other;
    check(&before, &[(0, Do::Move(80.0, -10.0))], moved);
    let new = format!("q 60 0 0 30 20 55 cm /New Do Q {other}");
    check(&before, &[(0, Do::Replace)], new);
    check(&before, &[(0, Do::Delete)], other);
}

#[test]
fn a_picture_stays_on_its_layer() {
    for before in [
        "/OC /On BDC q 60 0 0 60 40 40 cm /I Do Q EMC",
        "q 60 0 0 60 40 40 cm /L Do Q",
    ] {
        let after = "q 60 0 0 30 40 55 cm /New Do Q";
        check(before, &[(0, Do::Replace)], after);
        let pdf = document(&[before.as_bytes()], "");
        let page = changed(&pdf, &[(0, 0, Do::Replace)]);
        let page = ContentReader::new(&page).unwrap().page(0).unwrap();
        assert!(page.images[0].mark.is_some(), "{before}");
    }
}
