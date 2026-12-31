//! Copying and cutting what was already on the pages, dropping an image over one of them, and what each element
//! is for a screen reader.

use std::path::PathBuf;

use pdfapp_desk::Changes;
use pdfapp_desk::editor::*;
use pdfapp_page::{
    Action, Color, Content, Object, ObjectId, Piece, PieceKind, Point, Rect, Refusal, To, WhyNot,
};

use crate::bench::*;
use crate::editor::NONE;
use crate::editor_existing::{PLAIN, image, line, open_on, pieces};

const LINE: (f64, f64) = (141.0, 107.0);
const IMAGE: (f64, f64) = (350.0, 230.0);
const COPY: Event = Event::Answer(Answer::Copy);
const CUT: Event = Event::Answer(Answer::Cut);

impl Bench {
    fn run_for(&mut self, command: Command) -> Answer {
        self.edit(|editor| editor.run(command))
    }

    fn added_objects(&self) -> Vec<Object> {
        let editor = self.editor();
        let objects = editor.objects().into_iter();
        let added = objects.filter(|one| !one.kind.is_of_document());
        added
            .map(|one| (*editor.object(one.id).unwrap()).clone())
            .collect()
    }

    /// What an app does for a copy: nothing until the picture is there.
    fn copies_later(&mut self) -> Clip {
        self.said();
        let answer = self.desk.edit(|editor| editor.run(Command::Copy));
        assert_eq!(answer, Some(Answer::Copy));
        assert!(self.edit(Editor::copy).is_none(), "it is on its way");
        assert!(self.said().contains(&COPY));
        let clip = self.edit(Editor::copy).expect("the picture is there");
        assert!(self.edit(Editor::copy).is_none(), "it is taken once");
        self.edit(|editor| editor.run(Command::Escape));
        clip
    }

    pub fn new_image(&mut self, name: &str) -> PathBuf {
        let path = self.folder.path().join(name);
        std::fs::write(&path, "an image").unwrap();
        path
    }

    fn change_to(&mut self, index: u32) -> Option<To> {
        if self.editor().is_empty() {
            return None;
        }
        self.save();
        let changes = self.saved().changes.into_iter();
        let mut changes = changes.filter(|change| change.piece.index == index);
        changes.next().map(|change| change.to)
    }
}

fn is_replaced(to: Option<To>) -> bool {
    matches!(to, Some(To::Picture(change)) if change.image.is_some())
}

#[test]
fn a_line_is_copied_as_a_text() {
    let mut bench = open_on(pieces());
    bench.select_line(LINE.0, LINE.1);
    assert!(bench.editor().can(Command::Copy) && bench.editor().can(Command::Cut));
    assert_eq!(bench.run_for(Command::Copy), Answer::Copy);
    let clip = bench.edit(Editor::copy).expect("at once");
    assert_eq!(clip.text(), "Total 100");
    assert!(clip.picture().is_none());
    // On a page it says the same in the same place, on one line.
    bench.edit(|editor| editor.paste(&clip, None));
    let [object] = &bench.added_objects()[..] else {
        panic!()
    };
    let Content::Text(text) = &object.content else {
        panic!()
    };
    assert_eq!(
        (&text.text[..], text.size, text.color),
        ("Total 100", 12.0, Color::BLACK)
    );
    let bounds = object.bounds();
    let from = (bounds.left - 100.0, bounds.top - 100.0);
    assert!(from.0.abs() < 13.0 && from.1.abs() < 13.0, "{bounds:?}");
    assert!(bounds.size().height < 20.0, "one line");
}

#[test]
fn a_line_is_copied_as_it_is_now_and_cut_in_one_step() {
    let mut bench = open_on(pieces());
    bench.click(LINE.0, LINE.1);
    bench.edit(|editor| editor.type_text("a"));
    bench.run(Command::Escape);
    bench.edit(|editor| editor.change(Change::Color(Color(255, 0, 0))));
    bench.rest();
    assert_eq!(bench.run_for(Command::Cut), Answer::Cut);
    let cut = bench.edit(Editor::begin_cut).unwrap();
    let clip = cut.clip().unwrap();
    assert_eq!((clip.text().as_str(), cut.text()), ("Totala 100", None));
    // Nothing is gone before it is in the clipboard.
    assert_ne!(bench.change_to(0), Some(To::Gone));
    assert!(bench.edit(|editor| editor.finish_cut(&cut)));
    assert_eq!(bench.change_to(0), Some(To::Gone));
    let name = text("app.editor.did.cut", &[]);
    assert_eq!(bench.editor().undo_name(), Some(name));
    assert!(!bench.edit(|editor| editor.finish_cut(&cut)), "only once");
    assert!(bench.run(Command::Undo));
    // It has changed since it was copied.
    let cut = bench.edit(|editor| {
        editor.focus(ObjectId(1 << 63));
        editor.begin_cut()
    });
    bench.run(Command::Nudge(1.0, 0.0));
    assert!(!bench.edit(|editor| editor.finish_cut(&cut.unwrap())));
}

#[test]
fn an_image_is_copied_with_its_own_pixels_when_the_engine_has_drawn_it() {
    let mut bench = open_on(pieces());
    bench.click(IMAGE.0, IMAGE.1);
    let clip = bench.copies_later();
    // 300 pixels in 100 points, and 200 in 60.
    let scale = bench.service.says().copied[0].1;
    assert!((scale - 200.0 / 60.0).abs() < 1e-9, "{scale}");
    assert_eq!(clip.text(), "");
    assert!(clip.picture().is_some());
    let bytes = std::fs::read(clip.png().expect("a file")).unwrap();
    assert!(bytes.starts_with(b"\x89PNG"));
    assert!(!bench.editor().is_unsaved(), "nothing has changed");
    bench.edit(|editor| editor.paste(&clip, None));
    let [object] = &bench.added_objects()[..] else {
        panic!()
    };
    let size = object.placement.size;
    assert!((size.width - 100.0).abs() < 1e-6 && (size.height - 60.0).abs() < 1e-6);
}

#[test]
fn an_image_is_copied_where_it_is_now() {
    let mut bench = open_on(pieces());
    bench.click(IMAGE.0, IMAGE.1);
    bench.run(Command::Turn(90.0));
    bench.run(Command::Nudge(20.0, 0.0));
    bench.rest();
    let clip = bench.copies_later();
    bench.edit(|editor| editor.go_to(pdfapp_page::PageKey(1)));
    bench.edit(|editor| editor.paste(&clip, None));
    let placement = bench.added_objects()[0].placement;
    assert_eq!(placement.angle, 90.0);
    let size = placement.size;
    assert!((size.width - 100.0).abs() < 1e-6 && (size.height - 60.0).abs() < 1e-6);
    let away = placement.center - Point::new(370.0, 230.0);
    assert!(away.length() < 20.0, "{placement:?}");
}

#[test]
fn an_image_is_cut_when_its_picture_is_there() {
    let mut bench = open_on(pieces());
    bench.click(IMAGE.0, IMAGE.1);
    bench.said();
    bench.desk.edit(|editor| editor.run(Command::Cut));
    assert!(bench.edit(Editor::begin_cut).is_none());
    assert!(bench.said().contains(&CUT));
    assert!(bench.edit(Editor::copy).is_none(), "it is for the cut");
    // That was another copy, and has begun again.
    bench.settle();
    bench.desk.edit(|editor| editor.run(Command::Cut));
    bench.edit(Editor::begin_cut);
    let cut = bench.edit(Editor::begin_cut).expect("the picture is there");
    assert!(cut.clip().unwrap().picture().is_some());
    assert_eq!(bench.seen(IMAGE.0, IMAGE.1), color_of(&pieces()[1]));
    assert!(bench.edit(|editor| editor.finish_cut(&cut)));
    bench.rest();
    assert_eq!(bench.seen(IMAGE.0, IMAGE.1), PLAIN);
}

/// Something else is copied before the picture comes: only that is in the clipboard.
#[test]
fn the_last_copy_wins() {
    let mut bench = open_on(pieces());
    bench.click(IMAGE.0, IMAGE.1);
    bench.said();
    bench.desk.edit(|editor| editor.run(Command::Copy));
    bench.desk.edit(Editor::copy);
    // The line, from the keyboard.
    bench.desk.edit(|editor| editor.focus(ObjectId(1 << 63)));
    bench.desk.edit(|editor| editor.run(Command::Copy));
    let clip = bench.desk.edit(Editor::copy).unwrap().unwrap();
    assert_eq!(clip.text(), "Total 100");
    bench.rest();
    assert!(!bench.said().contains(&COPY));
}

/// The clipboard is for the text then, and later it would change under the person.
#[test]
fn a_picture_that_comes_while_a_text_is_written_is_not_copied() {
    let mut bench = open_on(pieces());
    bench.click(IMAGE.0, IMAGE.1);
    bench.said();
    bench.desk.edit(|editor| editor.run(Command::Copy));
    bench.desk.edit(Editor::copy);
    let line = bench.pointer(LINE.0, LINE.1, NONE, 1);
    bench.desk.edit(|editor| editor.press(line));
    bench.desk.edit(|editor| editor.release(line));
    bench.settle();
    assert!(bench.editor().is_writing());
    bench.run(Command::Escape);
    bench.rest();
    let said = bench.said();
    let told = Event::Tell(text("app.editor.image-not-copied", &[]));
    assert!(said.contains(&told) && !said.contains(&COPY));
}

/// The app has not looked at the answer yet when something else is copied: it must not cut that.
#[test]
fn an_answer_that_nobody_took_goes_with_its_copy() {
    let mut bench = open_on(pieces());
    bench.click(IMAGE.0, IMAGE.1);
    bench.said();
    bench.desk.edit(|editor| editor.run(Command::Cut));
    bench.desk.edit(Editor::begin_cut);
    bench.settle();
    bench.desk.edit(|editor| editor.focus(ObjectId(1 << 63)));
    bench.desk.edit(|editor| editor.run(Command::Copy));
    assert!(!bench.said().contains(&CUT));
}

/// A photograph of 100 megapixels. It can be copied, with fewer, and that is told.
#[test]
fn a_very_large_image_is_copied_smaller_and_not_cut() {
    let sized = |wide: u32, high: u32| {
        let mut all = pieces();
        let PieceKind::Picture(picture) = &mut all[1].kind else {
            panic!()
        };
        picture.pixels = (wide, high);
        let mut bench = open_on(all);
        bench.click(IMAGE.0, IMAGE.1);
        bench.said();
        bench
    };
    let smaller = Event::Tell(text("app.editor.copy-is-smaller", &[]));
    let mut bench = sized(12_000, 7_200);
    assert!(bench.editor().can(Command::Copy) && !bench.editor().can(Command::Cut));
    assert_eq!(bench.run_for(Command::Cut), Answer::Ignored);
    let why = Event::Tell(text("app.editor.cannot-cut-large", &[]));
    assert_eq!(bench.said(), [why]);
    assert!(bench.edit(Editor::begin_cut).is_none());
    bench.desk.edit(|editor| editor.run(Command::Copy));
    bench.edit(Editor::copy);
    let said = bench.said();
    assert!(said.contains(&COPY) && said.contains(&smaller));
    // Just within the limit.
    let mut bench = sized(10_000, 6_000);
    assert!(bench.editor().can(Command::Cut));
    bench.desk.edit(|editor| editor.run(Command::Copy));
    bench.edit(Editor::copy);
    let said = bench.said();
    assert!(said.contains(&COPY) && !said.contains(&smaller));
    // One that was put in its place is here with its file.
    let mut bench = sized(12_000, 7_200);
    let new = bench.new_image("new.png");
    bench.run(Command::ReplaceImage);
    bench.edit(|editor| editor.add_images(vec![new], None));
    bench.rest();
    assert!(bench.editor().can(Command::Cut));
}

#[test]
fn a_new_image_is_copied_at_once() {
    let mut bench = open_on(pieces());
    bench.click(IMAGE.0, IMAGE.1);
    bench.run(Command::ReplaceImage);
    let new = bench.new_image("new.png");
    bench.edit(|editor| editor.add_images(vec![new], None));
    bench.rest();
    let clip = bench.edit(Editor::copy).expect("it is here already");
    // Its own file is for nobody else: it can say more than what is seen.
    assert!(clip.picture().is_some() && clip.png().is_none());
}

#[test]
fn what_cannot_be_copied_or_cut_is_told() {
    let mut bench = open_on(pieces());
    bench.service.says().loses_alone = true;
    bench.click(IMAGE.0, IMAGE.1);
    bench.said();
    bench.desk.edit(|editor| editor.run(Command::Copy));
    bench.edit(Editor::copy);
    let told = Event::Tell(text("app.editor.image-not-copied", &[]));
    let said = bench.said();
    assert!(said.contains(&told) && !said.contains(&COPY));

    let mut all = pieces();
    all[1].refused = vec![Refusal {
        action: Action::Delete,
        why: WhyNot::SharedMask,
    }];
    let mut bench = open_on(all);
    bench.click(IMAGE.0, IMAGE.1);
    bench.said();
    assert!(bench.editor().can(Command::Copy) && !bench.editor().can(Command::Cut));
    assert_eq!(bench.run_for(Command::Cut), Answer::Ignored);
    assert!(matches!(&bench.said()[..], [Event::Tell(_)]));
    assert!(bench.edit(Editor::begin_cut).is_none());
}

#[test]
fn an_image_let_go_over_the_one_selected_takes_its_place() {
    let mut bench = open_on(pieces());
    let new = bench.new_image("new.png");
    let (over, beside) = (bench.at(IMAGE.0, IMAGE.1), bench.at(200.0, 500.0));
    let number = |bench: &Bench| bench.editor().selected()[0];
    // Only when it is selected.
    assert_eq!(bench.editor().drop_target(over), None);
    bench.click(IMAGE.0, IMAGE.1);
    assert_eq!(bench.editor().drop_target(over), Some(number(&bench)));
    assert_eq!(bench.editor().drop_target(beside), None);
    assert_eq!(bench.editor().drop_target(Point::new(f64::NAN, 0.0)), None);
    bench.edit(|editor| editor.drop_images(vec![new.clone()], over));
    bench.rest();
    assert!(bench.added_objects().is_empty() && is_replaced(bench.change_to(1)));
    // And one given without a file.
    let mut bench = open_on(pieces());
    bench.click(IMAGE.0, IMAGE.1);
    bench.edit(|editor| editor.drop_image_bytes(b"\x89PNG".to_vec(), over));
    bench.rest();
    assert!(bench.added_objects().is_empty() && is_replaced(bench.change_to(1)));
}

#[test]
fn in_every_other_case_a_dropped_image_is_added() {
    let refused = |mut all: Vec<Piece>| {
        all[1].refused = vec![Refusal {
            action: Action::Replace,
            why: WhyNot::SharedMask,
        }];
        all
    };
    type Before = fn(&mut Bench);
    let cases: [(&str, Vec<Piece>, usize, Before); 6] = [
        ("not selected", pieces(), 1, |_| ()),
        ("two of them", pieces(), 2, |bench| {
            bench.click(IMAGE.0, IMAGE.1)
        }),
        ("it may not be", refused(pieces()), 1, |bench| {
            bench.click(IMAGE.0, IMAGE.1);
        }),
        ("something added is over it", pieces(), 1, |bench| {
            bench.rectangle((330.0, 210.0), (370.0, 250.0));
            bench.run(Command::OtherKind);
            bench.run(Command::Next);
        }),
        ("a line", pieces(), 1, |bench| {
            bench.select_line(LINE.0, LINE.1)
        }),
        ("a text is written", pieces(), 1, |bench| {
            bench.click(LINE.0, LINE.1)
        }),
    ];
    for (name, all, count, before) in cases {
        let mut bench = open_on(all);
        before(&mut bench);
        let added = bench.added_objects().len();
        let over = bench.at(IMAGE.0, IMAGE.1);
        let files = (0..count).map(|i| bench.new_image(&format!("{i}.png")));
        let files: Vec<PathBuf> = files.collect();
        if count == 1 {
            assert_eq!(bench.editor().drop_target(over), None, "{name}");
        }
        bench.edit(|editor| editor.drop_images(files, over));
        bench.run(Command::Escape);
        bench.rest();
        assert_eq!(bench.added_objects().len(), added + count, "{name}");
        assert!(!is_replaced(bench.change_to(1)), "{name}");
    }
}

/// A scan, with the lines that a program has read in it: they are in the way of a click, not of an image.
#[test]
fn a_whole_page_that_is_selected_is_replaced_too() {
    let mut all = vec![image(0, Rect::new(0.0, 0.0, 595.0, 842.0))];
    all.push(line(1, "Total 100", 100.0, 100.0));
    let mut bench = open_on(all);
    let over = bench.at(LINE.0, LINE.1);
    let page = bench.pointer(300.0, 500.0, NONE, 2);
    bench.edit(|editor| editor.press(page));
    bench.edit(|editor| editor.release(page));
    assert!(bench.editor().drop_target(over).is_some());
    let new = bench.new_image("new.png");
    bench.edit(|editor| editor.drop_images(vec![new], over));
    bench.rest();
    assert!(is_replaced(bench.change_to(0)));
}

/// A photo that the app turns into another form comes without its file.
#[test]
fn an_image_chosen_to_replace_can_come_as_bytes_and_a_pasted_one_is_added() {
    let bytes = || b"\x89PNG".to_vec();
    let mut bench = open_on(pieces());
    bench.click(IMAGE.0, IMAGE.1);
    bench.run(Command::ReplaceImage);
    bench.edit(|editor| editor.add_image_bytes(bytes(), None));
    bench.rest();
    assert!(bench.added_objects().is_empty() && is_replaced(bench.change_to(1)));

    // One with a place is not the one that was chosen.
    let mut bench = open_on(pieces());
    bench.click(IMAGE.0, IMAGE.1);
    bench.run(Command::ReplaceImage);
    let at = bench.at(100.0, 500.0);
    bench.edit(|editor| editor.add_image_bytes(bytes(), Some(at)));
    bench.rest();
    assert_eq!(bench.added_objects().len(), 1);

    // The person closes the window with the files, and pastes. Or pastes from the menu, over the image.
    for at in [None, Some(())] {
        let mut bench = open_on(pieces());
        bench.click(IMAGE.0, IMAGE.1);
        bench.run(Command::ReplaceImage);
        assert_eq!(bench.run_for(Command::Paste), Answer::Paste);
        let at = at.map(|()| bench.at(IMAGE.0, IMAGE.1));
        bench.edit(|editor| editor.add_image_bytes(bytes(), at));
        bench.rest();
        assert_eq!(bench.added_objects().len(), 1);
        assert!(!is_replaced(bench.change_to(1)));
    }
}

#[test]
fn the_menu_of_a_piece_has_the_clipboard_and_is_beside_it() {
    let mut bench = open_on(pieces());
    let at = bench.at(IMAGE.0, IMAGE.1);
    let commands = |menu: &ContextMenu| {
        let items = menu.entries.iter().filter_map(|entry| match entry {
            Entry::Item(item) => Some((item.command, item.is_enabled)),
            Entry::Line => None,
        });
        items.collect::<Vec<_>>()
    };
    let menu = bench.edit(|editor| editor.open_menu(Some(at)));
    for command in [Command::Cut, Command::Copy, Command::Paste] {
        assert!(commands(&menu).contains(&(command, true)), "{command:?}");
    }
    // With the key, wherever the window shows it.
    let menu = bench.edit(|editor| editor.open_menu(None));
    assert!((menu.at - at).length() < 1.0, "{:?}", menu.at);
    bench.select_line(LINE.0, LINE.1);
    let menu = bench.edit(|editor| editor.open_menu(None));
    let line = bench.at(136.0, 107.0);
    assert!((menu.at - line).length() < 1.0, "{:?}", menu.at);
}

#[test]
fn each_element_says_what_it_is() {
    let mut all = pieces();
    all.push(image(2, Rect::new(0.0, 0.0, 595.0, 842.0)));
    let PieceKind::Picture(picture) = &all[2].kind else {
        panic!()
    };
    assert!(picture.is_page);
    let mut bench = open_on(all);
    bench.rectangle((100.0, 400.0), (200.0, 450.0));
    bench.write(100.0, 500.0, "ciao");
    bench.run(Command::Escape);
    let new = bench.new_image("new.png");
    let at = bench.at(300.0, 700.0);
    bench.edit(|editor| editor.add_images(vec![new], Some(at)));
    bench.rest();
    for (tool, y) in [(Tool::Highlight, 560.0), (Tool::Ink, 600.0)] {
        bench.edit(|editor| editor.choose_tool(tool));
        bench.drag((20.0, y), (60.0, y + 20.0));
    }
    let objects = bench.editor().objects();
    let kinds: Vec<ObjectKind> = objects.iter().map(|one| one.kind).collect();
    use ObjectKind::*;
    for kind in [
        Shape,
        Text,
        Image,
        Highlight,
        Drawing,
        Line,
        Picture,
        PagePicture,
    ] {
        let count = kinds.iter().filter(|one| **one == kind).count();
        assert_eq!(count, 1, "{kind:?} in {kinds:?}");
    }
    // What is written in is of the same kind.
    bench.edit(|editor| editor.choose_tool(Tool::Select));
    let line = objects.iter().find(|one| one.kind == Line).unwrap().id;
    bench.edit(|editor| editor.focus(line));
    bench.run(Command::EditText);
    let writing = bench.editor().objects().into_iter();
    let mut writing = writing.filter(|one| one.is_writing);
    assert_eq!(writing.next().map(|one| one.kind), Some(Line));
}

/// An app holds a paste for as long as it is so, and looks again only when it is told to.
#[test]
fn a_copy_on_its_way_is_known_and_so_is_its_end() {
    let copy = |bench: &mut Bench| {
        bench.click(IMAGE.0, IMAGE.1);
        assert!(!bench.editor().is_copying());
        bench.desk.edit(|editor| editor.run(Command::Copy));
        assert!(bench.desk.edit(Editor::copy).flatten().is_none());
        assert!(bench.editor().is_copying());
        bench.desk.take_changes();
    };
    let ended = |bench: &mut Bench| {
        !bench.editor().is_copying() && bench.desk.take_changes().contains(Changes::EDITOR)
    };
    let mut bench = open_on(pieces());
    copy(&mut bench);
    bench.settle();
    assert!(bench.editor().is_copying(), "the app has not taken it");
    bench.desk.take_changes();
    assert!(bench.desk.edit(Editor::copy).flatten().is_some());
    assert!(ended(&mut bench));

    // The engine cannot draw it.
    let mut bench = open_on(pieces());
    bench.service.says().loses_alone = true;
    copy(&mut bench);
    bench.settle();
    assert!(ended(&mut bench));

    // A text is copied after it.
    let mut bench = open_on(pieces());
    copy(&mut bench);
    bench.desk.edit(|editor| editor.focus(ObjectId(1 << 63)));
    bench.desk.take_changes();
    bench.desk.edit(|editor| editor.run(Command::Copy));
    assert!(ended(&mut bench));

    // The file is another one: there is no answer at all.
    let mut bench = open_on(pieces());
    copy(&mut bench);
    bench.service.says().is_changed = true;
    bench.settle();
    assert!(ended(&mut bench));
}
