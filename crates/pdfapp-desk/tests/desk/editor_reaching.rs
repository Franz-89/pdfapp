//! What was already on a page, for who uses the keyboard or a screen reader.

use pdfapp_desk::editor::*;
use pdfapp_page::{Motion, ObjectId, Rect};

use crate::bench::*;
use crate::editor::{NONE, SHIFT};
use crate::editor_existing::{image, line, open_on, pieces};

const LINE: (f64, f64) = (141.0, 107.0);

impl Bench {
    /// The name of the only thing that is selected, as the list says it.
    fn reached(&self) -> Option<String> {
        let views = self.editor().objects();
        let mut selected = views.iter().filter(|view| view.is_selected);
        let only = selected.next()?;
        assert!(selected.next().is_none());
        assert_eq!(self.editor().selected(), [only.id]);
        Some(only.name.clone())
    }

    fn tab(&mut self, held: Modifiers) -> Answer {
        self.edit(|editor| editor.key(Key::Tab, held))
    }

    fn view_of(&self, name: &str) -> ObjectView {
        let mut views = self.editor().objects().into_iter();
        views
            .find(|view| view.name == name)
            .expect("it is in the list")
    }
}

const IMAGE: &str = "Image of the document, page 1";
const TOTAL: &str = "Line: Total 100, page 1";

#[test]
fn the_list_has_what_was_added_and_then_what_is_in_the_document() {
    let mut bench = open_on(pieces());
    assert_eq!(bench.added(), [TOTAL, IMAGE]);
    bench.rectangle((100.0, 400.0), (200.0, 450.0));
    assert_eq!(bench.added(), ["Rectangle, page 1", TOTAL, IMAGE]);
    let view = bench.view_of(IMAGE);
    let corner = bench.at(300.0, 200.0);
    assert_eq!((view.place.left, view.place.top), (corner.x, corner.y));
    // A screen reader selects one, moves it, and finds it where it is.
    assert!(bench.edit(|editor| editor.focus(view.id)));
    assert_eq!(bench.reached().as_deref(), Some(IMAGE));
    bench.run(Command::Nudge(10.0, 0.0));
    let moved = bench.view_of(IMAGE);
    assert_eq!((moved.id, moved.place.left), (view.id, corner.x + 10.0));
    bench.run(Command::Delete);
    assert_eq!(bench.added(), ["Rectangle, page 1", TOTAL]);
    assert!(!bench.edit(|editor| editor.focus(ObjectId(u64::MAX - 5))));
    // Only of the pages in sight: a document can have thousands.
    bench.edit(|editor| editor.go_to(pdfapp_page::PageKey(2)));
    assert_eq!(bench.added(), ["Rectangle, page 1"]);
}

#[test]
fn those_that_say_the_same_have_a_number() {
    let mut bench = open_on(vec![
        line(0, "Total", 100.0, 100.0),
        line(1, "Total", 100.0, 200.0),
        image(2, Rect::new(300.0, 200.0, 400.0, 260.0)),
        image(3, Rect::new(300.0, 300.0, 400.0, 360.0)),
    ]);
    let names = [
        "Line 1: Total, page 1",
        "Line 2: Total, page 1",
        "Image of the document 1, page 1",
        "Image of the document 2, page 1",
    ];
    assert_eq!(bench.added(), names);
    bench.said();
    bench.click(350.0, 330.0);
    let said = text("app.editor.said.selected", &[names[3]]);
    assert!(bench.said().contains(&Event::Say(said)));
}

#[test]
fn a_line_being_written_is_a_field_with_what_it_says_now() {
    let mut bench = open_on(pieces());
    bench.click(LINE.0, LINE.1);
    bench.edit(|editor| editor.type_text("ab"));
    let name = "Line: Totalab 100, page 1";
    let view = bench.view_of(name);
    assert!(view.is_writing && view.is_selected);
    assert_eq!(bench.added().len(), 2, "it is there once");
    bench.run(Command::SelectAll);
    bench.edit(|editor| editor.delete_to(Motion::Left));
    let views = bench.editor().objects();
    let writing = views
        .iter()
        .find(|one| one.is_writing)
        .expect("still a field");
    assert_eq!(writing.id, view.id);
    bench.edit(|editor| editor.type_text("abc"));
    bench.run(Command::Escape);
    assert_eq!(bench.reached().as_deref(), Some("Line: abc, page 1"));
}

#[test]
fn tab_goes_through_all_of_it_and_out() {
    let mut bench = open_on(pieces());
    bench.rectangle((100.0, 400.0), (200.0, 450.0));
    bench.run(Command::Escape);
    let mut reached = Vec::new();
    while bench.tab(NONE).is_for_us() {
        reached.push(bench.reached().unwrap());
    }
    assert_eq!(reached, ["Rectangle, page 1", TOTAL, IMAGE]);
    // What was selected stays so, and back again.
    assert_eq!(bench.reached().as_deref(), Some(IMAGE));
    let mut back = Vec::new();
    while bench.tab(SHIFT).is_for_us() {
        back.push(bench.reached().unwrap());
    }
    assert_eq!(back, [TOTAL, "Rectangle, page 1"]);
    // Enter writes in what is reached.
    bench.tab(NONE);
    bench.edit(|editor| editor.key(Key::Enter, NONE));
    assert!(bench.editor().is_writing());
}

#[test]
fn a_document_without_anything_added_is_reached_too() {
    let mut bench = open_on(pieces());
    assert!(bench.editor().can(Command::Next));
    assert!(bench.tab(NONE).is_for_us());
    assert_eq!(bench.reached().as_deref(), Some(TOTAL));
    bench.run(Command::Escape);
    assert!(bench.tab(SHIFT).is_for_us());
    assert_eq!(bench.reached().as_deref(), Some(IMAGE));
}

#[test]
fn what_was_deleted_is_not_reached() {
    let mut bench = open_on(pieces());
    bench.click(350.0, 230.0);
    bench.run(Command::Delete);
    bench.run(Command::Escape);
    assert!(bench.tab(NONE).is_for_us());
    assert_eq!(bench.reached().as_deref(), Some(TOTAL));
    assert!(!bench.tab(NONE).is_for_us(), "there is nothing after it");
}

/// Where the person was the last time is out of sight now: nothing scrolls away under them.
#[test]
fn the_other_kind_is_looked_for_where_the_person_is() {
    let mut bench = open_on(pieces());
    bench.tab(NONE);
    assert_eq!(bench.reached().as_deref(), Some(TOTAL));
    bench.edit(|editor| editor.go_to(pdfapp_page::PageKey(2)));
    let at = bench.editor().view().scroll();
    bench.edit(|editor| editor.choose_tool(Tool::Rectangle));
    bench.edit(|editor| editor.run(Command::Insert));
    // Nothing of the document is on the page in sight.
    assert!(!bench.run(Command::OtherKind));
    assert_eq!(bench.editor().view().scroll(), at);
}

#[test]
fn a_key_goes_from_one_kind_to_the_other() {
    let mut bench = open_on(pieces());
    let item = |bench: &Bench| bench.editor().item(Command::OtherKind);
    bench.rectangle((100.0, 400.0), (200.0, 450.0));
    bench.rectangle((100.0, 500.0), (200.0, 550.0));
    let added = bench.reached();
    assert_eq!(
        item(&bench).label,
        text("app.editor.command.to-document", &[])
    );
    let primary = Modifiers {
        primary: true,
        ..NONE
    };
    bench.edit(|editor| editor.key(Key::Character('j'), primary));
    assert_eq!(bench.reached().as_deref(), Some(TOTAL));
    assert_eq!(item(&bench).label, text("app.editor.command.to-added", &[]));
    bench.tab(NONE);
    bench.run(Command::OtherKind);
    assert_eq!(bench.reached(), added, "where it was");
    bench.run(Command::OtherKind);
    assert_eq!(bench.reached().as_deref(), Some(IMAGE), "here too");

    // With only one kind there is nowhere to go.
    let mut bench = open_on(pieces());
    bench.tab(NONE);
    assert!(!item(&bench).is_enabled);
    assert!(!bench.run(Command::OtherKind));
    let mut bench = open_on(Vec::new());
    bench.rectangle((100.0, 400.0), (200.0, 450.0));
    assert!(!item(&bench).is_enabled);
}

/// On the Mac what is dragged is painted apart: the app finds it by the number of what is selected.
#[test]
fn what_is_in_hand_has_the_number_of_what_is_selected() {
    let mut bench = open_on(pieces());
    let start = bench.pointer(350.0, 230.0, NONE, 1);
    let to = bench.pointer(350.0, 330.0, NONE, 1);
    bench.edit(|editor| editor.press(start));
    bench.edit(|editor| editor.moved(to));
    assert!(bench.editor().is_dragging());
    let frame = bench.editor().frame();
    let mut ids = frame.pages[0].marks.iter().filter_map(|mark| match mark {
        Mark::Object { id, .. } => Some(*id),
        _ => None,
    });
    assert_eq!(ids.next().as_slice(), bench.editor().selected());
}
