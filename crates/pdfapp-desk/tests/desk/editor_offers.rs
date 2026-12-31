//! What the apps show around the pages: tools, menus, the panel. The same on every system.

use std::collections::HashSet;
use std::time::Duration;

use pdfapp_core::{Lang, ToolId, texts};
use pdfapp_desk::Changes;
use pdfapp_desk::editor::*;
use pdfapp_page::{
    Color, Content, Draw, Family, ObjectId, PageKey, Point, Quad, Rect, draw, drawn_bounds,
};

use crate::bench::*;
use crate::editor::*;

fn items(entries: &[Entry]) -> Vec<&Item> {
    let items = entries.iter().filter_map(|entry| match entry {
        Entry::Item(item) => Some(item),
        Entry::Line => None,
    });
    items.collect()
}

fn enabled(entries: &[Entry]) -> Vec<String> {
    let items = items(entries).into_iter().filter(|item| item.is_enabled);
    items.map(|item| item.label.clone()).collect()
}

fn field(bench: &Bench, wanted: Property) -> Option<Control> {
    let fields = bench.editor().panel().fields.into_iter();
    let mut found = fields.filter(|field| field.property == wanted);
    found.next().map(|field| field.control)
}

fn number(bench: &Bench, wanted: Property) -> Number {
    match field(bench, wanted) {
        Some(Control::Number(number)) => number,
        other => panic!("{other:?}"),
    }
}

/// A key without a text would stop the app of whoever meets it first.
#[test]
fn everything_shown_has_its_words_in_every_language() {
    let mut bench = open(3);
    for tool in Tool::ALL {
        bench.tool(tool);
        let panel = bench.editor().panel();
        assert!(
            !panel.title.is_empty() && !panel.notes.is_empty(),
            "{tool:?}"
        );
        assert!(panel.fields.iter().all(|field| !field.label.is_empty()));
        for command in [Command::Insert, Command::Escape] {
            bench.run(command);
        }
        bench.edit(|editor| editor.open_menu(None));
    }
    let editor = bench.editor();
    let tools = editor.tools();
    let all: Vec<Tool> = tools
        .iter()
        .flat_map(|group| group.tools.iter().map(|item| item.tool))
        .collect();
    assert_eq!(all, Tool::ALL);
    let menus = editor.menus();
    let labels: Vec<&str> = menus.iter().map(|menu| &*menu.label).collect();
    assert_eq!(labels, ["Edit", "Arrange", "View"]);
    for menu in &menus {
        assert!(
            items(&menu.entries)
                .iter()
                .all(|item| !item.label.is_empty())
        );
    }
    assert_eq!(items(&editor.zoom_menu()).len(), 12);
    assert_eq!(editor.page_words(), "Page 1 of 3");
    let words = editor.signing_words();
    assert!(!words.clear.is_empty() && !words.note.is_empty());
    for command in [
        Command::Next,
        Command::Previous,
        Command::NewSignature,
        Command::ForgetSignature,
        Command::Nudge(1.0, 0.0),
        Command::Grow(1.0, 0.0),
        Command::Turn(1.0),
        Command::Zoom(1.5),
        Command::Insert,
    ] {
        assert!(!editor.item(command).label.is_empty());
    }
    assert!(!texts::get(Lang::It, "app.editor.pages").is_empty());
}

#[test]
fn what_can_be_done_now() {
    let mut bench = open(1);
    let edit = |bench: &Bench| enabled(&bench.editor().menus()[0].entries);
    assert_eq!(edit(&bench), ["Paste"]);
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    let all = [
        "Undo: add",
        "Cut",
        "Copy",
        "Paste",
        "Duplicate",
        "Delete",
        "Select All",
    ];
    let same = |found: Vec<String>, wanted: &[&str]| {
        let lower = |words: &[String]| {
            words
                .iter()
                .map(|one| one.to_lowercase())
                .collect::<Vec<_>>()
        };
        let wanted: Vec<String> = wanted.iter().map(|one| one.to_lowercase()).collect();
        assert_eq!(lower(&found), wanted);
    };
    same(edit(&bench), &all);
    bench.write(300.0, 300.0, "uno");
    same(
        edit(&bench),
        &["Undo: write", "Paste", "Select All", "Bold", "Italic"],
    );
    bench.run(Command::SelectAll);
    same(
        edit(&bench),
        &[
            "Undo: write",
            "Cut",
            "Copy",
            "Paste",
            "Delete",
            "Select All",
            "Bold",
            "Italic",
        ],
    );
    // The clipboard is of the app.
    assert_eq!(bench.edit(|editor| editor.run(Command::Copy)), Answer::Copy);
    assert_eq!(bench.edit(|editor| editor.run(Command::Cut)), Answer::Cut);
    bench.edit(|editor| editor.go(pdfapp_page::Motion::Left, false));
    assert_eq!(
        bench.edit(|editor| editor.run(Command::Copy)),
        Answer::Ignored
    );
    assert_eq!(
        bench.edit(|editor| editor.run(Command::Paste)),
        Answer::Paste
    );
    bench.run(Command::Bold);
    assert_eq!(bench.editor().item(Command::Bold).is_checked, Some(true));
}

#[test]
fn the_right_button_selects_what_is_under_it() {
    let mut bench = open(1);
    let one = bench.rectangle((100.0, 100.0), (200.0, 150.0));
    let two = bench.rectangle((300.0, 100.0), (400.0, 150.0));
    let at = bench.at(150.0, 125.0);
    let menu = bench.edit(|editor| editor.open_menu(Some(at)));
    assert_eq!((menu.at, bench.editor().selected()), (at, &[one][..]));
    assert!(enabled(&menu.entries).contains(&"Duplicate".to_owned()));
    // Those selected already stay.
    bench.run(Command::SelectAll);
    bench.edit(|editor| editor.open_menu(Some(at)));
    assert_eq!(bench.editor().selected(), [one, two]);
    // Where there is nothing.
    let nothing = bench.at(300.0, 500.0);
    let menu = bench.edit(|editor| editor.open_menu(Some(nothing)));
    assert!(bench.editor().selected().is_empty());
    assert_eq!(items(&menu.entries)[0].command, Command::Paste);
    // While writing the text stays as it is, and its selection too.
    bench.write(100.0, 300.0, "ciao");
    bench.run(Command::SelectAll);
    let inside = bench.at(110.0, 300.0);
    let menu = bench.edit(|editor| editor.open_menu(Some(inside)));
    assert!(bench.editor().is_writing());
    assert_eq!(bench.editor().typing().unwrap().selected_text(), "ciao");
    assert_eq!(items(&menu.entries)[0].command, Command::Cut);
    // With the key it goes beside the caret.
    let menu = bench.edit(|editor| editor.open_menu(None));
    let (near, at) = (bench.at(100.0, 300.0), menu.at);
    assert!(
        (at.x - near.x).abs() < 40.0 && (at.y - near.y).abs() < 20.0,
        "{at:?}"
    );
}

#[test]
fn the_panel_has_the_fields_of_what_is_selected() {
    let mut bench = open(1);
    let fields = |bench: &Bench| {
        let fields = bench.editor().panel().fields.into_iter();
        fields
            .map(|field| field.property)
            .collect::<Vec<Property>>()
    };
    assert!(fields(&bench).is_empty());
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    let of_shape = [
        Property::Border,
        Property::Fill,
        Property::Width,
        Property::Opacity,
    ];
    assert_eq!(fields(&bench), of_shape);
    let panel = bench.editor().panel();
    assert_eq!(panel.title, "Rectangle");
    let buttons: Vec<Command> = panel.buttons.iter().map(|item| item.command).collect();
    assert_eq!(buttons, [Command::Duplicate, Command::Delete]);
    let Some(Control::Color { value, choices }) = field(&bench, Property::Fill) else {
        panic!()
    };
    assert_eq!(value, Shared::Same(Some(Color::BLACK)));
    assert_eq!((choices[0].color, &*choices[0].label), (None, "None"));
    assert_eq!(choices.iter().filter(|one| one.is_chosen).count(), 1);

    bench.write(100.0, 300.0, "uno");
    let of_text = [
        Property::Font,
        Property::TextSize,
        Property::Bold,
        Property::Italic,
        Property::Align,
        Property::LineSpacing,
        Property::Color,
        Property::Opacity,
    ];
    assert_eq!(fields(&bench), of_text);
    let Some(Control::Choices(fonts)) = field(&bench, Property::Font) else {
        panic!()
    };
    assert_eq!(fonts[0].change, Change::Font(Family::Sans));
    assert!(fonts[0].is_chosen && !fonts[1].is_chosen);
    let press = Control::Switch {
        is_on: Some(false),
        press: Change::Bold(true),
    };
    assert_eq!(field(&bench, Property::Bold), Some(press));
    bench.run(Command::Bold);
    bench.run(Command::Escape);

    // Many: without one value there is none.
    bench.write(100.0, 400.0, "due");
    bench.run(Command::Bold);
    bench.edit(|editor| editor.change(Change::TextSize(20.0)));
    bench.run(Command::Escape);
    bench.run(Command::SelectAll);
    assert_eq!(bench.editor().panel().title, "3 objects");
    let press = Control::Switch {
        is_on: None,
        press: Change::Bold(true),
    };
    assert_eq!(field(&bench, Property::Bold), Some(press));
    let size = number(&bench, Property::TextSize);
    assert_eq!((size.value, &*size.words), (None, ""));
    // The colours under words are light.
    bench.run(Command::Escape);
    bench.tool(Tool::Highlight);
    let Some(Control::Color { choices, .. }) = field(&bench, Property::Color) else {
        panic!()
    };
    assert_eq!(choices.len(), 5);
}

#[test]
fn numbers_are_typed_and_stay_within_their_limits() {
    let mut bench = open(1);
    bench.write(100.0, 100.0, "uno");
    let size = number(&bench, Property::TextSize);
    assert_eq!(
        (size.value, &*size.words, size.step),
        (Some(12.0), "12 pt", 1.0)
    );
    assert!(
        size.usual
            .iter()
            .all(|usual| (size.least..=size.most).contains(usual))
    );
    assert_eq!(size.usual_words.len(), size.usual.len());
    assert_eq!(size.usual_words[4], "12 pt");
    let opacity = number(&bench, Property::Opacity);
    assert_eq!(opacity.usual_words, ["25%", "50%", "75%", "100%"]);
    // What is chosen in the list is read as it is typed.
    for (words, usual) in size.usual_words.iter().zip(&size.usual) {
        let change = bench.editor().typed_number(Property::TextSize, words);
        assert_eq!(change, Some(Change::TextSize(*usual)));
    }
    for (property, typed, expected) in [
        (Property::TextSize, "20", "20 pt"),
        (Property::TextSize, " 10,5 pt", "10.5 pt"),
        (Property::TextSize, "0", "1 pt"),
        (Property::TextSize, "20000", "500 pt"),
        (Property::Opacity, "50%", "50%"),
        (Property::Opacity, "0", "5%"),
        (Property::LineSpacing, "1.5", "1.5"),
    ] {
        let change = bench.editor().typed_number(property, typed).unwrap();
        bench.edit(|editor| editor.change(change));
        assert_eq!(number(&bench, property).words, expected, "{typed}");
    }
    for typed in ["", "abc", "inf", "NaN", "1 2"] {
        let found = bench.editor().typed_number(Property::TextSize, typed);
        assert_eq!(found, None, "{typed}");
    }
    assert_eq!(bench.editor().typed_number(Property::Bold, "1"), None);
}

#[test]
fn the_zoom_stops_at_the_usual_ones() {
    let mut bench = open(12);
    bench.run(Command::ZoomIn);
    assert_eq!(bench.editor().zoom_words(), "110%");
    bench.run(Command::ZoomOut);
    bench.run(Command::ZoomOut);
    assert_eq!(bench.editor().zoom_words(), "90%");
    bench.run(Command::Zoom(4.0));
    assert!(bench.editor().item(Command::Zoom(4.0)).is_checked == Some(true));
    for _ in 0..30 {
        bench.run(Command::ZoomIn);
    }
    assert_eq!(bench.editor().zoom_words(), "800%");
    assert!(!bench.editor().can(Command::ZoomIn));
    // A page by its number, and only one that is there.
    assert!(bench.edit(|editor| editor.go_to_typed(" 12 ")));
    assert_eq!(bench.editor().page_words(), "Page 12 of 12");
    for wrong in ["0", "13", "", "x", "-1"] {
        assert!(!bench.edit(|editor| editor.go_to_typed(wrong)), "{wrong}");
    }
}

/// The characters of the row of the digits without Shift: é is where 2 is on a French keyboard, and + is
/// where 1 is on a Czech one.
#[test]
fn the_place_of_a_key_counts_only_when_its_character_says_nothing() {
    let mut bench = open(2);
    let zoom = |bench: &Bench| bench.editor().view().zoom();
    let press = |bench: &mut Bench, character, digit| {
        bench.edit(|editor| editor.key_at(character, digit, PRIMARY))
    };
    bench.edit(|editor| editor.zoom_to(1.0, Point::new(10.0, 10.0)));
    assert_eq!(press(&mut bench, '-', 6), Answer::Done);
    assert!(zoom(&bench) < 1.0);
    assert_eq!(press(&mut bench, '\u{e0}', 0), Answer::Done);
    assert_eq!(zoom(&bench), 1.0);
    assert_eq!(press(&mut bench, '+', 1), Answer::Done);
    let larger = zoom(&bench);
    assert!(larger > 1.0);
    // No larger than this: it is still not a 1, which would fit the page.
    bench.edit(|editor| editor.zoom_to(8.0, Point::new(10.0, 10.0)));
    let largest = zoom(&bench);
    press(&mut bench, '+', 1);
    assert_eq!(zoom(&bench), largest);
    assert_eq!(press(&mut bench, '\u{e9}', 7), Answer::Ignored);
}

#[test]
fn with_nothing_selected_the_keys_and_the_wheel_scroll() {
    let mut bench = open(5);
    let y = |bench: &Bench| bench.editor().view().scroll().y;
    let start = y(&bench);
    for (key, held, by) in [
        (Key::Down, NONE, 40.0),
        (Key::Up, NONE, -40.0),
        (Key::Character(' '), NONE, 720.0),
        (Key::Character(' '), SHIFT, -720.0),
    ] {
        let before = y(&bench);
        assert_eq!(bench.edit(|editor| editor.key(key, held)), Answer::Done);
        assert!((y(&bench) - before - by).abs() < 1e-6, "{key:?}");
    }
    let at = Point::new(500.0, 400.0);
    bench.edit(|editor| editor.wheel(0.0, 60.0, at, NONE));
    assert!((y(&bench) - start - 60.0).abs() < 1e-6);
    bench.edit(|editor| editor.wheel(0.0, -60.0, at, PRIMARY));
    assert!((bench.editor().view().zoom() - 1.105).abs() < 0.001);
}

#[test]
fn another_signature_takes_the_place_of_the_one_there_is() {
    let mut bench = open(1);
    bench.edit(|editor| editor.sign_with(a_signature(), true));
    bench.said();
    let buttons = |bench: &Bench| {
        let buttons = bench.editor().panel().buttons.into_iter();
        buttons.map(|item| item.command).collect::<Vec<Command>>()
    };
    bench.tool(Tool::Signature);
    assert!(bench.said().is_empty(), "a click puts the one there is");
    assert!(buttons(&bench).ends_with(&[Command::NewSignature, Command::ForgetSignature]));
    bench.run(Command::NewSignature);
    assert_eq!(bench.said(), [Event::MakeSignature]);
    bench.edit(|editor| editor.sign_with(a_signature(), false));
    assert_eq!(bench.added().len(), 2);
    bench.run(Command::ForgetSignature);
    assert!(!bench.editor().has_signature());
}

#[test]
fn a_program_in_another_language_gets_things_by_their_numbers() {
    let mut bench = open(1);
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    let frame = bench.editor().frame();
    for mark in &frame.pages[0].marks {
        match mark {
            Mark::Piece(piece) => {
                assert_eq!(
                    frame.picture(piece.picture.id).unwrap().id,
                    piece.picture.id
                );
            }
            Mark::Object { look, .. } => assert_eq!(frame.look(look.id), Some(look)),
            _ => panic!(),
        }
    }
    assert!(frame.picture(u64::MAX).is_none() && frame.look(0).is_none());
}

/// Two quick taps are a zoom only where they cannot mean anything else.
#[test]
fn a_double_tap_zooms_only_where_there_is_nothing() {
    let mut bench = open(2);
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    bench.write(100.0, 300.0, "ciao");
    let zoom = |bench: &Bench| bench.editor().view().zoom();
    let (nothing, object, text) = (
        bench.at(400.0, 500.0),
        bench.at(150.0, 125.0),
        bench.at(110.0, 300.0),
    );
    let tap = |bench: &mut Bench, at| bench.edit(|editor| editor.double_tap(at));
    // While writing, wherever it is.
    for at in [nothing, object, text] {
        assert!(!tap(&mut bench, at));
    }
    assert!(bench.editor().is_writing());
    bench.run(Command::Escape);
    bench.run(Command::Escape);
    // On what was added, selected or not, and on a handle of it.
    for at in [object, text] {
        assert!(!tap(&mut bench, at));
    }
    bench.click(150.0, 125.0);
    let corner = bench.at(200.0, 150.0);
    assert!(!tap(&mut bench, corner));
    // With every tool that makes something.
    for tool in Tool::ALL {
        bench.tool(tool);
        if bench.editor().tool() != Tool::Select {
            assert!(!tap(&mut bench, nothing), "{tool:?}");
        }
    }
    bench.tool(Tool::Select);
    // In the middle of a press.
    let press = bench.pointer(400.0, 500.0, NONE, 1);
    bench.edit(|editor| editor.press(press));
    assert!(!tap(&mut bench, nothing));
    bench.edit(|editor| editor.release(press));
    assert!(!tap(&mut bench, Point::new(f64::NAN, 0.0)));
    assert_eq!(zoom(&bench), 1.0, "nothing until now");

    assert!(tap(&mut bench, nothing));
    assert_eq!(bench.editor().view().fit(), Some(Fit::Width));
    let fitted = zoom(&bench);
    let nothing = bench.at(400.0, 500.0);
    assert!(tap(&mut bench, nothing));
    assert!((zoom(&bench) - 2.0 * fitted).abs() < 1e-9);
}

fn open_in(lang: Lang) -> Bench {
    let mut bench = open(1);
    bench.desk = pdfapp_desk::Desk::with_background(
        bench.service.clone(),
        bench.preferences.clone(),
        lang,
        std::sync::Arc::new(|| {}),
        bench.background.clone(),
    );
    bench.add(&["a.pdf"]);
    bench.choose(pdfapp_core::ToolId::Edit);
    bench.edit(|editor| editor.set_screen(SCREEN));
    bench
}

#[test]
fn numbers_are_written_as_in_the_language_of_the_app() {
    let mut bench = open_in(Lang::It);
    bench.tool(Tool::Text);
    let spacing = number(&bench, Property::LineSpacing);
    assert_eq!(spacing.usual_words, ["1", "1,15", "1,5", "2"]);
    bench.tool(Tool::Ink);
    let width = number(&bench, Property::Width);
    assert_eq!(width.usual_words[..2], ["0,5 pt", "1 pt"]);
}

/// A button is enabled when its command does something, and the command does nothing when it is not.
#[test]
fn a_command_that_cannot_be_done_does_nothing() {
    let mut bench = open(3);
    let run = |bench: &mut Bench, command| {
        let can = bench.editor().can(command);
        let answer = bench.edit(|editor| editor.run(command));
        assert_eq!(answer == Answer::Done, can, "{command:?}");
        can
    };
    let orders = [Order::Front, Order::Back, Order::Forward, Order::Backward];
    let which = |bench: &Bench| orders.map(|order| bench.editor().can(Command::Arrange(order)));
    let first = bench.rectangle((100.0, 100.0), (200.0, 150.0));
    let zoom = bench.editor().view().zoom();
    assert!(!run(&mut bench, Command::BringBack));
    assert!(!run(&mut bench, Command::ForgetSignature));
    assert!(!run(&mut bench, Command::Zoom(zoom)));
    assert_eq!(bench.editor().selected(), [first], "as it was");
    // Alone there is nothing to go over, or under.
    assert_eq!(which(&bench), [false; 4]);
    assert!(!run(&mut bench, Command::Arrange(Order::Front)));
    let second = bench.rectangle((300.0, 100.0), (400.0, 150.0));
    assert_eq!(which(&bench), [false, true, false, true]);
    assert!(run(&mut bench, Command::Arrange(Order::Back)));
    assert_eq!(which(&bench), [true, false, true, false]);
    // On the page of what is selected, also out of sight.
    bench.edit(|editor| editor.go_to(PageKey(2)));
    assert!(run(&mut bench, Command::SelectAll));
    assert_eq!(bench.editor().selected().len(), 2, "{first:?} {second:?}");
    assert_eq!(which(&bench), [false; 4], "all together");
    bench.run(Command::Escape);
    bench.edit(|editor| editor.go_to(PageKey(2)));
    assert!(!run(&mut bench, Command::SelectAll), "an empty page");
    assert!(run(&mut bench, Command::Zoom(8.0)));
    assert!(!run(&mut bench, Command::Zoom(100.0)), "already the most");
}

// ------------------------------------------------------------------- names, keys and pictures

/// Only what would have the same name has a number, in the order of the page.
#[test]
fn two_things_never_have_the_same_name_on_a_page() {
    let mut bench = open(2);
    bench.rectangle((100.0, 300.0), (200.0, 350.0));
    assert_eq!(bench.added(), ["Rectangle, page 1"]);
    let above = bench.rectangle((100.0, 100.0), (200.0, 150.0));
    let said = bench.said();
    let last = said.last().unwrap();
    assert!(
        matches!(last, Event::Say(words) if words.starts_with("Rectangle 1, page 1")),
        "{said:?}"
    );
    bench.write(100.0, 500.0, "ciao");
    bench.run(Command::Escape);
    bench.write(100.0, 600.0, "ciao");
    // Also the one being written.
    assert_eq!(
        bench.added(),
        [
            "Rectangle 1, page 1",
            "Rectangle 2, page 1",
            "Text 1: ciao, page 1",
            "Text 2: ciao, page 1"
        ]
    );
    bench.edit(|editor| editor.type_text("!"));
    assert_eq!(
        bench.added()[2..],
        ["Text: ciao, page 1", "Text: ciao!, page 1"]
    );
    bench.run(Command::Escape);
    // Below the other one it is the second, and what is said is the same as what is listed.
    bench.edit(|editor| editor.focus(above));
    bench.run(Command::Nudge(0.0, 300.0));
    bench.said();
    bench.run(Command::Previous);
    bench.run(Command::Next);
    let words = bench.said().into_iter().filter_map(|event| match event {
        Event::Say(words) => Some(words),
        _ => None,
    });
    let words: Vec<String> = words.collect();
    assert!(words[0].starts_with("Rectangle 1, page 1"), "{words:?}");
    assert!(words[1].starts_with("Rectangle 2, page 1"), "{words:?}");
    // On another page it is another matter.
    bench.edit(|editor| editor.go_to(PageKey(1)));
    bench.tool(Tool::Rectangle);
    bench.run(Command::Insert);
    assert_eq!(bench.added().last().unwrap(), "Rectangle, page 2");
}

/// The line of the selection is out of all that is painted, by one unit of the window at every zoom.
#[test]
fn the_outline_hides_nothing() {
    let mut bench = open(1);
    let path = image(&bench, "logo.png");
    for zoom in [0.5, 1.0, 3.0] {
        bench.edit(|editor| editor.run(Command::Zoom(zoom)));
        bench.edit(|editor| editor.scroll_to(0.0, 0.0));
        bench.rectangle((100.0, 100.0), (150.0, 130.0));
        bench.edit(|editor| editor.change(Change::Width(10.0)));
        bench.rectangle((60.0, 100.0), (90.0, 130.0));
        bench.tool(Tool::Highlight);
        bench.drag((100.0, 40.0), (150.0, 80.0));
        bench.tool(Tool::Ink);
        bench.drag((60.0, 40.0), (90.0, 80.0));
        let path = path.clone();
        bench.edit(|editor| editor.add_images(vec![path], None));
        bench.tool(Tool::Text);
        bench.run(Command::Insert);
        bench.edit(|editor| editor.type_text("parole"));
        bench.run(Command::Escape);
        let all = bench.editor().objects();
        let made: Vec<ObjectId> = all.iter().map(|one| one.id).collect();
        assert!(made.len() >= 6);
        for id in made {
            bench.edit(|editor| editor.focus(id));
            let frame = bench.editor().frame();
            let outline = frame.over.iter().find_map(|over| match over {
                Over::Outline(quad) => Rect::around(quad.0),
                _ => None,
            });
            let outline = outline.unwrap();
            let object = bench.editor().object(id).unwrap().clone();
            let painted = match &object.content {
                // `drawn_bounds` keeps some room for corners more pointed than these.
                Content::Shape(shape) => {
                    let (inside, out) = (object.bounds(), shape.stroke.unwrap().width / 2.0);
                    Rect::new(
                        inside.left - out,
                        inside.top - out,
                        inside.right + out,
                        inside.bottom + out,
                    )
                }
                _ => drawn_bounds(&draw(&object, fonts()), fonts()).unwrap(),
            };
            let to_window = bench.editor().view().to_window(PageKey(0));
            let painted = Rect::around(Quad::from(painted).0.map(|at| to_window.apply(at)));
            let painted = painted.unwrap();
            let gaps = [
                painted.left - outline.left,
                painted.top - outline.top,
                outline.right - painted.right,
                outline.bottom - painted.bottom,
            ];
            let least = gaps.into_iter().fold(f64::MAX, f64::min);
            // Half a unit is of the line itself.
            assert!(least >= 1.499, "{zoom}: {:?}: {gaps:?}", object.content);
            if matches!(object.content, Content::Shape(_) | Content::Image(_)) {
                assert!(gaps.iter().all(|gap| (gap - 1.5).abs() < 0.01), "{gaps:?}");
            }
        }
        bench.run(Command::SelectAll);
        bench.run(Command::Delete);
    }
}

#[test]
fn from_the_pages_alt_and_an_arrow_never_leave() {
    let alt = Modifiers { alt: true, ..NONE };
    let mut bench = open(1);
    let left = |bench: &mut Bench| bench.edit(|editor| editor.key(Key::Left, alt));
    let nothing_selected = if cfg!(target_os = "macos") {
        Answer::Ignored
    } else {
        Answer::Done
    };
    assert_eq!(left(&mut bench), nothing_selected);
    let id = bench.rectangle((100.0, 100.0), (200.0, 150.0));
    assert_eq!(left(&mut bench), Answer::Done);
    let angle = bench.editor().object(id).unwrap().placement.angle;
    assert!((angle - 359.0).abs() < 1e-9, "{angle}");
}

#[test]
fn the_list_of_the_keys_needs_no_document() {
    let mut bench = Bench::new();
    // Nor does it speak of a tool that the app does not have.
    assert!(bench.desk.editor_shortcuts().is_empty());
    bench.desk.offer_editor();
    let some = bench
        .desk
        .editor_shortcuts_of(&[Tool::Rectangle, Tool::Ink]);
    let titles: Vec<&str> = some.iter().map(|group| &*group.title).collect();
    assert_eq!(titles, ["Edit", "Objects", "View"]);
    let of_text = text("app.editor.command.edit-text", &[]);
    assert!(
        some.iter()
            .flat_map(|group| &group.rows)
            .all(|row| row.label != of_text)
    );
    let groups = bench.desk.editor_shortcuts();
    let titles: Vec<&str> = groups.iter().map(|group| &*group.title).collect();
    assert_eq!(titles, ["Edit", "Objects", "Text", "View"]);
    assert!(
        groups
            .iter()
            .flat_map(|group| &group.rows)
            .all(|row| { !row.label.is_empty() && row.keys.iter().all(|keys| !keys.is_empty()) })
    );
}

const MEGABYTE: usize = 1 << 20;

/// Goes through many pages, large ones.
fn after_many_pages() -> Bench {
    let mut bench = open(200);
    bench.edit(|editor| editor.run(Command::Zoom(2.0)));
    bench.background.advance(Duration::from_millis(100));
    bench.settle();
    for page in 0..60 {
        bench.edit(|editor| editor.go_to(PageKey(page)));
    }
    assert!(bench.editor().memory() > 150 * MEGABYTE);
    bench
}

#[test]
fn the_pictures_go_when_the_editor_is_left() {
    let mut bench = after_many_pages();
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    let last = |bench: &Bench| match &bench.editor().frame().pages[0].marks[0] {
        Mark::Piece(piece) => std::sync::Arc::downgrade(&piece.picture),
        mark => panic!("{mark:?}"),
    };
    let seen = last(&bench);
    assert!(seen.upgrade().is_some());
    // At once, also before the desk is asked for anything else.
    bench.desk.go_back();
    assert!(seen.upgrade().is_none());
    bench.settle();
    // What was added is there, and the pages are drawn again.
    bench.choose(ToolId::Edit);
    assert_eq!(bench.added().len(), 1);
    assert!(bench.editor().memory() < 60 * MEGABYTE);
    assert_eq!(bench.editor().frame().pages[0].sheet, SheetState::Drawn);

    // Straight to another tool, too.
    let mut bench = after_many_pages();
    let seen = last(&bench);
    bench.desk.choose(ToolId::Rotate);
    assert!(seen.upgrade().is_none());
    bench.settle();
    bench.choose(ToolId::Edit);
    assert!(bench.editor().memory() < 60 * MEGABYTE);
}

#[test]
fn the_pictures_of_far_pages_go_after_a_while() {
    let mut bench = after_many_pages();
    let shown = bench.editor().frame();
    let most = bench.editor().memory();
    // Not while the person moves, every second.
    for _ in 0..10 {
        bench.background.advance(Duration::from_secs(1));
        bench.edit(|editor| editor.scroll_by(0.0, 1.0));
        bench.edit(|editor| editor.scroll_by(0.0, -1.0));
    }
    assert!(bench.editor().memory() >= most);
    bench.background.advance(Duration::from_secs(10));
    bench.settle();
    bench.background.advance(Duration::from_secs(10));
    bench.settle();
    let kept = bench.editor().memory();
    assert!(kept <= 100 * MEGABYTE && kept > 50 * MEGABYTE, "{kept}");
    // Nothing changes for who looks, and nothing is drawn again.
    let areas = bench.service.says().areas.len();
    assert_eq!(bench.editor().frame().changes_from(&shown), Damage::Nothing);
    bench.background.advance(Duration::from_secs(10));
    bench.settle();
    assert_eq!(bench.service.says().areas.len(), areas);
}

/// An event is something to look at by itself, also when nothing on the pages has changed: else a
/// sheet would open only at the next change.
#[test]
fn whatever_adds_an_event_says_that_there_is_something_new() {
    let commands = [
        Command::Undo,
        Command::Redo,
        Command::SelectAll,
        Command::Escape,
        Command::Delete,
        Command::Duplicate,
        Command::Arrange(Order::Front),
        Command::Arrange(Order::Back),
        Command::Nudge(1.0, 0.0),
        Command::Grow(1.0, 0.0),
        Command::Turn(5.0),
        Command::Next,
        Command::Previous,
        Command::EditText,
        Command::Bold,
        Command::Italic,
        Command::Insert,
        Command::BringBack,
        Command::NewSignature,
        Command::ForgetSignature,
        Command::Cut,
        Command::Copy,
        Command::Paste,
        Command::Zoom(2.0),
        Command::ZoomIn,
        Command::ZoomOut,
        Command::ActualSize,
        Command::FitPage,
        Command::FitWidth,
    ];
    let mut with_events = Vec::new();
    for selects in [false, true] {
        for tool in Tool::ALL.into_iter().map(Some).chain([None]) {
            for command in commands {
                let mut bench = open(1);
                bench.rectangle((100.0, 100.0), (200.0, 150.0));
                if !selects {
                    bench.run(Command::Escape);
                }
                let mut check = |bench: &mut Bench, what: String, act: &dyn Fn(&mut Editor)| {
                    bench.desk.take_changes();
                    bench.desk.edit(Editor::take_events);
                    bench.desk.take_changes();
                    bench.desk.edit(act);
                    let changes = bench.desk.take_changes();
                    let events = bench.desk.edit(Editor::take_events).unwrap();
                    if !events.is_empty() {
                        assert!(changes.contains(Changes::EDITOR), "{what}: {events:?}");
                        with_events.push(what);
                    }
                };
                if let Some(tool) = tool {
                    check(&mut bench, format!("{tool:?}"), &|editor| {
                        editor.choose_tool(tool);
                    });
                }
                check(&mut bench, format!("{command:?}"), &|editor| {
                    editor.run(command);
                });
            }
        }
    }
    for expected in [
        "NewSignature",
        "Signature",
        "Image",
        "Insert",
        "Undo",
        "Delete",
    ] {
        assert!(
            with_events.iter().any(|what| what == expected),
            "{expected}"
        );
    }
}

/// The widths of the strokes of all that is on the first page.
fn widths(marks: &[Mark]) -> Vec<f64> {
    fn of(draws: &[Draw]) -> Vec<f64> {
        let widths = draws.iter().flat_map(|draw| match draw {
            Draw::Stroke { width, .. } => vec![*width],
            Draw::Group { draws, .. } => of(draws),
            _ => Vec::new(),
        });
        widths.collect()
    }
    let looks = marks.iter().filter_map(|mark| match mark {
        Mark::Object { look, .. } => Some(look),
        _ => None,
    });
    looks.flat_map(|look| of(&look.draws)).collect()
}

/// In a saved file every program paints a line at least one pixel wide.
#[test]
fn no_line_is_thinner_than_a_pixel() {
    let mut bench = open(1);
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    bench.edit(|editor| editor.change(Change::Width(0.1)));
    bench.run(Command::Escape);
    bench.rectangle((100.0, 200.0), (200.0, 250.0));
    bench.edit(|editor| editor.change(Change::Width(3.0)));
    bench.run(Command::Escape);
    let seen = |bench: &Bench| widths(&bench.editor().frame().pages[0].marks);
    let id = |bench: &Bench| match bench.editor().frame().pages[0].marks.last() {
        Some(Mark::Object { look, .. }) => look.id,
        mark => panic!("{mark:?}"),
    };
    let thick = id(&bench);
    for zoom in [0.25, 0.5, 1.0, 2.0, 8.0] {
        bench.edit(|editor| editor.run(Command::Zoom(zoom)));
        // The screen has two pixels for each unit.
        let pixel = 1.0 / (zoom * 2.0);
        let expected = [0.1_f64.max(pixel), 3.0];
        let found = seen(&bench);
        assert!(
            found
                .iter()
                .zip(expected)
                .all(|(one, other)| (one - other).abs() < 1e-9),
            "{zoom}: {found:?}"
        );
        assert_eq!(id(&bench), thick, "the others keep their look");
        let again = bench.editor().frame();
        assert_eq!(bench.editor().frame().changes_from(&again), Damage::Nothing);
    }
    // In a small picture of the page a point is much less than a pixel.
    let small = bench.editor().marks_on_at(PageKey(0), 0.2);
    assert_eq!(widths(&small), [5.0, 5.0]);
    assert_eq!(widths(&bench.editor().marks_on(PageKey(0))), [0.1, 3.0]);
    // Also while it is being drawn, and a little pen leaves what was seen.
    let mut pen = open(1);
    pen.tool(Tool::Ink);
    pen.edit(|editor| editor.change(Change::Width(0.1)));
    let (start, end) = (
        pen.pointer(100.0, 100.0, NONE, 1),
        pen.pointer(300.0, 200.0, NONE, 1),
    );
    pen.edit(|editor| editor.press(start));
    pen.edit(|editor| editor.moved(end));
    assert_eq!(seen(&pen), [0.5]);
    pen.edit(|editor| editor.release(end));
    assert_eq!(seen(&pen), [0.5]);
    // What is saved has the width that was asked for.
    bench.start();
    let saved = bench.saved();
    let Content::Shape(shape) = &saved.objects[0].content else {
        panic!()
    };
    assert_eq!(shape.stroke.unwrap().width, 0.1);
}

/// A letter in a text of many pages changes one or two lines, and the others keep their look.
#[test]
fn a_letter_in_a_long_text_makes_only_its_lines_again() {
    for opacity in [1.0, 0.5] {
        let mut bench = open(1);
        bench.edit(|editor| editor.run(Command::Zoom(0.5)));
        let sentence = "Una riga di testo che va a capo da sola quando arriva in fondo. ";
        let words = (sentence.repeat(6) + "\n").repeat(50);
        bench.write(100.0, 100.0, "");
        bench.edit(|editor| editor.change(Change::Opacity(opacity)));
        bench.edit(|editor| editor.paste_text(&words));
        let looks = |bench: &Bench| {
            let marks = bench.editor().marks_on(PageKey(0)).into_iter();
            let looks = marks.filter_map(|mark| match mark {
                Mark::Object { look, by, .. } => Some((look.id, by, look.bounds)),
                _ => None,
            });
            looks.collect::<Vec<_>>()
        };
        let mut known: HashSet<u64> = looks(&bench).iter().map(|look| look.0).collect();
        assert!(known.len() > 200, "{}", known.len());
        // At the end, in the middle, and an end of line at the start, which moves all the rest.
        for (at, letter, most) in [
            (words.len(), "a", 2),
            (words.len() / 2, "b", 12),
            (0, "\n", 2),
            (0, "c", 2),
        ] {
            bench.edit(|editor| editor.select_text(at, at));
            bench.edit(|editor| editor.type_text(letter));
            let now = looks(&bench);
            let new = now.iter().filter(|look| known.insert(look.0)).count();
            assert!(new <= most, "{letter:?}: {new}");
            // In the frame there are only those in the window.
            let marks = bench.editor().frame().pages.remove(0).marks.into_iter();
            let seen = marks
                .filter(|mark| matches!(mark, Mark::Object { .. }))
                .count();
            assert!(seen > 5 && seen < 150, "{seen} of {}", now.len());
        }
        // They are where they are when the text is on the page.
        let bounds = |looks: Vec<(u64, Point, Option<Rect>)>| {
            let places = looks
                .into_iter()
                .filter_map(|(_, by, bounds)| Some(bounds?.moved(by)));
            places.reduce(Rect::and).unwrap()
        };
        let before = bounds(looks(&bench));
        bench.run(Command::Escape);
        let after = looks(&bench);
        assert_eq!(after.len(), 1);
        let after = bounds(after);
        let apart = [
            before.left - after.left,
            before.top - after.top,
            before.right - after.right,
            before.bottom - after.bottom,
        ];
        assert!(
            apart.iter().all(|by| by.abs() < 1e-6),
            "{before:?}, {after:?}"
        );
        // Its name is only the start.
        assert!(bench.added()[0].len() < 100);
    }
}

/// A name is heard, and "Text:" with nothing after it sounds like something that was lost.
#[test]
fn a_text_without_words_yet_is_only_a_text() {
    for (lang, name, full) in [
        (Lang::En, "Text, page 1", "Text: ciao, page 1"),
        (Lang::It, "Testo, pagina 1", "Testo: ciao, pagina 1"),
    ] {
        let mut bench = open_in(lang);
        bench.write(100.0, 100.0, "");
        assert_eq!(bench.added(), [name]);
        bench.edit(|editor| editor.type_text(" \n"));
        assert_eq!(bench.added(), [name]);
        bench.edit(|editor| editor.type_text("ciao"));
        assert_eq!(bench.added(), [full]);
    }
}
