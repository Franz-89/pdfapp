use pdfapp_page::*;

fn layout(fonts: &Fonts, text: &str, width: f64) -> TextLayout {
    fonts.layout(&TextBox::new(text), width)
}

/// The text of each line.
fn lines(text: &str, width: f64) -> Vec<String> {
    let found = layout(&Fonts::new(), text, width);
    let lines = found.lines.iter();
    lines
        .map(|line| text[line.text.clone()].to_owned())
        .collect()
}

fn width_of(text: &str) -> f64 {
    layout(&Fonts::new(), text, f64::INFINITY).width
}

#[test]
fn words_wrap_and_the_spaces_stay_at_the_end() {
    assert_eq!(
        lines("the quick  brown fox", width_of("brown fox")),
        ["the quick  ", "brown fox"]
    );
    // Exactly as wide as the text: no surprise from rounding.
    for text in ["the quick brown", "WAVE To. AVA", "ii"] {
        assert_eq!(lines(text, width_of(text)), [text]);
        assert_eq!(lines(&format!("{text}     "), width_of(text)).len(), 1);
    }
}

#[test]
fn the_ends_of_line_of_every_system_count_once() {
    assert_eq!(
        lines("a\nb\r\nc\rd\u{2028}e\u{b}f", 100.0),
        ["a", "b", "c", "d", "e", "f"]
    );
    assert_eq!(lines("", 100.0), [""]);
    assert_eq!(lines("a\n", 100.0), ["a", ""]);
    assert_eq!(lines("\n\na\n\n", 100.0), ["", "", "a", "", ""]);
}

#[test]
fn a_word_longer_than_the_box_is_divided_between_letters() {
    let word = "Donaudampfschifffahrtsgesellschaft";
    let found = lines(&format!("a {word} b"), 60.0);
    assert!(found.len() > 3, "{found:?}");
    assert_eq!(found.concat(), format!("a {word} b"));
    assert_eq!(found[0], "a ");
    // One letter for each line when not even one fits.
    assert_eq!(lines("abc", 0.01), ["a", "b", "c"]);
    // Never between a letter and its accents.
    let accents = "x\u{30c}\u{323}x\u{30c}\u{323}";
    assert_eq!(lines(accents, 0.01), ["x\u{30c}\u{323}", "x\u{30c}\u{323}"]);
}

#[test]
fn a_line_ends_after_a_hyphen_but_not_inside_a_number_or_at_a_hard_space() {
    let narrow = width_of("well-kn");
    assert_eq!(lines("well-known", narrow), ["well-", "known"]);
    assert_eq!(
        lines("a 2024-12-31", width_of("a 2024-12-3")),
        ["a ", "2024-12-31"]
    );
    assert_eq!(lines("x -5", width_of("x -")), ["x ", "-5"]);
    assert_eq!(
        lines("a 5\u{a0}km", width_of("a 5\u{a0}k")),
        ["a ", "5\u{a0}km"]
    );
    assert_eq!(lines("ab\u{200b}cd", width_of("abc")), ["ab\u{200b}", "cd"]);
}

#[test]
fn lines_are_aligned_without_the_spaces_at_their_end() {
    let fonts = Fonts::new();
    let aligned = |align, text: &str| {
        let text = TextBox {
            align,
            ..TextBox::new(text)
        };
        let found = fonts.layout(&text, 200.0);
        (found.lines[0].left, found.lines[0].width)
    };
    let (left, width) = aligned(Align::Left, "abc   ");
    assert_eq!(left, 0.0);
    assert_eq!(width, width_of("abc"));
    assert_eq!(aligned(Align::Right, "abc   ").0, 200.0 - width);
    assert_eq!(aligned(Align::Center, "abc").0, (200.0 - width) / 2.0);
    // Without a width, the widest line is the box.
    let text = TextBox {
        align: Align::Right,
        ..TextBox::new("a\nabc")
    };
    let free = fonts.layout(&text, f64::INFINITY);
    assert_eq!(free.lines[1].left, 0.0);
    assert!(free.lines[0].left > 0.0);
}

#[test]
fn an_accent_is_the_same_in_both_forms() {
    let fonts = Fonts::new();
    for font in FontId::ALL {
        for (one, two) in [
            ("è", "e\u{300}"),
            ("Ñ", "N\u{303}"),
            ("й", "и\u{306}"),
            ("ώ", "ω\u{301}"),
        ] {
            let glyphs = |text: &str| {
                let text = TextBox {
                    font: font.family,
                    bold: font.bold,
                    italic: font.italic,
                    ..TextBox::new(text)
                };
                let layout = fonts.layout(&text, 100.0);
                assert_eq!(layout.missing, []);
                let glyphs = layout.lines[0].glyphs.clone();
                glyphs
                    .into_iter()
                    .map(|g| (g.glyph, g.at))
                    .collect::<Vec<_>>()
            };
            assert_eq!(glyphs(one), glyphs(two), "{font:?} {one}");
            assert_eq!(glyphs(one).len(), 1);
        }
    }
}

#[test]
fn letters_are_kerned() {
    assert!(width_of("AV") < width_of("A") + width_of("V") - 0.5);
    assert!(width_of("ГА") < width_of("Г") + width_of("А") - 0.5);
    // Also in a text that mixes scripts.
    let mixed = width_of("AVГА");
    assert!((mixed - width_of("AV") - width_of("ГА")).abs() < 1e-9);
}

#[test]
fn every_glyph_says_which_text_it_stands_for() {
    let text = "Città x\u{30c}y\tfine\u{200b} e\u{323}\u{301}";
    let found = layout(&Fonts::new(), text, 500.0);
    let said: String = found.lines[0]
        .glyphs
        .iter()
        .map(|glyph| &text[glyph.text.clone()])
        .collect();
    assert_eq!(said, text);
}

#[test]
fn what_cannot_be_written_is_listed_and_leaves_nothing() {
    let fonts = Fonts::new();
    let sans = FontId::default();
    let text = "a日本 b🙂日\u{5e9}\u{5dc}c\u{7}d\u{639}";
    let expected = ['日', '本', '🙂', '\u{5e9}', '\u{5dc}', '\u{7}', '\u{639}'];
    assert_eq!(fonts.missing(sans, text), expected);
    let found = layout(&fonts, text, 500.0);
    assert_eq!(found.missing, expected);
    // Only what the font has is drawn, and never its empty box.
    let glyphs = &found.lines[0].glyphs;
    let said: String = glyphs.iter().map(|g| &text[g.text.clone()]).collect();
    assert_eq!(said, "a bcd");
    assert!(glyphs.iter().all(|glyph| glyph.glyph != 0));

    let fine = "Perché €5 – “ok” Łódź Ελλάδα Привет ½ ﬁ\ta\r\nb\u{ad}c\u{feff}\u{200e}";
    for font in FontId::ALL {
        assert_eq!(fonts.missing(font, fine), [], "{font:?}");
    }
    // The letter is there and only its strange accent is not.
    assert_eq!(fonts.missing(sans, "a\u{20dd}"), ['\u{20dd}']);
}

#[test]
fn a_tab_reaches_the_next_stop() {
    let fonts = Fonts::new();
    let x_of_b = |text: &str| {
        let found = layout(&fonts, text, 500.0);
        let last = found.lines[0].glyphs.last().unwrap();
        last.at.x
    };
    let stop = x_of_b("\tb");
    assert!(stop > 20.0);
    assert!((x_of_b("a\tb") - stop).abs() < 1e-9);
    assert!((x_of_b("aaaaaa\tb") - 2.0 * stop).abs() < 1e-9);
}

#[test]
fn the_caret_and_the_pointer_agree() {
    let fonts = Fonts::new();
    let text = "Perche\u{301} no?  Una riga\tpiù lunga\n\nfine Donaudampfschifffahrt";
    for (align, width) in [
        (Align::Left, 90.0),
        (Align::Center, 70.0),
        (Align::Right, 40.0),
    ] {
        let text = TextBox {
            align,
            ..TextBox::new(text)
        };
        let found = fonts.layout(&text, width);
        for (n, line) in found.lines.iter().enumerate() {
            let start = TextPosition {
                index: line.text.start,
                at_line_end: false,
            };
            assert_eq!(found.caret(start).line, n);
            assert!((found.caret(start).x - line.left).abs() < 1e-9);
            let end = TextPosition {
                index: line.text.end,
                at_line_end: true,
            };
            assert_eq!(found.caret(end).line, n);
        }
        for (index, _) in text.text.char_indices() {
            for at_line_end in [false, true] {
                let caret = found.caret(TextPosition { index, at_line_end });
                let middle = Point::new(caret.x, (caret.top + caret.bottom) / 2.0);
                let back = found.caret(found.position(middle));
                assert_eq!(back, caret, "{index} {align:?}");
            }
        }
    }
}

#[test]
fn the_character_under_the_pointer_has_its_accents() {
    let found = layout(&Fonts::new(), "ae\u{301}x\u{30c}b", 500.0);
    let y = found.lines[0].baseline - 3.0;
    let at = |x: f64| found.character(Point::new(x, y));
    let a = width_of("a");
    assert_eq!(at(0.1), Some(0..1));
    assert_eq!(at(a + 0.1), Some(1..4));
    assert_eq!(at(a + width_of("é") + 0.1), Some(4..7));
    assert_eq!(at(-1.0), None);
    assert_eq!(at(400.0), None);
    assert_eq!(found.character(Point::new(1.0, 100.0)), None);
}

#[test]
fn a_box_takes_the_height_of_its_text_and_its_top_stays() {
    let fonts = Fonts::new();
    for angle in [0.0, 90.0, 33.0] {
        let place = Rect::new(100.0, 100.0, 180.0, 110.0);
        let text = TextBox::new("some words that need more than one line");
        let mut object = crate::object(1, place, Content::Text(text));
        object.placement.angle = angle;
        let top_left = object.placement.corners().0[0];
        object.fit_text(&fonts);
        assert!(object.placement.size.height > 30.0);
        let now = object.placement.corners().0[0];
        assert!((now.x - top_left.x).hypot(now.y - top_left.y) < 1e-9);
    }
}

/// The widths of Arial, which every PDF reader knows: a text set with one is as long as with the
/// other.
#[test]
fn the_widths_are_those_of_arial() {
    let fonts = Fonts::new();
    let sans = FontId::default();
    for (letter, width) in [('a', 0.556), ('W', 0.944), ('i', 0.222), (' ', 0.278)] {
        let text = letter.to_string();
        let glyph = layout(&fonts, &text, 100.0).lines[0].glyphs[0].glyph;
        assert!((fonts.advance(sans, glyph) - width).abs() < 0.001);
    }
}
