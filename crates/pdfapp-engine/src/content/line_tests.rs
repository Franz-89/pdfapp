//! The lines that a person sees on small pages.

use std::time::{Duration, Instant};

use pdfapp_core::InputFile;
use pdfapp_page::{Action, Point};
use pdfapp_testkit::{Page, PdfBuilder, RawPdf};
use qpdf::QPdf;

use super::lines::Line;
use super::obstacles::Obstacle;
use super::tests::{HELVETICA, composite, document, plain, read};
use super::{Color, ContentReader, PageContent};
use crate::Renderer;

fn texts(lines: &[Line]) -> Vec<&str> {
    lines.iter().map(|line| line.text.as_str()).collect()
}

/// The text of each letter of a line, in the order in which they are seen.
fn by_letter(line: &Line) -> Vec<&str> {
    let letters = line.letters.iter().map(|one| one.text.clone());
    letters
        .map(|text| &line.text[text.start as usize..text.end as usize])
        .collect()
}

#[test]
fn letters_written_in_any_way_make_a_line() {
    // A letter at a time and from the last, words, and one operator with a wide space.
    let page = plain(
        "BT /F1 10 Tf 1 0 0 1 65.6 100 Tm (d) Tj 1 0 0 1 60 100 Tm (n) Tj 1 0 0 1 54.4 100 Tm (e) Tj \
         1 0 0 1 20 100 Tm (Words) Tj ( ) Tj 1 0 0 1 20 80 Tm [(two) -400 (words)] TJ \
         1 0 0 1 20 300 Tm (top) Tj 1 0 0 1 200 300 Tm (far) Tj 1 0 0 1 9 9 Tm (  ) Tj ET",
    );
    let lines = page.lines();
    assert_eq!(texts(&lines), ["top", "far", "Words end", "two words"]);
    let ids: Vec<u32> = lines.iter().map(|line| line.id).collect();
    assert_eq!(ids, [0, 1, 2, 3]);
    let expected = ["W", "o", "r", "d", "s", " ", "e", "n", "d"];
    assert_eq!(by_letter(&lines[2]), expected);
    // The white between the words of the last is of no letter.
    assert_eq!(by_letter(&lines[3]).concat(), "twowords");
}

#[test]
fn a_page_read_again_has_the_same_lines() {
    let pdf = document(
        RawPdf::new(),
        HELVETICA,
        "",
        b"BT /F1 10 Tf 9 99 Td (one) Tj 50 0 Td (two) Tj 0 -30 Td (three) Tj ET",
    );
    let pdf = QPdf::read_from_memory(pdf).unwrap();
    let mut reader = ContentReader::new(&pdf).unwrap();
    let mut said = || format!("{:?}", reader.page(0).unwrap().lines());
    assert_eq!(said(), said());
}

#[test]
fn columns_are_not_one_line_but_spread_words_are() {
    // Twelve points of white, with letters of ten.
    let row = |y: u32| format!("1 0 0 1 20 {y} Tm (HHH) Tj 1 0 0 1 53.66 {y} Tm (HHH) Tj ");
    let one = plain(&format!("BT /F1 10 Tf {} ET", row(100)));
    assert_eq!(texts(&one.lines()), ["HHH HHH"]);
    let three = [row(100), row(112), row(124)].concat();
    let three = plain(&format!("BT /F1 10 Tf {three} ET"));
    assert_eq!(texts(&three.lines()), ["HHH"; 6]);
}

#[test]
fn what_is_raised_is_in_its_line() {
    let page = plain(
        "BT /F1 10 Tf 20 100 Td (E = mc) Tj /F1 6 Tf 4 Ts (2) Tj /F1 10 Tf 0 Ts ( here) Tj \
         1 0 0 1 20 50 Tm (x) Tj 1 0 0 1 25 47 Tm /F1 6 Tf (i) Tj 1 0 0 1 28 50 Tm /F1 10 Tf (y) Tj ET",
    );
    let lines = page.lines();
    assert_eq!(texts(&lines), ["E = mc2 here", "xiy"]);
    assert_eq!(lines[0].size, 10.0);
}

#[test]
fn copies_of_a_letter_are_not_read_twice() {
    let page = plain(
        "BT /F1 10 Tf 20 100 Td (bold) Tj 1 0 0 1 21 100 Tm (bold) Tj \
         1 0 0 1 20 50 Tm (shadow) Tj 1 0 0 1 21.5 48 Tm (shadow) Tj \
         1 0 0 1 20 20 Tm (matrix) Tj 1 0 0 1 36 20 Tm (real) Tj \
         1 0 0 1 20 10 Tm (l) Tj (l) Tj 1 0 0 1 20 0 Tm [(l) 200 (l) 200 (l)] TJ ET",
    );
    let lines = page.lines();
    assert_eq!(texts(&lines)[..2], ["bold", "shadow"]);
    for line in &lines[..2] {
        assert_eq!(line.obstacles, [Obstacle::DrawnAgain]);
        let copies = line.letters.iter().filter(|one| one.is_copy).count();
        assert_eq!(copies * 2, line.letters.len());
    }
    // The one on top is the line.
    assert_eq!(page.to_view.apply(lines[1].start), Point::new(21.5, 552.0));
    // They only share a place and a letter.
    assert_eq!(
        (lines[2].text.len(), &lines[2].obstacles[..]),
        (10, &[][..])
    );
    assert_eq!(texts(&lines)[3..], ["ll", "lll"]);
}

#[test]
fn a_long_note_does_not_cut_its_line() {
    let page = plain(
        "BT /F1 10 Tf 20 100 Td (x) Tj 1 0 0 1 25 104 Tm /F1 6 Tf (see a note) Tj \
         1 0 0 1 55 100 Tm /F1 10 Tf (= y) Tj ET",
    );
    assert_eq!(texts(&page.lines()), ["xsee a note = y"]);
}

/// As in a form of the American taxes: a title of two rows, with an arrow, beside a sentence.
#[test]
fn a_title_beside_a_sentence_is_not_a_part_of_it() {
    let page = plain(
        "BT /F1 7 Tf 1 0 0 1 300 116.5 Tm (You) Tj /F1 7.5 Tf 1 0 0 1 36 115.95 Tm (Campaign) Tj \
         /F1 6 Tf 1 0 0 1 72 117.45 Tm (>) Tj /F1 8 Tf 1 0 0 1 80 115.29 Tm (Check here) Tj ET",
    );
    let mut lines = page.lines();
    lines.sort_by(|a, b| a.text.cmp(&b.text));
    assert_eq!(texts(&lines), ["Campaign >", "Check here", "You"]);
}

/// Two lines, one of which goes up, on a page that is cropped and turned.
fn turned(degrees: i32) -> Vec<u8> {
    let page = Page::new("level")
        .size(400, 600)
        .rotate(degrees)
        .entry("/CropBox [30 20 350 500] /UserUnit 2")
        .draw("BT /F1 20 Tf 0 1 -1 0 300 200 Tm (upwards) Tj ET");
    PdfBuilder::new().page(page).build()
}

#[test]
fn lines_are_where_they_are_seen() {
    for degrees in [0, 90, 180, 270] {
        let pdf = turned(degrees);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.pdf");
        std::fs::write(&path, &pdf).unwrap();
        let theirs = Renderer::new()
            .text_lines(&InputFile::new(path), 0)
            .unwrap();
        let lines = read(&pdf).lines();
        // The level ones first, as the page is seen.
        let first = if degrees == 90 { "upwards" } else { "level" };
        assert_eq!(lines[0].text, first, "{degrees}");
        for line in &lines {
            let same = theirs.lines.iter().find(|one| one.text.trim() == line.text);
            let same = same.unwrap_or_else(|| panic!("{degrees} {}", line.text));
            // The start and the end are the same, the height is not measured in one way.
            let middle = |a: Point, b: Point| (a + b) * 0.5;
            let ends = |[a, b, c, d]: [Point; 4]| [middle(a, d), middle(b, c)];
            for (mine, other) in ends(line.quad.0).into_iter().zip(ends(same.quad.0)) {
                let away = (mine - other).length();
                assert!(away < 0.2 * line.size, "{degrees} {} {away}", line.text);
            }
        }
        let size = |text: &str| lines.iter().find(|line| line.text == text).unwrap().size;
        assert_eq!((size("level"), size("upwards")), (96.0, 40.0));
    }
}

const TWO: &str = "1 begincodespacerange <0000> <ffff> endcodespacerange";

/// A page with a font of codes of two bytes, which mean what `map` says.
fn mapped(map: &str, content: &str) -> PageContent {
    let mut raw = RawPdf::new();
    let map = format!("{TWO} {map}");
    let fonts = composite(&mut raw, "/Identity-H", "/DW 500", &map);
    let fonts = format!("{HELVETICA} {fonts}");
    read(&document(raw, &fonts, "", content.as_bytes()))
}

#[test]
fn right_to_left_words_are_read_from_the_right() {
    // Seen from the left: two words of Hebrew, 42 and a word of Hebrew.
    let page = mapped(
        "1 beginbfrange <0001> <0009> <05d0> endbfrange",
        "BT 20 100 Td /F2 10 Tf <0003> Tj <00020001> Tj /F1 10 Tf ( 42 ) Tj /F2 10 Tf <00050004> Tj \
         1 0 0 1 20 50 Tm /F1 10 Tf (the word ) Tj /F2 10 Tf <00020001> Tj /F1 10 Tf ( is here) Tj ET",
    );
    let lines = page.lines();
    let expected = [
        "\u{5d3}\u{5d4} 42 \u{5d0}\u{5d1}\u{5d2}",
        "the word \u{5d0}\u{5d1} is here",
    ];
    assert_eq!(texts(&lines), expected);
    assert_eq!(by_letter(&lines[0])[..3], ["\u{5d2}", "\u{5d1}", "\u{5d0}"]);
    for line in &lines {
        assert_eq!(line.obstacles, [Obstacle::RightToLeft]);
        assert_eq!(
            line.obstacle_to(Action::Retype),
            Some(Obstacle::RightToLeft)
        );
        for action in [
            Action::Move,
            Action::Restyle,
            Action::Recolor,
            Action::Delete,
        ] {
            assert_eq!(line.obstacle_to(action), None);
        }
    }
}

#[test]
fn what_a_mark_says_is_read_where_letters_say_nothing() {
    let page = mapped(
        "1 beginbfchar <0001> <0041> endbfchar",
        "BT /F2 10 Tf <0001> Tj /Span <</ActualText (fin)>> BDC <00010008> Tj <0009> Tj EMC \
         <0001> Tj /Span <</ActualText (no)>> BDC <0001> Tj EMC <0007> Tj ET",
    );
    let lines = page.lines();
    assert_eq!(texts(&lines), ["AfinAA\u{fffd}"]);
    assert_eq!(
        by_letter(&lines[0]),
        ["A", "fin", "", "", "A", "A", "\u{fffd}"]
    );
    assert_eq!(lines[0].obstacles, [Obstacle::UnknownCharacters]);
}

#[test]
fn each_obstacle_is_told() {
    let alone = |page: PageContent| {
        let lines = page.lines();
        assert_eq!(lines.len(), 1, "{:?}", texts(&lines));
        lines[0].obstacles.clone()
    };
    assert_eq!(alone(plain("BT /F1 9 Tf (a) Tj ET")), []);
    let invisible = plain("BT /F1 9 Tf 3 Tr (a) Tj ET");
    let line = &invisible.lines()[0];
    for action in [
        Action::Retype,
        Action::Move,
        Action::Recolor,
        Action::Delete,
    ] {
        assert_eq!(line.obstacle_to(action), Some(Obstacle::Invisible));
    }
    assert_eq!(alone(plain("BT /F1 9 Tf 7 Tr (a) Tj ET")), [Obstacle::Cuts]);
    let no_font = alone(plain("BT /F7 9 Tf (a) Tj ET"));
    assert_eq!(no_font, [Obstacle::UnknownFont]);
    let others = "/ColorSpace << /N [/Separation /None /DeviceGray 9 0 R] >>";
    let content = b"BT /N cs 1 scn /F1 9 Tf (a) Tj ET";
    let no_ink = read(&document(RawPdf::new(), HELVETICA, others, content));
    assert_eq!(alone(no_ink), [Obstacle::Invisible]);

    let mut raw = RawPdf::new();
    let drawing = raw.add_stream("", b"1 0 d0 1 0 0 rg 0 0 1 1 re f");
    let drawn = format!(
        "/F3 << /Type /Font /Subtype /Type3 /FontBBox [0 0 1 1] /FontMatrix [1 0 0 1 0 0] \
         /FirstChar 97 /LastChar 97 /Widths [1] /CharProcs << /a {drawing} 0 R >> \
         /Encoding << /Differences [97 /a] >> >>"
    );
    let drawn = read(&document(raw, &drawn, "", b"BT /F3 9 Tf (a) Tj ET"));
    let line = &drawn.lines()[0];
    assert_eq!(line.obstacle_to(Action::Recolor), Some(Obstacle::OwnColors));
    assert_eq!(line.obstacle_to(Action::Retype), None);

    let han = "1 beginbfchar <0001> <4e00> endbfchar";
    let han = alone(mapped(han, "BT /F2 9 Tf <0001> Tj ET"));
    assert_eq!(han, [Obstacle::EastAsian]);
    let private = "1 beginbfchar <0001> <e001> endbfchar";
    let private = alone(mapped(private, "BT /F2 9 Tf <0001> Tj ET"));
    assert_eq!(private, [Obstacle::UnknownCharacters]);

    let mut raw = RawPdf::new();
    let map = format!("{TWO} 1 beginbfrange <0001> <0009> <0041> endbfrange");
    let fonts = composite(&mut raw, "/Identity-V", "", &map);
    let content = b"BT /F2 10 Tf 50 500 Td <0001> Tj <00020003> Tj ET";
    let page = read(&document(raw, &fonts, "", content));
    let lines = page.lines();
    assert_eq!(texts(&lines), ["ABC"]);
    assert_eq!(lines[0].obstacles, [Obstacle::Vertical]);
    // From the top to the bottom: the first corner is at the right.
    let corners = lines[0].quad.0.map(|p| (p.x.round(), p.y.round()));
    assert_eq!(
        corners,
        [(55.0, 100.0), (55.0, 130.0), (45.0, 130.0), (45.0, 100.0)]
    );
}

#[test]
fn what_is_not_shown_is_in_no_line() {
    let mut raw = RawPdf::new();
    let layer = raw.add("<< /Type /OCG /Name (Hidden) >>");
    let others = format!("/Properties << /L {layer} 0 R >>");
    let content =
        b"BT /F1 9 Tf /OC /L BDC (hidden) Tj EMC 0 50 Td (seen) Tj /F1 0 Tf (small) Tj ET";
    let page = read(&document(raw, HELVETICA, &others, content));
    assert_eq!(texts(&page.lines()), ["seen"]);
}

/// The first cell of a table has more text than fits. The second is cut too, or is not, or their boxes
/// have half a point in common.
#[test]
fn a_text_cut_in_its_cell_is_not_joined_to_the_next() {
    let first = "BT /F1 12 Tf 72 510 Td (A long text of a cell) Tj ET Q";
    let second = "BT /F1 12 Tf 104 510 Td (Next cell) Tj ET Q";
    for (one, two) in [
        ("72 500 30 20", "102 500 90 20 re W n"),
        ("72 500 30 20", ""),
        ("72 500 32 20", "103.5 500 90 20 re W n"),
    ] {
        let page = plain(&format!("q {one} re W n {first} q {two} {second}"));
        let lines = page.lines();
        assert_eq!(texts(&lines), ["A long", "Next cell"], "{one} {two}");
        assert_eq!((lines[0].is_cut, lines[1].is_cut), (true, false));
        // All the letters of the first are known, also those that nobody sees.
        assert_eq!(lines[0].letters.len() + lines[0].unseen.len(), 21);
    }
    // The second starts out of its cell.
    let content = "BT /F1 12 Tf 72 510 Td (Cell) Tj ET \
                   q 100 500 60 20 re W n BT /F1 12 Tf 90 510 Td (Next one) Tj ET Q";
    let lines = plain(content).lines();
    assert_eq!(
        (texts(&lines), lines[1].unseen.len()),
        (vec!["Cell", "ext one"], 1)
    );
    // Two cells with short texts, each in its box.
    let content = "q 72 500 33 20 re W n BT /F1 12 Tf 74 510 Td (Rome) Tj ET Q \
                   q 105 500 60 20 re W n BT /F1 12 Tf 115 510 Td (Italy) Tj ET Q";
    assert_eq!(texts(&plain(content).lines()), ["Rome", "Italy"]);
    // Words that have each a box of its own, and nothing cut, are still a line.
    let content = "q 72 500 34 20 re W n BT /F1 12 Tf 72 510 Td (Words) Tj ET Q \
                   q 109 500 60 20 re W n BT /F1 12 Tf 110 510 Td (in boxes) Tj ET Q";
    let lines = plain(content).lines();
    assert_eq!(
        (texts(&lines), lines[0].is_cut),
        (vec!["Words in boxes"], false)
    );
}

/// Written a letter at a time, or a word, with those that are cut before and after.
#[test]
fn a_cut_line_knows_the_letters_that_nobody_sees() {
    let content = "q 72 500 40 20 re W n BT /F1 12 Tf 30 510 Td (So) Tj (m) Tj (e ) Tj (long ) Tj (text ) Tj (in) Tj \
                   ( a ) Tj (c) Tj (e) Tj (l) Tj (l) Tj ET Q \
                   q 0 0 9 9 re W n BT /F1 12 Tf 200 510 Td (another) Tj ET Q";
    let page = plain(content);
    let lines = page.lines();
    assert_eq!(texts(&lines), ["ong text "]);
    let mut all: Vec<u32> = lines[0].letters.iter().map(|one| one.letter).collect();
    all.extend(&lines[0].unseen);
    all.sort_unstable();
    assert_eq!(all, (0..24).collect::<Vec<u32>>());
}

#[test]
fn what_is_seen_is_in_a_line_and_what_is_not_is_in_none() {
    let page = plain(
        "q 72 500 30 20 re W n BT /F1 12 Tf 72 505 Td (A lWWWW) Tj ET Q \
         q 100 400 25 60 re W n BT /F1 60 Tf 100 402 Td (W) Tj ET Q \
         q 0 300 400 4 re W n BT /F1 12 Tf 72 295 Td (low ) Tj (row) Tj ET Q \
         q 0 0 9 9 re W n BT /F1 12 Tf 99 99 Td (all cut) Tj ET Q \
         BT /F1 12 Tf 390 50 Td (page) Tj 99 0 Td (off it) Tj ET",
    );
    let lines = page.lines();
    assert_eq!(texts(&lines), ["A lWW", "W", "low row", "pa"]);
    assert!(lines.iter().all(|line| line.is_cut));
    assert_eq!(lines[0].unseen.len(), 2);
}

#[test]
fn what_is_seen_and_what_is_not_are_two_lines() {
    let others = "/ExtGState << /A << /ca 0 >> /B << /ca 1 >> >>";
    let content = b"BT /F1 12 Tf 72 500 Td (Seen) Tj 3 Tr 33 0 Td (hidden) Tj 0 Tr \
                    -33 -40 Td /A gs (clear) Tj /B gs 1 Tr (line) Tj ET";
    let lines = read(&document(RawPdf::new(), HELVETICA, others, content)).lines();
    let found: Vec<_> = lines
        .iter()
        .map(|line| (line.text.as_str(), !line.obstacles.is_empty()))
        .collect();
    let expected = [
        ("Seen", false),
        ("hidden", true),
        ("clear", true),
        ("line", false),
    ];
    assert_eq!(found, expected);
}

#[test]
fn a_text_that_cuts_is_told_in_all_its_ways() {
    for mode in 4..=7 {
        let page = plain(&format!(
            "BT /F1 9 Tf 1 0 0 rg 0 1 0 RG {mode} Tr (a) Tj ET"
        ));
        let line = &page.lines()[0];
        assert_eq!(line.obstacles, [Obstacle::Cuts], "{mode}");
        let color = match mode {
            5 => [0.0, 1.0, 0.0],
            _ => [1.0, 0.0, 0.0],
        };
        assert_eq!(line.color, Some(Color::Rgb(color)), "{mode}");
    }
}

/// White in the same place in one other row is a wide space, in two it is between columns.
#[test]
fn two_rows_do_not_make_columns() {
    let row = |y: u32| format!("1 0 0 1 20 {y} Tm (HHH) Tj 1 0 0 1 53.66 {y} Tm (HHH) Tj ");
    let two = plain(&format!("BT /F1 10 Tf {}{} ET", row(100), row(112)));
    assert_eq!(texts(&two.lines()), ["HHH HHH"; 2]);
}

/// Marks inside marks, each asked for by each letter, and nothing that speaks for them.
#[test]
fn many_marks_and_many_letters_end() {
    let mut raw = RawPdf::new();
    let fonts = composite(&mut raw, "/Identity-H", "", "");
    let content = [
        b"/P BMC ".repeat(50_000),
        b"BT /F2 12 Tf 9 99 Td <".to_vec(),
        b"0041".repeat(50_000),
        b"> Tj ET".to_vec(),
    ];
    let page = read(&document(raw, &fonts, "", &content.concat()));
    let start = Instant::now();
    assert_eq!(page.lines().len(), 1);
    let limit = if cfg!(debug_assertions) { 10 } else { 1 };
    assert!(
        start.elapsed() < Duration::from_secs(limit),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn a_line_has_a_color_only_when_it_is_one() {
    let page = plain(
        "BT /F1 9 Tf 1 0 0 rg (a) Tj (b) Tj 0 50 Td (c) Tj 0 g (d) Tj 0 50 Td 1 Tr 0 1 0 RG (e) Tj ET",
    );
    let lines = page.lines();
    let colors: Vec<_> = lines.iter().map(|line| line.color).collect();
    let (red, green) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
    assert_eq!(
        colors,
        [Some(Color::Rgb(green)), None, Some(Color::Rgb(red))]
    );
    let one: Vec<bool> = lines.iter().map(|line| line.is_one_color).collect();
    assert_eq!(one, [true, false, true]);
    // An ink of its own, chosen twice in the same way, then in another.
    let others = "/ColorSpace << /S [/Separation /Gold /DeviceGray 9 0 R] >>";
    let content =
        b"BT /F1 9 Tf /S cs .5 scn (a) Tj /S cs .5 scn (b) Tj 0 50 Td (c) Tj 1 scn (d) Tj ET";
    let lines = read(&document(RawPdf::new(), HELVETICA, others, content)).lines();
    let inks: Vec<_> = lines
        .iter()
        .map(|line| (line.color, line.is_one_color))
        .collect();
    assert_eq!(inks, [(None, false), (None, true)]);
}

#[test]
fn a_line_says_how_large_it_is_and_what_is_over_it() {
    let page = plain(
        "BT /F1 9 Tf (one) Tj /F1 6 Tf 3 Ts (2) Tj /F1 9 Tf 0 Ts 0 50 Td (two) Tj ET \
         BI /W 1 /H 1 /BPC 8 /CS /G ID x EI BT 0 50 Td ( ) Tj ET",
    );
    let lines = page.lines();
    let found: Vec<_> = lines
        .iter()
        .map(|line| (line.is_one_size, line.painted))
        .collect();
    assert_eq!(found, [(true, 2), (false, 1)]);
    assert_eq!(page.images[0].painted, 3);
}

#[test]
fn a_page_full_of_pieces_ends() {
    // Everywhere, one over the other, and all on one row.
    let scattered = |i: u64| (i * 7919 % 380_000, i * 104_729 % 590_000, 1 + i % 13);
    let in_a_row = |i: u64| (i * 7919 % 380_000, 5, 1 + i % 3);
    let in_a_column = |i: u64| (5, i * 3, 1 + i % 3);
    for place in [
        scattered as fn(u64) -> (u64, u64, u64),
        in_a_row,
        in_a_column,
    ] {
        let mut content = String::from("BT ");
        for i in 0..60_000 {
            let (x, y, size) = place(i);
            let (x, y) = (x as f64 / 1000.0, y as f64 / 1000.0);
            content += &format!("/F1 {size} Tf 1 0 0 1 {x} {y} Tm (a) Tj ");
        }
        let page = plain(&content);
        let start = Instant::now();
        let lines = page.lines();
        let limit = if cfg!(debug_assertions) { 40 } else { 4 };
        assert!(
            start.elapsed() < Duration::from_secs(limit),
            "{:?}",
            start.elapsed()
        );
        let letters: usize = lines.iter().map(|line| line.letters.len()).sum();
        assert_eq!(letters, 60_000);
    }
}
