use pdfapp_page::*;

fn typing(text: &str, width: f64) -> Typing {
    Typing::new(TextBox::new(text), width, WordStop::End)
}

/// Each letter by itself, as the keys come.
fn write(typing: &mut Typing, text: &str) {
    for c in text.chars() {
        assert_eq!(typing.insert(&c.to_string(), None), 0);
    }
}

#[track_caller]
fn compose(
    typing: &mut Typing,
    new: &str,
    selected: std::ops::Range<usize>,
    range: Option<std::ops::Range<usize>>,
) {
    assert_eq!(typing.compose(new, selected, range), 0);
}

fn undo_all(typing: &mut Typing) -> Vec<String> {
    let mut seen = Vec::new();
    while typing.undo() {
        seen.push(typing.text().to_owned());
    }
    seen
}

#[test]
fn a_word_is_one_step_of_undo() {
    let mut t = typing("", 300.0);
    write(&mut t, "uno due  tre\nx");
    assert_eq!(
        undo_all(&mut t),
        ["uno due  tre\n", "uno due  ", "uno ", ""]
    );
    assert!(!t.can_undo());
    while t.redo() {}
    assert_eq!(t.text(), "uno due  tre\nx");
    assert_eq!(t.selection(), 14..14);
}

#[test]
fn a_movement_or_a_paste_ends_the_step() {
    let fonts = Fonts::new();
    let mut t = typing("", 300.0);
    write(&mut t, "abc");
    t.go(Motion::Left, false, &fonts);
    t.go(Motion::Right, false, &fonts);
    write(&mut t, "d");
    assert_eq!(t.insert("incollato", None), 0);
    write(&mut t, "!");
    assert_eq!(undo_all(&mut t), ["abcdincollato", "abcd", "abc", ""]);
}

#[test]
fn deleting_letter_by_letter_is_one_step_and_the_selection_comes_back() {
    let fonts = Fonts::new();
    let mut t = typing("uno due", 300.0);
    for _ in 0..3 {
        t.delete(Motion::Left, &fonts);
    }
    t.select(0, 3);
    t.delete(Motion::Left, &fonts);
    assert_eq!(t.text(), " ");
    assert!(t.undo());
    assert_eq!((t.text(), t.selection()), ("uno ", 0..3));
    assert!(t.undo());
    assert_eq!((t.text(), t.selection()), ("uno due", 7..7));
    t.select(0, 0);
    t.delete(Motion::Right, &fonts);
    t.delete(Motion::Right, &fonts);
    assert_eq!(undo_all(&mut t), ["uno due"]);
    // Something new forgets what was undone.
    write(&mut t, "x");
    assert!(!t.redo());
}

#[test]
fn an_accent_belongs_to_the_word_however_it_is_typed() {
    let mut t = typing("", 300.0);
    write(&mut t, "perch");
    // A dead key.
    compose(&mut t, "´", 2..2, None);
    assert_eq!((t.text(), t.marked()), ("perch´", Some(5..7)));
    assert_eq!(t.insert("é", None), 0);
    assert_eq!((t.text(), t.marked()), ("perché", None));
    // The list of the accents on the Mac: the letter is already there.
    write(&mut t, " e");
    assert_eq!(t.insert("è", Some(8..9)), 0);
    write(&mut t, "!");
    assert_eq!(t.text(), "perché è!");
    assert_eq!(undo_all(&mut t), ["perché ", ""]);
}

#[test]
fn a_composition_is_one_step() {
    let mut t = typing("a b", 300.0);
    t.select(2, 3);
    compose(&mut t, "に", 0..3, None);
    assert_eq!((t.text(), t.selection()), ("a に", 2..5));
    compose(&mut t, "にほ", 6..6, None);
    compose(&mut t, "日本", 6..6, None);
    assert_eq!(t.text(), "a 日本");
    assert!(t.can_undo() && !t.can_redo());
    assert_eq!(t.insert("日本", None), 0);
    assert_eq!(undo_all(&mut t), ["a b"]);
    assert_eq!(t.selection(), 2..3);
    assert!(t.redo());
    assert_eq!(t.text(), "a 日本");
}

#[test]
fn a_composition_given_up_gives_back_nothing_but_undo_does() {
    let mut t = typing("a b", 300.0);
    t.select(2, 3);
    compose(&mut t, "x", 1..1, None);
    compose(&mut t, "", 0..0, None);
    assert_eq!((t.text(), t.marked()), ("a ", None));
    assert!(t.undo());
    assert_eq!(t.text(), "a b");
    // Without anything selected there is nothing to undo.
    t.select(3, 3);
    compose(&mut t, "x", 1..1, None);
    compose(&mut t, "", 0..0, None);
    assert!(!t.can_undo());
}

#[test]
fn every_command_confirms_the_composition_first() {
    type Command = fn(&mut Typing, &Fonts);
    let commands: [Command; 9] = [
        |t, f| t.go(Motion::Left, false, f),
        |t, f| t.press(Point::new(0.0, 0.0), 1, false, f),
        |t, _| t.select(0, 1),
        |t, _| t.select_all(),
        |t, f| t.delete(Motion::Left, f),
        |t, _| assert!(t.undo()),
        |t, _| assert!(!t.redo()),
        |t, _| assert!(t.restyle(|text| text.bold = true)),
        |t, _| t.confirm(),
    ];
    let fonts = Fonts::new();
    for command in commands {
        let mut t = typing("ab", 300.0);
        compose(&mut t, "\u{304b}", 3..3, None);
        command(&mut t, &fonts);
        t.input_method_finished();
        assert_eq!(t.marked(), None);
        assert!(t.stand_ins(&fonts).next().is_none());
        while t.undo() {}
        assert_eq!(t.text(), "ab");
    }
}

/// Of what is composed, the app draws what the fonts lack; what was already missing is still said.
#[test]
fn letters_the_fonts_lack_have_room_until_they_are_confirmed() {
    let fonts = Fonts::new();
    let mut t = typing("ab עcd", 300.0);
    let before = t.layout(&fonts).width;
    t.select(2, 2);
    compose(&mut t, "にxほん", 10..10, None);
    let found: Vec<StandIn> = t.stand_ins(&fonts).cloned().collect();
    let texts: Vec<&str> = found.iter().map(|s| &t.text()[s.text.clone()]).collect();
    assert_eq!(texts, ["に", "ほん"]);
    let size = t.text_box().size;
    assert!((found[0].width - size).abs() < 0.01);
    assert!((found[1].width - 2.0 * size).abs() < 0.01);
    // After the letters before, on the baseline, with the "x" between them.
    let line = &t.layout(&fonts).lines[0];
    let ab =
        line.glyphs[0].at.x + 2.0 * fonts.advance(FontId::default(), line.glyphs[0].glyph) * size;
    assert!((found[0].at.x - ab).abs() < 0.1, "{} {ab}", found[0].at.x);
    assert_eq!(found[0].at.y, line.baseline);
    assert!(found[1].at.x > found[0].at.x + found[0].width);
    // The caret is after them, and what follows too.
    assert!((t.caret(&fonts).x - (found[1].at.x + found[1].width)).abs() < 1e-9);
    assert!(t.layout(&fonts).width > before + 3.0 * size);
    assert_eq!(t.missing(&fonts), ['ע']);

    t.confirm();
    assert_eq!(t.missing(&fonts), ['に', 'ほ', 'ん', 'ע']);
    assert!(t.stand_ins(&fonts).next().is_none());
    assert_eq!(*t.layout(&fonts), fonts.layout(t.text_box(), 300.0));
}

#[test]
fn letters_the_fonts_lack_wrap_in_the_box() {
    let fonts = Fonts::new();
    let mut t = typing("", 30.0);
    compose(&mut t, "にほんご", 12..12, None);
    let lines = &t.layout(&fonts).lines;
    assert_eq!(lines.len(), 2);
    assert!(lines.iter().all(|line| line.stand_ins.len() == 1));
    assert!(lines[1].stand_ins[0].at.y > lines[0].bottom);
}

#[test]
fn what_is_drawn_while_writing_is_what_is_saved() {
    let fonts = Fonts::new();
    let mut text = TextBox::new("");
    text.align = Align::Center;
    let placement = Placement {
        angle: 30.0,
        ..Placement::new(Rect::new(10.0, 10.0, 110.0, 60.0))
    };
    let mut t = Typing::new(text, 100.0, WordStop::End);
    write(&mut t, "Firmato e approvato, è già ora");
    for opacity in [1.0, 0.5, 0.0] {
        let object = Object {
            id: ObjectId(1),
            page: PageKey(0),
            placement,
            opacity,
            content: Content::Text(t.text_box().clone()),
        };
        assert_eq!(t.draw(&placement, opacity, &fonts), draw(&object, &fonts));
        let mut fitted = object.clone();
        fitted.fit_height(t.layout(&fonts).height);
        let mut expected = object;
        expected.fit_text(&fonts);
        assert_eq!(fitted, expected);
    }
}

#[test]
fn words_lines_and_paragraphs() {
    let fonts = Fonts::new();
    let mut t = typing("uno due, tre quattro\n\nfine", 50.0);
    let go = |t: &mut Typing, motion| {
        t.go(motion, false, &fonts);
        t.head().index
    };
    assert_eq!(go(&mut t, Motion::WordLeft), 22);
    assert_eq!(go(&mut t, Motion::WordLeft), 13);
    assert_eq!(go(&mut t, Motion::ParagraphStart), 0);
    assert_eq!(go(&mut t, Motion::ParagraphStart), 0);
    assert_eq!(go(&mut t, Motion::WordRight), 3);
    assert_eq!(go(&mut t, Motion::WordRight), 7);
    assert_eq!(go(&mut t, Motion::ParagraphEnd), 20);
    assert_eq!(go(&mut t, Motion::ParagraphEnd), 21);
    assert_eq!(go(&mut t, Motion::ParagraphEnd), 26);
    assert_eq!(go(&mut t, Motion::ParagraphEnd), 26);
    assert_eq!(go(&mut t, Motion::ParagraphStart), 22);
    assert_eq!(go(&mut t, Motion::ParagraphStart), 21);
    go(&mut t, Motion::TextStart);
    let wrap = t.layout(&fonts).lines[0].text.end;
    assert!(wrap < 20);
    assert_eq!(go(&mut t, Motion::LineEnd), wrap);
    // The end of the first line, not the start of the second.
    assert_eq!(t.caret(&fonts).line, 0);
    assert_eq!(go(&mut t, Motion::LineStart), 0);

    let mut windows = Typing::new(TextBox::new("uno due, tre"), 300.0, WordStop::NextStart);
    windows.select(0, 0);
    let mut stops = Vec::new();
    for _ in 0..4 {
        windows.go(Motion::WordRight, false, &fonts);
        stops.push(windows.head().index);
    }
    assert_eq!(stops, [4, 9, 12, 12]);
}

#[test]
fn up_and_down_remember_the_column() {
    let fonts = Fonts::new();
    let mut t = typing("una riga lunga\nab\nuna riga lunga", 300.0);
    t.select(10, 10);
    let x = t.caret(&fonts).x;
    t.go(Motion::Down, false, &fonts);
    assert_eq!(t.head().index, 17);
    t.go(Motion::Down, false, &fonts);
    assert_eq!(t.head().index, 28);
    assert!((t.caret(&fonts).x - x).abs() < 1e-9);
    t.go(Motion::Down, true, &fonts);
    assert_eq!(t.selection(), 28..32);
    t.select(3, 3);
    t.go(Motion::Up, false, &fonts);
    assert_eq!(t.head().index, 0);
}

#[test]
fn left_and_right_go_to_the_sides_of_a_selection() {
    let fonts = Fonts::new();
    let mut t = typing("abcdef", 300.0);
    t.select(4, 1);
    assert_eq!((t.selection(), t.head().index), (1..4, 1));
    assert_eq!(t.selected_text(), "bcd");
    t.go(Motion::Right, false, &fonts);
    assert_eq!(t.selection(), 4..4);
    t.go(Motion::Left, true, &fonts);
    t.go(Motion::Left, true, &fonts);
    assert_eq!(t.selection(), 2..4);
    t.go(Motion::Left, false, &fonts);
    assert_eq!(t.selection(), 2..2);
}

#[test]
fn a_letter_goes_with_its_accents() {
    let fonts = Fonts::new();
    let mut t = typing("ne\u{303}👩‍👧", 100.0);
    t.go(Motion::Left, false, &fonts);
    assert_eq!(t.head().index, 4);
    t.delete(Motion::Left, &fonts);
    assert_eq!(t.text(), "n👩‍👧");
    t.delete(Motion::Right, &fonts);
    assert_eq!(t.text(), "n");
}

#[test]
fn deleting_by_words_and_lines() {
    let fonts = Fonts::new();
    let after = |text: &str, from: usize, motion| {
        let mut t = typing(text, 300.0);
        t.select(from, from);
        t.delete(motion, &fonts);
        assert!(t.undo() || t.text() == text);
        assert!(t.redo() || t.text() == text);
        t.text().to_owned()
    };
    assert_eq!(after("uno due tre", 7, Motion::WordLeft), "uno  tre");
    assert_eq!(after("uno due tre", 3, Motion::WordRight), "uno tre");
    assert_eq!(after("uno\ndue", 6, Motion::LineStart), "uno\ne");
    assert_eq!(after("uno\ndue", 4, Motion::LineStart), "unodue");
    assert_eq!(after("uno\ndue", 1, Motion::LineEnd), "u\ndue");
    assert_eq!(after("uno\ndue", 3, Motion::LineEnd), "unodue");
    assert_eq!(after("uno", 0, Motion::LineStart), "uno");
    assert_eq!(after("uno", 0, Motion::Left), "uno");

    // A paragraph can have many lines. At its end only what divides it from the next one goes.
    let two = "uno due tre quattro cinque sei sette otto nove dieci\ndue";
    assert_eq!(after(two, 4, Motion::ParagraphEnd), "uno \ndue");
    assert_eq!(
        after("uno\ndue\ntre", 3, Motion::ParagraphEnd),
        "unodue\ntre"
    );
    assert_eq!(after("uno\n\ntre", 4, Motion::ParagraphEnd), "uno\ntre");
    assert_eq!(after("uno", 3, Motion::ParagraphEnd), "uno");
    assert_eq!(after("uno\ndue", 6, Motion::ParagraphStart), "uno\ne");
    assert_eq!(
        after("uno\ndue\ntre", 8, Motion::ParagraphStart),
        "uno\nduetre"
    );
    assert_eq!(after("uno\n\ntre", 4, Motion::ParagraphStart), "uno\ntre");
    assert_eq!(after("uno", 0, Motion::ParagraphStart), "uno");
}

#[test]
fn clicks_and_drags() {
    let fonts = Fonts::new();
    let mut t = typing("uno due tre\nquattro cinque", 300.0);
    let place = |t: &Typing, index| {
        let caret = t.layout(&fonts).caret(TextPosition {
            index,
            at_line_end: false,
        });
        Point::new(caret.x + 0.5, (caret.top + caret.bottom) / 2.0)
    };
    let (due, tre, cinque) = (place(&t, 5), place(&t, 9), place(&t, 21));
    t.press(due, 1, false, &fonts);
    assert_eq!(t.selection(), 5..5);
    t.drag(tre, &fonts);
    assert_eq!(t.selection(), 5..9);
    t.press(cinque, 1, true, &fonts);
    assert_eq!(t.selection(), 5..21);
    // By words, the other way too, and the first word stays.
    t.press(due, 2, false, &fonts);
    assert_eq!(t.selected_text(), "due");
    t.drag(tre, &fonts);
    assert_eq!(t.selected_text(), "due tre");
    t.drag(Point::new(-10.0, due.y), &fonts);
    assert_eq!((t.selected_text(), t.head().index), ("uno due", 0));
    t.press(due, 3, false, &fonts);
    assert_eq!(t.selected_text(), "uno due tre");
    t.drag(cinque, &fonts);
    assert_eq!(t.selection(), 0..26);
    // After the end of a line, its last word.
    t.press(Point::new(299.0, due.y), 2, false, &fonts);
    assert_eq!(t.selected_text(), "tre");
    // A drag that no press started does nothing.
    t.select(1, 1);
    t.drag(cinque, &fonts);
    assert_eq!(t.selection(), 1..1);
    let mut empty = typing("", 100.0);
    for clicks in 0..5 {
        empty.press(Point::new(50.0, 90.0), clicks, false, &fonts);
        empty.drag(Point::new(f64::NAN, 0.0), &fonts);
        assert_eq!(empty.selection(), 0..0);
    }
}

#[test]
fn rectangles_of_a_part() {
    let fonts = Fonts::new();
    let t = typing("abc\n\ndef ghi", 300.0);
    let lines = &t.layout(&fonts).lines;
    let rects = t.rects(1..8, &fonts);
    assert_eq!(rects.len(), 3);
    assert!(rects[0].left > 0.0 && rects[0].right > lines[0].width);
    // The empty line is seen.
    assert!(rects[1].size().width > 1.0);
    assert_eq!(
        (rects[1].top, rects[1].bottom),
        (lines[1].top, lines[1].bottom)
    );
    assert!(rects[2].right < lines[2].width);
    assert_eq!(t.rects(5..8, &fonts), [rects[2]]);
    // Where the caret would be, also at the end of the text.
    for index in [0, 4, 12, 99] {
        let rects = t.rects(index..index, &fonts);
        assert_eq!((rects.len(), rects[0].size().width), (1, 0.0));
    }
    // A line that wraps has no end of its own.
    let wrapped = typing("uno due", 30.0);
    let rects = wrapped.rects(0..7, &fonts);
    assert_eq!(rects.len(), 2);
    assert!(rects[0].right <= 30.0);
}

#[test]
fn the_caret_stays_beside_the_box_after_many_spaces() {
    let fonts = Fonts::new();
    let t = typing(&format!("abc{}", " ".repeat(200)), 100.0);
    assert_eq!(t.caret(&fonts).x, 100.0);
}

#[test]
fn places_counted_in_utf16() {
    let t = typing("a🙂è\u{303}b", 300.0);
    assert_eq!(t.to_utf16(1..5), 1..3);
    assert_eq!(t.to_utf16(0..t.text().len()), 0..6);
    for start in 0..8 {
        for end in start..8 {
            let range = t.from_utf16(start..end);
            assert!(t.text().get(range.clone()).is_some(), "{start}..{end}");
        }
    }
    assert_eq!(t.from_utf16(1..3), 1..5);
    // In the middle of a character: from its start.
    assert_eq!(t.from_utf16(2..4), 1..7);
    assert_eq!(t.from_utf16(6..6), 10..10);
    assert_eq!(t.from_utf16(90..99), 10..10);
}

#[test]
fn whatever_the_system_says_nothing_breaks() {
    let fonts = Fonts::new();
    let mut t = typing("è🙂", 300.0);
    t.select(1, 99);
    assert_eq!(t.selection(), 0..6);
    t.select(3, 1);
    assert_eq!(t.selection(), 0..2);
    assert_eq!(t.insert("x", Some(usize::MAX - 1..usize::MAX)), 0);
    let (five, nine) = (5, 9);
    let _ = t.insert("y", Some(five..1));
    compose(&mut t, "è", 1..usize::MAX, Some(3..77));
    compose(&mut t, "ab", nine..1, Some(0..1));
    t.rects(1..usize::MAX, &fonts);
    t.word_at(usize::MAX);
    t.confirm();
    while t.undo() {}
    assert_eq!(t.text(), "è🙂");
}

#[test]
fn only_plain_text_is_pasted_and_the_rest_is_said() {
    let mut t = typing("a\r\nb\u{b}c", 300.0);
    assert_eq!(t.text(), "a\nb\nc");
    assert_eq!(t.insert("\r1\t2\u{2028}3\u{7}\0", None), 0);
    assert_eq!(t.text(), "a\nb\nc\n1\t2\n3");
    let mut small = typing("", 300.0).limited_to(5);
    assert_eq!(small.insert("abcè123", None), 3);
    assert_eq!(small.text(), "abcè");
    assert_eq!(small.insert("x", None), 1);
    assert!(small.undo());
    assert!(!small.undo());
}

#[test]
fn a_new_look_is_a_step_and_a_colour_being_chosen_only_one() {
    let mut t = typing("abc", 300.0);
    for shade in 0..50 {
        assert!(t.restyle(|text| text.color = Color(shade, 0, 0)));
    }
    assert!(t.restyle(|text| text.bold = true));
    assert!(t.restyle(|text| text.bold = false));
    assert!(!t.restyle(|text| text.size = f64::NAN));
    assert!(t.restyle(|text| text.text = "altro".into()));
    assert_eq!((t.text(), t.text_box().size), ("abc", 12.0));
    let mut seen = Vec::new();
    while t.undo() {
        seen.push((t.text_box().bold, t.text_box().color));
    }
    let last = Color(49, 0, 0);
    assert_eq!(seen, [(true, last), (false, last), (false, Color::BLACK)]);
}

#[test]
fn parts_for_a_screen_reader() {
    let fonts = Fonts::new();
    let t = typing("e\u{301} due\ntre", 300.0);
    assert_eq!(
        t.boundaries(Part::Character, &fonts),
        [0, 3, 4, 5, 6, 7, 8, 9, 10, 11]
    );
    assert_eq!(t.boundaries(Part::Word, &fonts), [0, 4, 8, 11]);
    assert_eq!(t.boundaries(Part::Line, &fonts), [0, 8, 11]);
    assert_eq!(t.boundaries(Part::Paragraph, &fonts), [0, 8, 11]);
    assert_eq!(t.boundaries(Part::All, &fonts), [0, 11]);
    assert_eq!(typing("", 9.0).boundaries(Part::Line, &fonts), [0]);
}

/// Letters, spaces, paste, compositions, movements and undo in any order: the text is always what a
/// simple program would have, everything can be undone and done again, and the caret has a place.
#[test]
fn anything_in_any_order() {
    let fonts = Fonts::new();
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut random = |most: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % most as u64) as usize
    };
    let motions = [
        Motion::Left,
        Motion::Right,
        Motion::WordLeft,
        Motion::WordRight,
        Motion::LineStart,
        Motion::LineEnd,
        Motion::Up,
        Motion::Down,
        Motion::ParagraphStart,
        Motion::ParagraphEnd,
        Motion::TextStart,
        Motion::TextEnd,
    ];
    let words = [
        "a", " ", "è", "\n", "uno due", "日本", "e\u{301}", "🙂", "\t", "",
    ];
    for _ in 0..40 {
        let mut t = typing("inizio", 60.0);
        for _ in 0..150 {
            let motion = motions[random(motions.len())];
            let word = words[random(words.len())];
            let point = Point::new(random(80) as f64 - 10.0, random(90) as f64 - 10.0);
            match random(12) {
                0..4 => {
                    let _ = t.insert(word, None);
                }
                4 => {
                    let _ = t.compose(word, random(4)..random(6), None);
                }
                5 => t.go(motion, random(2) == 0, &fonts),
                6 => t.delete(motion, &fonts),
                7 => t.press(point, 1 + random(3) as u32, random(2) == 0, &fonts),
                8 => t.drag(point, &fonts),
                9 => {
                    let _ = t.undo();
                }
                10 => {
                    let _ = t.redo();
                }
                _ => {
                    t.input_method_finished();
                    let from = random(20);
                    let _ = t.insert(word, Some(from..from + random(4)));
                }
            }
            if random(3) > 0 {
                t.input_method_finished();
            }
            let selection = t.selection();
            assert!(t.text().get(selection.clone()).is_some());
            let layout = t.layout(&fonts);
            assert!(t.caret(&fonts).line < layout.lines.len());
            assert!(!t.rects(selection, &fonts).is_empty() || t.selected_text() == "\n");
            if t.marked().is_none() {
                assert_eq!(*layout, fonts.layout(t.text_box(), 60.0));
            }
        }
        while t.redo() {}
        let text = t.text().to_owned();
        while t.undo() {}
        assert_eq!(t.text(), "inizio");
        while t.redo() {}
        assert_eq!(t.text(), text);
    }
}

/// An input method says that its composition is empty also when it has none, and Windows sends the
/// keys of a command as control characters.
#[test]
fn nothing_written_changes_nothing() {
    let mut t = typing("Contratto firmato", 300.0);
    t.select(0, 9);
    compose(&mut t, "", 0..0, None);
    for empty in ["", "\u{1}", "\u{7f}\0"] {
        assert_eq!(t.insert(empty, None), 0);
    }
    assert_eq!(t.insert("\u{1}", Some(2..4)), 0);
    assert_eq!((t.text(), t.selection()), ("Contratto firmato", 0..9));
    assert!(!t.can_undo());
    // The end of a composition with an empty text takes it away.
    compose(&mut t, "x", 1..1, None);
    assert_eq!(t.insert("", None), 0);
    assert_eq!((t.text(), t.marked()), (" firmato", None));
}

/// When a command comes during a composition the systems answer nothing, or the text again, or an
/// empty composition, or a text that is not the one shown, in any order.
#[test]
fn what_an_input_method_answers_after_a_command_is_dropped() {
    type Command = fn(&mut Typing, &Fonts);
    let commands: [Command; 7] = [
        |t, f| t.go(Motion::Left, false, f),
        |t, _| t.select_all(),
        |t, f| t.press(Point::new(0.0, 0.0), 1, false, f),
        |t, _| t.select(2, 5),
        |t, _| t.confirm(),
        |t, _| assert!(t.restyle(|text| text.bold = true)),
        |t, _| assert_eq!(t.insert("", Some(9..12)), 0),
    ];
    type Answer = fn(&mut Typing);
    let answers: [Answer; 6] = [
        |t| assert_eq!(t.compose("", 0..0, None), 0),
        |t| assert_eq!(t.insert("ni'hao", None), 0),
        |t| assert_eq!(t.insert("nihao", None), 0),
        |t| assert_eq!(t.insert("你好", Some(0..3)), 0),
        |t| assert_eq!(t.compose("你", 3..3, Some(0..3)), 0),
        |t| assert_eq!(t.insert("", Some(0..3)), 0),
    ];
    let fonts = Fonts::new();
    for command in commands {
        let mut t = typing("Contratto ", 300.0);
        compose(&mut t, "ni'hao", 6..6, None);
        assert!(!t.must_finish_input_method());
        command(&mut t, &fonts);
        assert!(t.must_finish_input_method());
        let (text, selection) = (t.text().to_owned(), t.selection());
        for one in answers {
            for other in answers {
                one(&mut t);
                other(&mut t);
                assert_eq!((t.text(), t.selection()), (&*text, selection.clone()));
            }
        }
        t.input_method_finished();
        assert!(!t.must_finish_input_method());
        t.select(0, 0);
        assert_eq!(t.insert("ni'hao", None), 0);
        assert_eq!(t.text(), format!("ni'hao{text}"));

        // One that ends its composition by itself, before the command, has nothing to be told.
        let mut t = typing("Contratto ", 300.0);
        compose(&mut t, "ni'hao", 6..6, None);
        assert_eq!(t.insert("你好", None), 0);
        command(&mut t, &fonts);
        assert!(!t.must_finish_input_method());
    }
}

/// Undo knows the text without the composition, which is still going on.
#[test]
fn a_part_deleted_after_a_composition_comes_back_where_it_was() {
    let mut t = typing("uno due tre", 200.0);
    t.select(3, 3);
    compose(&mut t, "xyz", 1..2, None);
    assert_eq!(t.insert("", Some(11..14)), 0);
    assert_eq!((t.text(), t.marked()), ("unoxyz due ", Some(3..6)));
    assert_eq!(t.selection(), 4..5);
    t.confirm();
    t.input_method_finished();
    assert_eq!(undo_all(&mut t), ["uno due ", "uno due tre"]);
    while t.redo() {}
    assert_eq!(t.text(), "unoxyz due ");

    // The same with a composition in the place of a selection, longer than it.
    let mut t = typing("uno dùe tre", 200.0);
    t.select(4, 8);
    compose(&mut t, "にほん", 9..9, None);
    assert_eq!(t.insert("", Some(13..15)), 0);
    assert_eq!(t.insert("", Some(0..1)), 0);
    assert_eq!((t.text(), t.marked()), ("no にほんre", Some(3..12)));
    assert_eq!(t.insert("日", None), 0);
    assert_eq!(undo_all(&mut t).last().unwrap(), "uno dùe tre");
    while t.redo() {}
    assert_eq!(t.text(), "no 日re");
}

#[test]
fn undo_during_a_composition_takes_only_that() {
    let mut t = typing("", 300.0);
    write(&mut t, "perch");
    compose(&mut t, "´", 2..2, None);
    assert!(t.undo());
    assert_eq!((t.text(), t.marked()), ("perch", None));
    assert!(t.must_finish_input_method());
    assert!(t.undo());
    assert_eq!(t.text(), "");
}

/// As the input methods of Vietnamese do: they delete the letters before the caret and write them
/// again.
#[test]
fn a_part_deleted_by_an_input_method() {
    let mut t = typing("", 300.0);
    write(&mut t, "a tie");
    assert_eq!(t.insert("", Some(3..5)), 0);
    assert_eq!(t.insert("iê", None), 0);
    write(&mut t, "n");
    assert_eq!(t.text(), "a tiên");
    assert_eq!(undo_all(&mut t), ["a ", ""]);
    while t.redo() {}
    assert_eq!(t.text(), "a tiên");

    // Of a word that was there already.
    let mut t = typing("tie", 300.0);
    assert_eq!(t.insert("", Some(1..3)), 0);
    assert_eq!(t.insert("iê", None), 0);
    assert_eq!(undo_all(&mut t), ["tie"]);

    // Away from the caret, which stays where it is in the text, also with a composition.
    let mut t = typing("uno due tre", 300.0);
    t.select(3, 3);
    assert_eq!(t.insert("", Some(8..11)), 0);
    assert_eq!((t.text(), t.selection()), ("uno due ", 3..3));
    compose(&mut t, "x", 1..1, None);
    assert_eq!(t.insert("", Some(0..2)), 0);
    assert_eq!(
        (t.text(), t.marked(), t.selection()),
        ("ox due ", Some(1..2), 2..2)
    );
    compose(&mut t, "yz", 2..2, None);
    assert_eq!(t.text(), "oyz due ");
    assert_eq!(undo_all(&mut t), ["o due ", "uno due ", "uno due tre"]);
}

#[test]
fn at_the_limit_no_letter_is_lost_and_none_is_cut() {
    let limited = |text: &str, most| typing(text, 300.0).limited_to(most);
    let mut t = limited("aaaa", 4);
    assert_eq!(t.insert("è", Some(3..4)), 1);
    assert_eq!((t.text(), t.can_undo()), ("aaaa", false));
    t.select(1, 3);
    assert_eq!(t.insert("日本", None), 2);
    assert_eq!((t.text(), t.selection()), ("aaaa", 1..3));
    assert_eq!(t.compose("日", 3..3, None), 1);
    assert_eq!((t.text(), t.selection(), t.marked()), ("aaaa", 1..3, None));

    let mut t = limited("aaaa", 8);
    assert_eq!(t.compose("にほん", 9..9, None), 2);
    assert_eq!((t.text(), t.marked()), ("aaaaに", Some(4..7)));

    let mut t = limited("", 5);
    assert_eq!(t.insert("a🇮🇹", None), 2);
    assert_eq!(t.text(), "a");
    let mut t = limited("", 12);
    assert_eq!(t.insert("a👩‍👧‍👦b", None), 6);
    assert_eq!(t.text(), "a");
}

/// Around one picture, or one square, there is room for one.
#[test]
fn room_for_what_is_drawn_as_one() {
    let fonts = Fonts::new();
    for one in ["👍🏽", "🇮🇹", "👩‍👧‍👦", "\u{1112}\u{1161}\u{11ab}", "한", "に"]
    {
        let mut t = typing("", 300.0);
        compose(&mut t, one, one.len()..one.len(), None);
        let found: Vec<StandIn> = t.stand_ins(&fonts).cloned().collect();
        assert_eq!(found.len(), 1, "{one}");
        assert_eq!(found[0].text, 0..one.len());
        assert!(
            (found[0].width - 12.0).abs() < 0.01,
            "{one} {}",
            found[0].width
        );
        assert_eq!(t.caret(&fonts).x, found[0].width);
    }
}

#[test]
fn a_double_click_stays_on_the_line_clicked() {
    let fonts = Fonts::new();
    let mut t = typing("uno due tre quattro cinque", 60.0);
    let lines = t.layout(&fonts).lines.clone();
    let texts: Vec<&str> = lines.iter().map(|l| &t.text()[l.text.clone()]).collect();
    assert_eq!(texts, ["uno due ", "tre quattro ", "cinque"]);
    for (line, last) in lines.iter().zip(["due", "quattro", "cinque"]) {
        for x in [line.width + 6.0, 59.0, 500.0] {
            t.press(Point::new(x, line.baseline - 3.0), 2, false, &fonts);
            assert_eq!(t.selected_text(), last, "{x}");
        }
        t.press(Point::new(-9.0, line.baseline - 3.0), 2, false, &fonts);
        assert_eq!(t.selection().start, line.text.start);
    }
    // Dragging by words out of the right side too.
    t.press(Point::new(5.0, lines[0].baseline - 3.0), 2, false, &fonts);
    t.drag(Point::new(70.0, lines[0].baseline - 3.0), &fonts);
    assert_eq!(t.selected_text(), "uno due");
    // Shift and a click go on by words, and the first one stays.
    t.press(Point::new(25.0, lines[1].baseline - 3.0), 2, false, &fonts);
    assert_eq!(t.selected_text(), "quattro");
    t.press(Point::new(2.0, lines[0].baseline - 3.0), 1, true, &fonts);
    assert_eq!(t.selected_text(), "uno due tre quattro");
}

#[test]
fn between_two_lines_far_apart_a_double_click_takes_the_word_above() {
    let fonts = Fonts::new();
    let mut text = TextBox::new("uno due\nxx");
    text.line_spacing = 2.0;
    let mut t = Typing::new(text, 300.0, WordStop::End);
    let end = t.rects(0..3, &fonts)[0];
    t.press(
        Point::new(end.right - 0.5, end.bottom + 1.0),
        2,
        false,
        &fonts,
    );
    assert_eq!(t.selected_text(), "uno");
}

#[test]
fn up_and_down_through_lines_of_every_distance() {
    let fonts = Fonts::new();
    for spacing in [0.1, 0.5, 0.75, 1.0, 3.0] {
        let mut text = TextBox::new("aaaa\nbbbb\ncccc\ndddd\neeee");
        text.line_spacing = spacing;
        let mut t = Typing::new(text, 300.0, WordStop::End);
        t.select(2, 2);
        for line in 1..5 {
            t.go(Motion::Down, false, &fonts);
            assert_eq!((t.caret(&fonts).line, t.head().index), (line, line * 5 + 2));
        }
        for line in (0..4).rev() {
            t.go(Motion::Up, false, &fonts);
            assert_eq!((t.caret(&fonts).line, t.head().index), (line, line * 5 + 2));
        }
    }
}

/// By the rules of Unicode. The fields of the Mac do the same, also in Italian.
#[test]
fn an_apostrophe_is_inside_a_word() {
    let fonts = Fonts::new();
    for word in [
        "l'uomo",
        "dell'arte",
        "dell’arte",
        "perché",
        "perche\u{301}",
        "3,14",
        "mario.rossi",
    ] {
        let t = typing(&format!("a {word} b"), 300.0);
        for (at, _) in word.char_indices() {
            assert_eq!(&t.text()[t.word_at(2 + at)], word);
        }
    }
    // From inside one, the movement does not stop in it.
    for (stop, end) in [(WordStop::End, 6), (WordStop::NextStart, 7)] {
        for from in [0, 1, 2, 4] {
            let mut t = Typing::new(TextBox::new("l'uomo tre"), 300.0, stop);
            t.select(from, from);
            t.go(Motion::WordRight, false, &fonts);
            assert_eq!(t.head().index, end, "from {from}");
        }
    }
}

#[test]
fn places_counted_in_characters_and_in_a_text_not_written_yet() {
    let text = "a🙂è\u{303}b";
    assert_eq!(Counted::Characters.from_bytes(text, 1..5), 1..2);
    assert_eq!(Counted::Characters.to_bytes(text, 1..3), 1..7);
    assert_eq!(Counted::Utf16.to_bytes(text, 1..3), 1..5);
    assert_eq!(Counted::Utf16.from_bytes(text, 3..usize::MAX), 1..6);
    assert_eq!(Counted::Characters.to_bytes("", 0..usize::MAX), 0..0);
}

#[test]
fn the_accent_of_a_letter_that_is_not_written_goes_with_it() {
    let fonts = Fonts::new();
    let layout = fonts.layout(&TextBox::new("aש\u{5b8}\u{301}b"), 300.0);
    assert_eq!(layout.lines[0].glyphs.len(), 2);
    let mut t = typing("aש\u{5b8}\u{301}b", 300.0);
    for x in 0..40 {
        t.press(Point::new(f64::from(x) / 2.0, 5.0), 1, false, &fonts);
        assert!([0, 1, 7, 8].contains(&t.head().index));
    }
}
