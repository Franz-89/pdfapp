//! What Swift relies on when it paints the pages. What the editor does has its own tests, in
//! `pdfapp-desk`; the app has those of what is painted.

use std::sync::Arc;

use pdfapp_ffi::*;

struct Deaf;

impl Waker for Deaf {
    fn wake(&self) {}
}

#[test]
fn the_tool_is_offered_only_with_a_canvas() {
    let folder = tempfile::tempdir().unwrap();
    let settings = folder.path().join("settings.json").display().to_string();
    let app = DeskApp::by_hand("/no/worker".to_owned(), settings, Language::English, None);
    let desk = app.open_desk(Arc::new(Deaf));
    let has_edit = || {
        let tools = desk
            .offered_tools()
            .into_iter()
            .flat_map(|group| group.tools);
        tools.into_iter().any(|tool| tool.id == "edit")
    };
    assert!(!has_edit());
    let canvas = desk.clone().canvas();
    assert!(has_edit());

    // Without a document nothing happens.
    canvas.set_screen(400.0, 300.0, 2.0);
    canvas.press(EditorPoint { x: 1.0, y: 1.0 }, EditorHeld::default(), 1);
    assert_eq!(canvas.frame(), None);
    assert_eq!(canvas.panel(), None);
    assert_eq!(canvas.run(EditorCommand::Undo), EditorAnswer::Ignored);
    assert!(canvas.tools().is_empty() && canvas.menus().is_empty());
    assert!(!desk.is_leaving() && desk.leave_question().is_none());
}

#[test]
fn a_glyph_is_a_letter_and_its_points() {
    let font = EditorFont {
        family: EditorFamily::Sans,
        bold: false,
        italic: false,
    };
    // Whatever glyph it is, the numbers are those that the letters need.
    let shapes = (30..100).map(|glyph| glyph_outline(font, glyph));
    let mut has_curves = false;
    for EditorPath { pieces, numbers } in shapes {
        let needed = pieces.iter().map(|piece| match piece {
            b'm' | b'l' => 2,
            b'c' => 6,
            b'z' => 0,
            other => panic!("{other}"),
        });
        assert_eq!(needed.sum::<usize>() * 8, numbers.len());
        has_curves |= pieces.contains(&b'c');
    }
    assert!(has_curves);
}

#[test]
fn a_change_goes_and_comes_back_the_same() {
    let opacity = number_change(EditorProperty::Opacity, 50.0);
    assert_eq!(opacity, Some(EditorChange::Opacity { part: 0.5 }));
    assert_eq!(number_change(EditorProperty::Font, 1.0), None);
    let nothing = color_change(EditorProperty::Fill, None);
    assert_eq!(nothing, Some(EditorChange::Fill { color: None }));
    assert_eq!(color_change(EditorProperty::Color, None), None);
}
