//! Writing in a line that is already on a page, with the letters of its own font.

use std::sync::Arc;

use pdfapp_page::*;

use crate::pieces::line;

const RED: Color = Color(255, 0, 0);

/// A square of half its width, so that a letter can be told by its place and size.
fn square(width: f64) -> Path {
    Path::polygon(Quad::from(Rect::new(0.0, -width / 2.0, width / 2.0, 0.0)).0)
}

pub fn letter(text: &str, width: f64) -> Letter {
    let is_blank = text.trim().is_empty();
    Letter {
        text: text.into(),
        outline: Some(if is_blank {
            Path::default()
        } else {
            square(width)
        }),
        width,
    }
}

/// Every letter is half as wide as the font is tall.
pub fn style(letters: &str, size: f64) -> Style {
    Style {
        letters: letters
            .chars()
            .map(|c| letter(&c.to_string(), 0.5))
            .collect(),
        shape: Matrix::IDENTITY.after(size, size, Point::default()),
        spacing: 0.0,
        color: Color::BLACK,
        similar: FontId::default(),
    }
}

/// The letters of a text one after the other, all of the first style.
fn written(style: &Style, text: &str, step: f64) -> Vec<Written> {
    let found = |c: char| style.letters.iter().position(|l| l.text == c.to_string());
    text.chars()
        .enumerate()
        .map(|(i, c)| Written {
            style: 0,
            letter: found(c).unwrap() as u32,
            at: Point::new(i as f64 * step, 0.0),
        })
        .collect()
}

/// "Total 100", 12 points tall: each letter takes 6.
fn total() -> Letters {
    let style = style("Total 1025", 12.0);
    let line = written(&style, "Total 100", 6.0);
    Letters::new(vec![style], line).unwrap()
}

fn places(rewritten: &Rewritten) -> Vec<f64> {
    rewritten.letters.iter().map(|l| l.at.x).collect()
}

fn kept(rewritten: &Rewritten) -> String {
    let mark = |l: &PlacedLetter| match l.source {
        Source::Kept(_) => 'k',
        Source::Same(_) => 's',
        Source::Similar(_) => 'o',
    };
    rewritten.letters.iter().map(mark).collect()
}

#[test]
fn what_is_not_touched_stays_exactly_where_it_is() {
    let style = style("Total 1025", 12.0);
    let mut line = written(&style, "Total 100", 6.0);
    // As in a justified line, with letters nearer than usual.
    for (i, written) in line.iter_mut().enumerate() {
        written.at.x += if i > 5 { 7.3 } else { 0.1 * (i % 3) as f64 };
    }
    let before: Vec<f64> = line.iter().map(|w| w.at.x).collect();
    let letters = Letters::new(vec![style], line).unwrap();
    let fonts = Fonts::new();
    assert_eq!(letters.text(), "Total 100");
    let same = letters.rewrite("Total 100", &fonts);
    assert_eq!(places(&same), before);
    assert_eq!(kept(&same), "kkkkkkkkk");

    let changed = letters.rewrite("Total 200", &fonts);
    assert_eq!(kept(&changed), "kkkkkkskk");
    // The wide space is still there, and what follows is as far from the new letter as its width says.
    assert_eq!(places(&changed)[..7], before[..7]);
    assert_eq!(changed.letters[7].at.x, before[6] + 6.0);

    // Two changes, and the words between them stay as they are.
    let twice = letters.rewrite("total 105", &fonts);
    assert_eq!(kept(&twice), "skkkkkkks");
    assert_eq!(twice.letters.len(), 9);
}

#[test]
fn letters_are_added_and_taken_away() {
    let (letters, fonts) = (total(), Fonts::new());
    let longer = letters.rewrite("Total 1200", &fonts);
    assert_eq!(kept(&longer), "kkkkkkkskk");
    assert_eq!(
        places(&longer),
        (0..10).map(|i| f64::from(i) * 6.0).collect::<Vec<_>>()
    );
    assert_eq!(longer.width, 60.0);
    let shorter = letters.rewrite("100", &fonts);
    assert_eq!(kept(&shorter), "kkk");
    assert_eq!(places(&shorter), [0.0, 6.0, 12.0]);
    let nothing = letters.rewrite("", &fonts);
    assert_eq!((nothing.letters.len(), nothing.width), (0, 0.0));
}

#[test]
fn a_letter_that_the_font_lacks_comes_from_a_similar_one() {
    let (letters, fonts) = (total(), Fonts::new());
    let rewritten = letters.rewrite("Total 1€0", &fonts);
    assert_eq!(kept(&rewritten), "kkkkkkkok");
    assert_eq!(rewritten.missing, []);
    let euro = &rewritten.letters[7];
    let Source::Similar(glyph) = euro.source else {
        panic!()
    };
    let width = fonts.advance(FontId::default(), glyph) * 12.0;
    assert!((rewritten.letters[8].at.x - euro.at.x - width).abs() < 1e-9);
    assert_eq!(&"Total 1€0"[euro.text.clone()], "€");

    let japanese = letters.rewrite("Total 日0", &fonts);
    assert_eq!(japanese.missing, ['日']);
    assert_eq!(kept(&japanese), "kkkkkkk");
}

/// "abc" in one font and "日" in another: it can be written anywhere in the line.
#[test]
fn a_letter_that_only_another_look_of_the_line_has_is_taken_from_there() {
    let (first, second) = (style("abc", 10.0), style("日", 20.0));
    let mut line = written(&first, "abc", 5.0);
    line.push(Written {
        style: 1,
        letter: 0,
        at: Point::new(15.0, 0.0),
    });
    let letters = Letters::new(vec![first, second], line).unwrap();
    let fonts = Fonts::new();
    for text in ["日abc日", "a日bc日", "abc日日", "日"] {
        let rewritten = letters.rewrite(text, &fonts);
        assert_eq!(rewritten.missing, [], "{text}");
        assert_eq!(rewritten.letters.len(), text.chars().count());
        let of_it = |letter: &&PlacedLetter| &text[letter.text.clone()] == "日";
        let mut lent = rewritten.letters.iter().filter(of_it);
        assert!(lent.all(|letter| letter.style == 1));
    }
    let rewritten = letters.rewrite("日abc日", &fonts);
    assert_eq!(kept(&rewritten), "skkkk");
    assert_eq!(
        rewritten.letters[1].at.x, 10.0,
        "as wide as in its own look"
    );
    // What the included fonts have looks like the letters beside it, as before.
    let rewritten = letters.rewrite("abcx日", &fonts);
    assert_eq!(
        (kept(&rewritten).as_str(), rewritten.letters[3].style),
        ("kkkok", 0)
    );
    assert_eq!(letters.rewrite("本abc日", &fonts).missing, ['本']);
}

/// The document has a Hebrew letter in one of its fonts. In a line that goes from left to right it would be
/// written the wrong way, wherever it is typed.
#[test]
fn what_goes_from_right_to_left_is_missing_also_when_the_line_has_it() {
    let (first, second) = (style("abc", 10.0), style("א", 20.0));
    let line = written(&first, "abc", 5.0);
    let letters = Letters::new(vec![first, second], line).unwrap();
    let fonts = Fonts::new();
    for text in ["אabc", "aאbc", "abcא", "א"] {
        let rewritten = letters.rewrite(text, &fonts);
        assert_eq!(rewritten.missing, ['א'], "{text}");
        assert_eq!(rewritten.letters.len(), text.chars().count() - 1, "{text}");
    }
    assert_eq!(letters.rewrite("abcשa", &fonts).missing, ['ש']);
}

#[test]
fn an_accent_is_never_put_beside_its_letter() {
    let mut own = style("ae", 10.0);
    own.letters.push(letter("é", 0.5));
    let line = written(&own, "ae", 5.0);
    let letters = Letters::new(vec![own], line).unwrap();
    let rewritten = letters.rewrite("ae\u{301}", &Fonts::new());
    // The letter with its accent, which the font has.
    assert_eq!(kept(&rewritten), "ks");
    assert_eq!(rewritten.letters[1].text, 1..4);
}

#[test]
fn a_ligature_that_is_changed_becomes_its_letters() {
    let mut own = style("fia", 10.0);
    own.letters.push(letter("fi", 0.8));
    let line = [3, 2]
        .into_iter()
        .zip([0.0, 8.0])
        .map(|(letter, x)| Written {
            style: 0,
            letter,
            at: Point::new(x, 0.0),
        });
    let letters = Arc::new(Letters::new(vec![own], line.collect()).unwrap());
    let fonts = Fonts::new();
    assert_eq!(letters.text(), "fia");
    let rewritten = letters.rewrite("faa", &fonts);
    assert_eq!(kept(&rewritten), "ssk");
    assert_eq!(places(&rewritten), [0.0, 5.0, 10.0]);

    // The caret goes also between its two letters.
    let piece = with_text(&letters);
    let mut typing = Typing::in_line(&piece, letters, None, WordStop::End).unwrap();
    typing.select(1, 1);
    assert_eq!(typing.caret(&fonts).x, 4.0);
}

#[test]
fn what_is_written_looks_like_what_it_replaces() {
    let (plain, mut bold) = (style("the cat", 10.0), style("catdog", 20.0));
    bold.color = RED;
    let mut line = written(&plain, "the ", 5.0);
    for (i, letter) in (0..3).zip([0, 1, 2]) {
        line.push(Written {
            style: 1,
            letter,
            at: Point::new(20.0 + f64::from(i) * 10.0, -2.0),
        });
    }
    let letters = Letters::new(vec![plain, bold], line).unwrap();
    let fonts = Fonts::new();
    let rewritten = letters.rewrite("the dog", &fonts);
    assert_eq!(kept(&rewritten), "kkkksss");
    assert_eq!(places(&rewritten)[4..], [20.0, 30.0, 40.0]);
    assert!(
        rewritten.letters[4..]
            .iter()
            .all(|l| l.style == 1 && l.at.y == -2.0)
    );
    // With nothing to replace, like the letter before.
    let longer = letters.rewrite("the catd", &fonts);
    assert_eq!(longer.letters[7].style, 1);
    let first = letters.rewrite("dthe cat", &fonts);
    assert_eq!(
        (first.letters[0].style, kept(&first).as_str()),
        (0, "okkkkkkk")
    );
}

pub fn with_text(letters: &Letters) -> Piece {
    let mut piece = line(0, Point::new(100.0, 200.0), 54.0, 0.0);
    let PieceKind::Line(line) = &mut piece.kind else {
        unreachable!()
    };
    line.text = letters.text().to_owned();
    piece
}

fn boxes(draws: &[Draw]) -> Vec<Rect> {
    let bounds = |draw: &Draw| drawn_bounds(std::slice::from_ref(draw), &Fonts::new());
    draws.iter().filter_map(bounds).collect()
}

fn near(a: Rect, b: Rect) -> bool {
    let differences = [
        a.left - b.left,
        a.top - b.top,
        a.right - b.right,
        a.bottom - b.bottom,
    ];
    differences.iter().all(|by| by.abs() < 1e-6)
}

#[test]
fn a_changed_line_is_drawn_with_its_letters_where_they_go() {
    let (letters, fonts) = (total(), Fonts::new());
    let piece = with_text(&letters);
    let same = letters.draw(&piece, &LineChange::default(), &fonts);
    let first = Rect::new(100.0, 197.0, 103.0, 200.0);
    // The space has nothing to draw.
    assert_eq!(same.len(), 8);
    assert!(near(boxes(&same)[0], first));
    assert!(near(boxes(&same)[7], first.moved(Point::new(48.0, 0.0))));

    let change = LineChange {
        text: Some("Total 120".into()),
        moved: Point::new(10.0, 20.0),
        scale: 2.0,
        color: Some(RED),
    };
    let draws = letters.draw(&piece, &change, &fonts);
    assert!(near(
        boxes(&draws)[0],
        Rect::new(110.0, 214.0, 116.0, 220.0)
    ));
    assert!(near(
        boxes(&draws)[7],
        Rect::new(206.0, 214.0, 212.0, 220.0)
    ));
    for draw in &draws {
        let Draw::Fill { paint, .. } = draw else {
            panic!()
        };
        assert_eq!((paint.color, paint.opacity), (RED, 1.0));
    }
    // Turned around the start of the line.
    let mut turned = line(0, Point::new(100.0, 200.0), 54.0, 90.0);
    turned.kind = match (turned.kind, &piece.kind) {
        (PieceKind::Line(turned), PieceKind::Line(line)) => PieceKind::Line(Line {
            text: line.text.clone(),
            ..turned
        }),
        _ => unreachable!(),
    };
    let draws = letters.draw(&turned, &LineChange::default(), &fonts);
    assert!(near(
        boxes(&draws)[0],
        Rect::new(100.0, 200.0, 103.0, 203.0)
    ));
    assert!(near(
        boxes(&draws)[1],
        Rect::new(100.0, 206.0, 103.0, 209.0)
    ));
}

#[test]
fn letters_without_an_outline_are_seen_as_similar_ones() {
    let mut style = style("ab", 12.0);
    style.letters.iter_mut().for_each(|l| l.outline = None);
    let line = written(&style, "ab", 6.0);
    let letters = Letters::new(vec![style], line).unwrap();
    assert!(!letters.has_outlines());
    let piece = with_text(&letters);
    let draws = letters.draw(&piece, &LineChange::default(), &Fonts::new());
    assert_eq!(draws.len(), 2);
    assert!(total().has_outlines());
}

#[test]
fn letters_that_make_no_sense_are_refused() {
    let line = |letter, style| {
        vec![Written {
            style,
            letter,
            at: Point::default(),
        }]
    };
    let one = || style("a", 12.0);
    assert!(Letters::new(vec![one()], line(0, 0)).is_ok());
    assert!(Letters::new(vec![one()], Vec::new()).is_ok());
    assert!(Letters::new(vec![one()], line(1, 0)).is_err());
    assert!(Letters::new(vec![one()], line(0, 1)).is_err());
    assert!(Letters::new(Vec::new(), Vec::new()).is_err());
    let changes: [fn(&mut Style); 5] = [
        |s| s.spacing = f64::NAN,
        |s| s.shape.a = f64::INFINITY,
        |s| s.letters[0].width = 1e300,
        |s| s.letters[0].outline = Some(Path::polygon([Point::new(f64::NAN, 0.0)])),
        |s| s.letters[0].text = "a".repeat(MAX_LINE_TEXT + 1),
    ];
    for change in changes {
        let mut style = one();
        change(&mut style);
        assert!(Letters::new(vec![style], line(0, 0)).is_err());
    }
    let mut far = line(0, 0);
    far[0].at.x = f64::NAN;
    assert!(Letters::new(vec![one()], far).is_err());
}

#[test]
fn letters_go_from_the_engine_to_the_app() {
    let letters = total();
    let json = serde_json::to_string(&letters).unwrap();
    assert_eq!(serde_json::from_str::<Letters>(&json).unwrap(), letters);
    let broken = json.replace(r#""style":0"#, r#""style":9"#);
    assert!(serde_json::from_str::<Letters>(&broken).is_err());
    assert!(!format!("{letters:?}").contains("Total"));
}

// --- Writing -------------------------------------------------------------------------------------

fn typing() -> (Piece, Typing, Fonts) {
    let letters = Arc::new(total());
    let piece = with_text(&letters);
    let typing = Typing::in_line(&piece, letters, None, WordStop::End).unwrap();
    (piece, typing, Fonts::new())
}

fn changed(typing: &Typing) -> LineChange {
    let Some(To::Line(change)) = typing.line_change(Point::default()) else {
        panic!()
    };
    change
}

#[test]
fn a_line_is_written_as_a_text_box_is() {
    let (_, mut t, fonts) = typing();
    assert_eq!(t.text(), "Total 100");
    assert_eq!(changed(&t), LineChange::default());
    t.go(Motion::WordLeft, true, &fonts);
    assert_eq!(t.selected_text(), "100");
    assert_eq!(t.insert("250", None), 0);
    assert_eq!(t.text(), "Total 250");
    assert_eq!(t.caret(&fonts).x, 54.0);
    let rects = t.rects(6..9, &fonts);
    assert_eq!(rects, [Rect::new(36.0, 0.0, 54.0, 12.0)]);
    assert_eq!(changed(&t).text.as_deref(), Some("Total 250"));
    // The second click takes a word, the arrows go to the ends of the one line there is.
    t.press(Point::new(3.0, 5.0), 2, false, &fonts);
    assert_eq!(t.selected_text(), "Total");
    t.go(Motion::Down, false, &fonts);
    assert_eq!(t.head().index, 9);
    assert!(t.undo());
    assert_eq!(changed(&t), LineChange::default());
}

#[test]
fn enter_does_not_divide_a_line_and_pasted_lines_become_one() {
    let (_, mut t, fonts) = typing();
    for end in ["\n", "\r\n", "\u{2028}"] {
        assert_eq!(t.insert(end, None), 0);
        assert_eq!(t.text(), "Total 100");
    }
    assert!(!t.can_undo());
    t.select_all();
    let _ = t.insert("\n", None);
    assert_eq!(t.text(), "Total 100", "the selection is still there");
    let _ = t.insert("a\r\n\nb\tc\u{0}\n", None);
    assert_eq!(t.text(), "a b c");
    assert_eq!(t.layout(&fonts).lines.len(), 1);
    // Also what an input method leaves.
    let _ = t.compose("x\ny", 3..3, None);
    t.confirm();
    t.input_method_finished();
    assert_eq!(t.text(), "a b cx y");
}

#[test]
fn enter_during_a_composition_does_not_lose_it() {
    let (_, mut t, _) = typing();
    let _ = t.compose("日", 3..3, None);
    let _ = t.insert("\n", None);
    assert_eq!(t.text(), "Total 100日");
}

#[test]
fn a_line_never_wraps() {
    let (_, mut t, fonts) = typing();
    let _ = t.insert(&" 100".repeat(500), None);
    t.set_width(10.0);
    let layout = t.layout(&fonts);
    assert_eq!(layout.lines.len(), 1);
    assert!((layout.width - 6.0 * t.text().len() as f64).abs() < 1e-6);
    assert!((t.caret(&fonts).x - layout.width).abs() < 1e-6);
}

#[test]
fn what_no_font_has_is_said_and_what_another_has_is_marked() {
    let (_, mut t, fonts) = typing();
    let _ = t.insert("€日", None);
    assert_eq!(t.missing(&fonts), ['日']);
    let substituted = t.substituted(&fonts);
    assert_eq!(substituted.len(), 1);
    assert_eq!(substituted[0], 9..12);
    // While it is composed there is room for it.
    let _ = t.compose("本", 3..3, None);
    assert_eq!(t.missing(&fonts), ['日']);
    let [stand_in] = &t.stand_ins(&fonts).cloned().collect::<Vec<_>>()[..] else {
        panic!()
    };
    assert_eq!((stand_in.text.clone(), stand_in.width), (15..18, 12.0));
    assert_eq!(stand_in.at.y, 9.0);
}

#[test]
fn a_line_is_seen_while_writing_as_when_it_is_changed() {
    let (piece, mut t, fonts) = typing();
    t.select(6, 7);
    let _ = t.insert("€2", None);
    assert!(t.restyle_line(|look| {
        look.scale = 1.5;
        look.color = Some(RED);
    }));
    let moved = Point::new(7.0, -3.0);
    let change = t.line_change(moved).unwrap();
    assert!(piece.accepts(&change));
    let width = t.layout(&fonts).width;
    let spot = piece.spot(Some(&change), Some(width)).unwrap();
    let writing = t.draw(&spot.placement, 1.0, &fonts);
    let To::Line(change) = change else { panic!() };
    let letters = t.letters().unwrap();
    let after = letters.draw(&piece, &change, &fonts);
    assert_eq!(writing.len(), after.len());
    for (one, other) in boxes(&writing).into_iter().zip(boxes(&after)) {
        assert!(near(one, other), "{one:?} {other:?}");
    }
    let line = &t.layout(&fonts).lines[0];
    assert_eq!(t.draw_line(line, &spot.placement, 1.0, &fonts), writing);
}

#[test]
fn the_look_of_a_line_changes_whole_and_is_undone_with_its_words() {
    let (piece, mut t, fonts) = typing();
    let _ = t.insert("5", None);
    for scale in [1.1, 1.2, 1.5] {
        assert!(t.restyle_line(|look| look.scale = scale));
    }
    assert_eq!(t.text_box().size, 18.0);
    assert_eq!(t.caret(&fonts).x, 90.0);
    assert!(t.restyle_line(|look| look.color = Some(RED)));
    assert_eq!(t.text_box().color, RED);
    assert!(!t.restyle_line(|look| look.scale = f64::NAN));
    assert_eq!(changed(&t).scale, 1.5);
    assert!(t.undo());
    assert_eq!(changed(&t).color, None);
    assert!(t.undo());
    assert_eq!(changed(&t).scale, 1.0);
    assert_eq!(t.text_box().size, 12.0);
    assert!(t.undo());
    assert!(!t.undo());
    assert!(t.redo() && t.redo() && t.redo() && !t.redo());
    let change = changed(&t);
    assert_eq!((change.scale, change.color), (1.5, Some(RED)));

    // The look of a text box is not that of a line, and the reverse.
    assert!(!t.restyle(|text| text.bold = true));
    assert!(!t.text_box().bold);
    let mut of_box = Typing::new(TextBox::new("a"), 90.0, WordStop::End);
    assert!(!of_box.restyle_line(|look| look.scale = 2.0));
    assert_eq!(of_box.line_change(Point::default()), None);

    // Opened again, it goes on from there.
    let letters = t.letters().unwrap().clone();
    let again = Typing::in_line(&piece, letters, Some(&change), WordStop::End).unwrap();
    assert_eq!(again.text(), "Total 1005");
    assert_eq!(changed(&again), change);
}

#[test]
fn a_line_of_several_colours_can_take_the_one_most_of_it_has() {
    let letters = Arc::new(total());
    let mut piece = with_text(&letters);
    let PieceKind::Line(line) = &mut piece.kind else {
        unreachable!()
    };
    line.color = None;
    let mut t = Typing::in_line(&piece, letters, None, WordStop::End).unwrap();
    assert_eq!(changed(&t).color, None);
    assert!(t.restyle_line(|look| look.color = Some(Color::BLACK)));
    assert_eq!(changed(&t).color, Some(Color::BLACK));
    assert!(t.can_undo());
}

/// Whatever is pasted, typed or composed, the line stays one that can be saved.
#[test]
fn what_is_not_a_letter_never_stays_in_a_line() {
    for (new, expected) in [
        ("1\t2", "1 2"),
        ("\t", " "),
        ("1\r\n2\u{2028}3", "1 2 3"),
        ("1\u{0}\u{7}2", "12"),
        ("\u{feff}12\u{61c}", "12"),
    ] {
        let (_, mut pasted, _) = typing();
        pasted.select_all();
        let _ = pasted.insert(new, None);
        assert_eq!(pasted.text(), expected, "{new:?} pasted");
        let (_, mut composed, _) = typing();
        composed.select_all();
        let _ = composed.compose(new, 0..0, None);
        composed.confirm();
        assert_eq!(composed.text(), expected, "{new:?} composed");
        for typing in [pasted, composed] {
            let change = typing.line_change(Point::default()).unwrap();
            assert!(
                !matches!(&change, To::Line(line) if line.text.as_ref().is_some_and(
                    |text| text.contains(|c: char| c.is_control())
                ))
            );
        }
    }
}

#[test]
fn a_line_without_letters_is_gone() {
    let (_, mut t, fonts) = typing();
    t.select_all();
    t.delete(Motion::Left, &fonts);
    assert_eq!(t.line_change(Point::default()), Some(To::Gone));
    let caret = t.caret(&fonts);
    assert_eq!((caret.x, caret.top, caret.bottom), (0.0, 0.0, 12.0));
    let _ = t.insert(" ", None);
    assert_eq!(t.line_change(Point::default()), Some(To::Gone));
}

#[test]
fn only_a_line_that_can_be_rewritten_is_written_in() {
    let letters = Arc::new(total());
    let piece = with_text(&letters);
    let open = |piece: &Piece| Typing::in_line(piece, letters.clone(), None, WordStop::End);
    assert!(open(&piece).is_some());
    let mut cannot = piece.clone();
    cannot.refused = vec![Refusal {
        action: Action::Retype,
        why: WhyNot::RightToLeft,
    }];
    assert!(open(&cannot).is_none());
    // The letters are those of another line.
    let mut other = piece.clone();
    let PieceKind::Line(text) = &mut other.kind else {
        unreachable!()
    };
    text.text = "Total 101".into();
    assert!(open(&other).is_none());
}

/// With the outlines of a real font, a line is the same drawing that a text box with it is.
#[test]
fn a_line_looks_like_the_same_words_in_a_text_box() {
    let fonts = Fonts::new();
    let mut text = TextBox::new("Tavolo gà, 12");
    (text.font, text.size, text.color) = (Family::Serif, 17.0, RED);
    let mut on_page = crate::object(
        1,
        Rect::new(50.0, 60.0, 300.0, 90.0),
        Content::Text(text.clone()),
    );
    on_page.placement.angle = 25.0;
    let layout = fonts.layout(&text, 250.0);
    let [row] = &layout.lines[..] else { panic!() };

    let font = text.font_id();
    let letters = row.glyphs.iter().map(|glyph| Letter {
        text: text.text[glyph.text.clone()].to_owned(),
        outline: Some(fonts.outline(font, glyph.glyph).clone()),
        width: fonts.advance(font, glyph.glyph),
    });
    let written = row.glyphs.iter().enumerate().map(|(i, glyph)| Written {
        style: 0,
        letter: i as u32,
        at: glyph.at - Point::new(0.0, row.baseline),
    });
    let written = written.collect();
    let style = Style {
        letters: letters.collect(),
        shape: Matrix::IDENTITY.after(17.0, 17.0, Point::default()),
        spacing: 0.0,
        color: RED,
        similar: font,
    };
    let letters = Letters::new(vec![style], written).unwrap();
    let to_page = on_page.placement.to_page();
    let mut piece = line(0, to_page.apply(Point::new(0.0, row.baseline)), 90.0, 25.0);
    let PieceKind::Line(line) = &mut piece.kind else {
        unreachable!()
    };
    line.text = letters.text().to_owned();

    let mut expected = Vec::new();
    for draw in draw(&on_page, &fonts) {
        let Draw::Glyphs { glyphs, .. } = draw else {
            panic!()
        };
        for glyph in glyphs {
            let outline = fonts.outline(font, glyph.glyph);
            expected.extend(
                outline
                    .transformed(glyph_to_page(to_page, 17.0, &glyph))
                    .bounds(),
            );
        }
    }
    let seen = boxes(&letters.draw(&piece, &LineChange::default(), &fonts));
    assert_eq!(seen.len(), expected.len());
    for (one, other) in seen.into_iter().zip(expected) {
        assert!(near(one, other), "{one:?} {other:?}");
    }
}

#[test]
fn new_letters_are_as_spaced_as_those_of_the_line() {
    let mut style = style("ab", 10.0);
    style.spacing = 2.0;
    let line = written(&style, "ab", 7.0);
    let letters = Letters::new(vec![style], line).unwrap();
    let fonts = Fonts::new();
    assert_eq!(
        places(&letters.rewrite("abba", &fonts)),
        [0.0, 7.0, 14.0, 21.0]
    );
    let euro = letters.rewrite("a€b", &fonts);
    let Source::Similar(glyph) = euro.letters[1].source else {
        panic!()
    };
    let width = fonts.advance(FontId::default(), glyph) * 10.0 + 2.0;
    assert!((euro.letters[2].at.x - 7.0 - width).abs() < 1e-9);
}
