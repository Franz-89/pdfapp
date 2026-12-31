//! What is already on a page: where it is, how it is taken, what is changed of it.

use pdfapp_page::*;

use crate::object;

fn refuse(piece: &mut Piece, action: Action) {
    let why = WhyNot::SharedMask;
    piece.refused.push(Refusal { action, why });
}

/// Of letters 12 points tall, 9 over the baseline and 3 below.
pub fn line(index: u32, start: Point, width: f64, angle: f64) -> Piece {
    let turn = Matrix::rotation(angle);
    let corners = [(0.0, -9.0), (width, -9.0), (width, 3.0), (0.0, 3.0)];
    Piece {
        id: id(index),
        quad: Quad(corners.map(|(x, y)| turn.apply(Point::new(x, y)) + start)),
        kind: PieceKind::Line(Line {
            text: "Total 100".into(),
            size: 12.0,
            is_one_size: true,
            color: Some(Color::BLACK),
            is_one_color: true,
            is_cut: false,
            start,
            angle,
        }),
        refused: Vec::new(),
    }
}

pub fn id(index: u32) -> PieceId {
    PieceId {
        page: PageKey(0),
        index,
    }
}

fn picture(index: u32, quad: Quad) -> Piece {
    Piece {
        id: id(index),
        quad,
        kind: PieceKind::Picture(Picture {
            pixels: (400, 200),
            whole: quad,
            is_page: false,
            is_shaped: false,
        }),
        refused: Vec::new(),
    }
}

fn scan(index: u32) -> Piece {
    let mut piece = picture(index, Rect::new(0.0, 0.0, 600.0, 800.0).into());
    let PieceKind::Picture(picture) = &mut piece.kind else {
        unreachable!()
    };
    picture.is_page = true;
    piece
}

fn near(a: Point, b: Point) -> bool {
    (a - b).length() < 1e-6
}

fn all_near(a: Quad, b: Quad) -> bool {
    a.0.iter().zip(b.0).all(|(&a, b)| near(a, b))
}

fn placed(center: (f64, f64), size: (f64, f64), angle: f64) -> Placement {
    Placement {
        center: Point::new(center.0, center.1),
        size: Size::new(size.0, size.1),
        angle,
    }
}

fn to_picture(placement: Placement) -> To {
    To::Picture(PictureChange {
        placement,
        image: None,
    })
}

// --- The list ------------------------------------------------------------------------------------

pub const CHANGES: &str = r##"{
  "version": 1,
  "images": ["new.png"],
  "objects": [],
  "changes": [
    {"piece": {"page": 1, "index": 0}, "was": {"line": "Mario"}, "to": "gone"},
    {"piece": {"page": 1, "index": 4}, "was": {"line": "Total 100"},
     "to": {"line": {"text": "Total 120", "moved": {"x": 3, "y": -4}, "scale": 1.5, "color": "#ff0000"}}},
    {"piece": {"page": 2, "index": 0}, "was": {"line": "a"}, "to": {"line": {}}},
    {"piece": {"page": 2, "index": 4}, "was": {"picture": [400, 200]},
     "to": {"picture": {"placement": {"center": {"x": 100, "y": 50}, "size": {"width": 80, "height": 40}, "angle": 90}, "image": 0}}}
  ]
}"##;

fn read(json: &str) -> Result<EditFile, EditsError> {
    EditFile::from_json(json)
}

#[test]
fn changes_are_read_and_written_back() {
    let file = read(CHANGES).unwrap();
    let [gone, line, same, picture] = &file.edits.changes[..] else {
        panic!()
    };
    assert_eq!(gone.to, To::Gone);
    assert_eq!(gone.was, Was::Line("Mario".into()));
    assert_eq!(line.piece, id(4));
    let expected = LineChange {
        text: Some("Total 120".into()),
        moved: Point::new(3.0, -4.0),
        scale: 1.5,
        color: Some(Color(255, 0, 0)),
    };
    assert_eq!(line.to, To::Line(expected));
    assert_eq!(same.to, To::Line(LineChange::default()));
    assert_eq!(same.piece.page, PageKey(1));
    let To::Picture(change) = &picture.to else {
        panic!()
    };
    assert_eq!(change.image, Some(ImageRef(0)));
    assert_eq!(change.placement.angle, 90.0);

    assert_eq!(read(&file.to_json()), Ok(file.clone()));
    let alone = serde_json::to_string(&file.edits).unwrap();
    assert_eq!(
        serde_json::from_str::<EditList>(&alone).unwrap(),
        file.edits
    );
}

#[test]
fn a_list_without_changes_is_written_as_before() {
    let file = EditFile::default();
    assert!(!file.to_json().contains("changes"));
    assert!(
        !serde_json::to_string(&file.edits)
            .unwrap()
            .contains("changes")
    );
    assert_eq!(EditList::VERSION, 1);
}

fn one(was: &str, to: &str) -> String {
    let change = format!(r#"{{"piece":{{"page":1,"index":7}},"was":{was},"to":{to}}}"#);
    let error = read(&format!(
        r#"{{"version":1,"objects":[],"changes":[{change}]}}"#
    ));
    error.unwrap_err().to_string()
}

#[test]
fn changes_that_make_no_sense_are_refused() {
    const LINE: &str = r#"{"line":"Mario"}"#;
    let line = |fields: &str| one(LINE, &format!(r#"{{"line":{{{fields}}}}}"#));
    assert_eq!(
        line(r#""scale":0"#),
        "change 1: to.line.scale must be between 0.001 and 1000"
    );
    assert_eq!(
        line(r#""moved":{"x":0,"y":1e300}"#),
        "change 1: to.line.moved.y must be between -1000000 and 1000000"
    );
    assert_eq!(
        line(r#""text":"""#),
        "change 1: to.line.text must not be empty"
    );
    for text in [r"a\nb", r"a\tb", r"\u0000", r"\u2028"] {
        let error = line(&format!(r#""text":"{text}""#));
        assert_eq!(
            error,
            "change 1: to.line.text must be one line, without tabs and control characters"
        );
    }
    let long = "a".repeat(MAX_LINE_TEXT + 1);
    assert_eq!(
        line(&format!(r#""text":"{long}""#)),
        "change 1: to.line.text is longer than 10000"
    );
    let picture =
        r#"{"picture":{"placement":{"center":{"x":1,"y":1},"size":{"width":0,"height":1}}}}"#;
    assert_eq!(
        one(r#"{"picture":[1,1]}"#, picture),
        "change 1: placement.size.width must be between 0.01 and 1000000"
    );
    for (was, to) in [
        (LINE, picture.replace(":0,", ":1,")),
        (r#"{"picture":[1,1]}"#, r#"{"line":{}}"#.to_owned()),
    ] {
        assert_eq!(
            one(was, &to),
            "change 1: to is about another kind of thing than \"was\""
        );
    }
    assert_eq!(
        one(r#"{"picture":[0,1]}"#, r#""gone""#),
        "change 1: was.picture must not be empty"
    );
}

#[test]
fn a_piece_is_changed_once() {
    let line = line(3, Point::new(50.0, 50.0), 60.0, 0.0);
    let twice = vec![Change::new(&line, To::Gone), Change::new(&line, To::Gone)];
    let error = EditList::default().with_changes(twice).validate();
    assert_eq!(
        error.unwrap_err().to_string(),
        "change 2: piece is already changed by another one of the list"
    );
    // The same place on another page is another piece.
    let mut other = Change::new(&line, To::Gone);
    other.piece.page = PageKey(1);
    let both = vec![Change::new(&line, To::Gone), other];
    assert_eq!(EditList::default().with_changes(both).validate(), Ok(()));
}

#[test]
fn too_many_changes_are_refused_and_their_words_count() {
    let change = |index: usize, text: usize| Change {
        piece: id(index as u32),
        was: Was::Line("a".repeat(text)),
        to: To::Gone,
    };
    let list = |count: usize, text: usize| {
        let changes = (0..count).map(|index| change(index, text)).collect();
        EditList::default().with_changes(changes).validate()
    };
    assert_eq!(list(MAX_CHANGES, 1), Ok(()));
    assert_eq!(
        list(MAX_CHANGES + 1, 1),
        Err(EditsError::TooManyChanges { max: MAX_CHANGES })
    );
    assert_eq!(list(10, MAX_CONTENT / 10), Ok(()));
    assert_eq!(
        list(11, MAX_CONTENT / 10),
        Err(EditsError::TooMuchContent { max: MAX_CONTENT })
    );
}

#[test]
fn a_new_picture_must_be_among_the_images() {
    let error = read(&CHANGES.replace(r#""image": 0"#, r#""image": 1"#)).unwrap_err();
    assert_eq!(
        error.to_string(),
        "change 4: to.picture.image is not one of the images given, which are 1"
    );
}

#[test]
fn what_a_document_says_is_never_shown() {
    let secret = "hunter2";
    let mut piece = line(0, Point::new(9.0, 9.0), 60.0, 0.0);
    let PieceKind::Line(text) = &mut piece.kind else {
        unreachable!()
    };
    text.text = secret.into();
    let change = LineChange {
        text: Some(secret.into()),
        ..LineChange::default()
    };
    let list = EditList::default().with_changes(vec![Change::new(&piece, To::Line(change))]);
    assert!(!format!("{piece:?} {list:?}").contains(secret));
    for json in [
        r#"{"was":{"line":"hunter2"},"to":"hunter2"}"#,
        r#"{"hunter2":1}"#,
        r#"{"was":{"hunter2":1}}"#,
        r#"{"was":"hunter2"}"#,
        r#"{"to":{"line":{"hunter2":1}}}"#,
        r#"{"to":{"line":{"scale":"hunter2"}}}"#,
    ] {
        let json = format!(r#"{{"version":1,"objects":[],"changes":[{json}]}}"#);
        let error = read(&json).unwrap_err();
        assert!(!format!("{error} {error:?}").contains(secret), "{error}");
    }
}

#[test]
fn a_change_is_only_about_the_piece_it_was_made_for() {
    let piece = line(3, Point::new(50.0, 50.0), 60.0, 0.0);
    let change = Change::new(&piece, To::Gone);
    assert!(change.is_about(&piece));
    let mut other = piece.clone();
    let PieceKind::Line(text) = &mut other.kind else {
        unreachable!()
    };
    text.text.push('0');
    assert!(!change.is_about(&other));
    assert!(!change.is_about(&line(4, Point::new(50.0, 50.0), 60.0, 0.0)));
}

#[test]
fn a_piece_accepts_only_what_can_be_done_with_it() {
    let mut piece = line(0, Point::new(50.0, 50.0), 60.0, 0.0);
    let line = |change: LineChange| To::Line(change);
    let same = LineChange::default;
    let text = line(LineChange {
        text: Some("a".into()),
        ..same()
    });
    let moved = line(LineChange {
        moved: Point::new(1.0, 0.0),
        ..same()
    });
    let larger = line(LineChange {
        scale: 2.0,
        ..same()
    });
    let red = line(LineChange {
        color: Some(Color(255, 0, 0)),
        ..same()
    });
    for to in [&text, &moved, &larger, &red, &To::Gone] {
        assert!(piece.accepts(to));
    }
    refuse(&mut piece, Action::Retype);
    refuse(&mut piece, Action::Restyle);
    let accepted = [&text, &moved, &larger, &red, &To::Gone].map(|to| piece.accepts(to));
    assert_eq!(accepted, [false, true, false, true, true]);
    assert!(!piece.accepts(&to_picture(placed((9.0, 9.0), (9.0, 9.0), 0.0))));

    let mut picture = picture(1, Rect::new(10.0, 10.0, 30.0, 20.0).into());
    refuse(&mut picture, Action::Turn);
    let there = picture.placement().unwrap();
    let elsewhere = Placement {
        center: Point::new(0.0, 0.0),
        ..there
    };
    assert!(picture.accepts(&to_picture(elsewhere)));
    assert!(!picture.accepts(&to_picture(Placement {
        angle: 9.0,
        ..there
    })));
    let larger = to_picture(Placement {
        size: Size::new(40.0, 20.0),
        ..there
    });
    assert!(picture.accepts(&larger));
    refuse(&mut picture, Action::Resize);
    assert!(!picture.accepts(&larger));
    // A new image has its own proportions.
    let square = picture.new_picture(None, ImageRef(0), (9, 9)).unwrap();
    assert!(picture.accepts(&To::Picture(square)));
    refuse(&mut picture, Action::Move);
    assert!(picture.accepts(&to_picture(there)));
    assert!(!picture.accepts(&to_picture(elsewhere)));
}

#[test]
fn the_reason_depends_on_what_is_tried() {
    let mut words = line(0, Point::new(50.0, 50.0), 60.0, 0.0);
    words.refused = [
        (Action::Retype, WhyNot::RightToLeft),
        (Action::Retype, WhyNot::UnknownLetters),
        (Action::Recolor, WhyNot::ColoredLetters),
    ]
    .map(|(action, why)| Refusal { action, why })
    .into();
    assert_eq!(words.why_not(Action::Retype), Some(WhyNot::RightToLeft));
    assert_eq!(words.why_not(Action::Recolor), Some(WhyNot::ColoredLetters));
    assert_eq!(words.why_not(Action::Move), None);
    use Action::*;
    let all = [
        Retype, Restyle, Recolor, Move, Resize, Turn, Replace, Delete,
    ];
    let may = |piece: &Piece| all.map(|action| piece.may(action));
    let expected = [false, true, false, true, false, false, false, true];
    assert_eq!(may(&words), expected);
    // What cannot be taken away cannot be written again.
    words.refused = vec![Refusal {
        action: Action::Delete,
        why: WhyNot::TextIsCrop,
    }];
    assert_eq!(words.why_not(Action::Retype), Some(WhyNot::TextIsCrop));
    assert!(!words.may(Action::Retype) && words.may(Action::Move));
    let picture = picture(1, Rect::new(10.0, 10.0, 30.0, 20.0).into());
    let expected = [false, false, false, true, true, true, true, true];
    assert_eq!(may(&picture), expected);
}

#[test]
fn the_pieces_of_a_page_are_checked_when_they_are_read() {
    let words = |index| line(index, Point::new(50.0, 50.0), 60.0, 0.0);
    let mut pieces = Pieces {
        pieces: vec![scan(0), words(2), words(7)],
        is_complete: false,
    };
    let read = |pieces: &Pieces| {
        let json = serde_json::to_string(pieces).unwrap();
        serde_json::from_str::<Pieces>(&json)
    };
    assert_eq!(read(&pieces).unwrap(), pieces);
    assert_eq!(pieces.find(id(2)), Some(&words(2)));
    assert_eq!(pieces.find(id(3)), None);
    let changes: [fn(&mut Pieces); 6] = [
        |all| all.pieces.swap(1, 2),
        |all| all.pieces[2].id.index = 2,
        |all| all.pieces[2].id.page = PageKey(1),
        |all| all.pieces[1].quad.0[3].x = 1e300,
        |all| all.pieces[1].quad.0[3].x = f64::NAN,
        |all| {
            let PieceKind::Picture(picture) = &mut all.pieces[0].kind else {
                unreachable!()
            };
            picture.pixels.1 = 0;
        },
    ];
    let right = pieces.clone();
    for change in changes {
        change(&mut pieces);
        assert!(pieces.validate().is_err());
        assert!(read(&pieces).is_err());
        pieces = right.clone();
    }
}

// --- Where a piece is ----------------------------------------------------------------------------

#[test]
fn the_box_of_a_picture_is_upright_however_its_corners_are_listed() {
    let corners = Quad::from(Rect::new(100.0, 100.0, 180.0, 140.0)).0;
    for first in 0..4 {
        for is_mirrored in [false, true] {
            let mut quad = corners;
            quad.rotate_left(first);
            if is_mirrored {
                quad.reverse();
            }
            let found = picture(0, Quad(quad)).placement().unwrap();
            let expected = placed((140.0, 120.0), (80.0, 40.0), 0.0);
            assert!(all_near(found.corners(), expected.corners()), "{found:?}");
        }
    }
    let turned = placed((140.0, 120.0), (80.0, 40.0), 30.0);
    let found = picture(0, turned.corners()).placement().unwrap();
    assert!(all_near(found.corners(), turned.corners()), "{found:?}");
}

#[test]
fn a_moved_picture_goes_where_its_box_goes() {
    // Slanted, as nothing that a person adds can be.
    let slanted = Quad(
        [(20.0, 0.0), (120.0, 0.0), (100.0, 50.0), (0.0, 50.0)].map(|(x, y)| Point::new(x, y)),
    );
    let piece = picture(0, slanted);
    let start = piece.placement().unwrap();
    let to = |placement| piece.to_page(&to_picture(placement)).unwrap();
    for p in slanted.0 {
        assert!(near(to(start).apply(p), p));
    }
    let twice = Placement {
        center: start.center + Point::new(5.0, 7.0),
        size: Size::new(start.size.width * 2.0, start.size.height * 2.0),
        angle: start.angle + 90.0,
    };
    let moved = to(twice);
    assert!(near(moved.apply(start.center), twice.center));
    let corner = moved.apply(slanted.0[0]) - twice.center;
    let was = slanted.0[0] - start.center;
    assert!(near(corner, Point::new(-was.y, was.x) * 2.0));
}

#[test]
fn a_line_grows_from_its_left_end_on_the_baseline() {
    let start = Point::new(100.0, 200.0);
    for angle in [0.0, 90.0, 33.0] {
        let piece = line(0, start, 60.0, angle);
        let change = To::Line(LineChange {
            moved: Point::new(5.0, 6.0),
            scale: 2.0,
            ..LineChange::default()
        });
        let to_page = piece.to_page(&change).unwrap();
        assert!(near(to_page.apply(start), Point::new(105.0, 206.0)));
        let spot = piece.spot(Some(&change), None).unwrap();
        let expected = piece.quad.0.map(|p| to_page.apply(p));
        assert!(all_near(spot.quad, Quad(expected)), "{angle}");
        assert_eq!(spot.placement.angle, angle);
        // With other letters it is as wide as they are.
        let wider = piece.spot(Some(&change), Some(300.0)).unwrap();
        assert!((wider.placement.size.width - 300.0).abs() < 1e-9);
        assert!(near(wider.quad.0[0], spot.quad.0[0]));
    }
    assert_eq!(line(0, start, 60.0, 0.0).spot(Some(&To::Gone), None), None);
}

#[test]
fn the_picture_of_a_piece_is_put_where_the_piece_goes() {
    let piece = line(0, Point::new(100.0, 200.0), 60.0, 0.0);
    let change = To::Line(LineChange {
        moved: Point::new(10.0, 0.0),
        ..LineChange::default()
    });
    let place = Rect::new(90.0, 180.0, 170.0, 210.0);
    let to_page = piece.bitmap_to_page(&change, place).unwrap();
    assert!(near(
        to_page.apply(Point::new(0.0, 0.0)),
        Point::new(100.0, 180.0)
    ));
    assert!(near(
        to_page.apply(Point::new(1.0, 1.0)),
        Point::new(180.0, 210.0)
    ));
    assert_eq!(piece.bitmap_to_page(&To::Gone, place), None);
}

#[test]
fn a_piece_drawn_alone_is_all_in_its_place() {
    let words = line(0, Point::new(100.0, 200.0), 60.0, 0.0);
    let place = words.drawn_place().unwrap();
    assert_eq!(place, Rect::new(94.0, 185.0, 166.0, 209.0));
    let image = Rect::new(10.0, 10.0, 30.0, 20.0);
    assert_eq!(picture(1, image.into()).drawn_place(), Some(image));
    let flat = Rect::new(10.0, 10.0, 30.0, 10.0);
    let size = picture(1, flat.into()).drawn_place().unwrap().size();
    assert!(size.width > 0.0 && size.height > 0.0);
    let nowhere = Quad([Point::new(f64::NAN, 0.0); 4]);
    assert_eq!(picture(1, nowhere).drawn_place(), None);
}

#[test]
fn moving_adds_to_what_was_changed_before() {
    let piece = line(0, Point::new(100.0, 200.0), 60.0, 0.0);
    let once = piece.moved(None, Point::new(3.0, 4.0)).unwrap();
    let twice = piece.moved(Some(&once), Point::new(-1.0, 0.0)).unwrap();
    let expected = LineChange {
        moved: Point::new(2.0, 4.0),
        ..LineChange::default()
    };
    assert_eq!(twice, To::Line(expected));
    let far = piece.moved(Some(&twice), Point::new(1e300, 0.0)).unwrap();
    assert_eq!(Change::new(&piece, far).validate(), Ok(()));
    assert_eq!(piece.moved(Some(&To::Gone), Point::new(1.0, 1.0)), None);

    let picture = picture(1, Rect::new(10.0, 10.0, 30.0, 20.0).into());
    let To::Picture(moved) = picture.moved(None, Point::new(5.0, 5.0)).unwrap() else {
        panic!()
    };
    assert_eq!(moved.placement.center, Point::new(25.0, 20.0));
    assert_eq!(moved.placement.size, Size::new(20.0, 10.0));
}

#[test]
fn a_new_picture_is_whole_in_the_place_of_the_old_one() {
    let mut piece = picture(0, Rect::new(100.0, 100.0, 180.0, 140.0).into());
    let square = piece.new_picture(None, ImageRef(2), (50, 50)).unwrap();
    assert_eq!(square.image, Some(ImageRef(2)));
    assert_eq!(square.placement, placed((140.0, 120.0), (40.0, 40.0), 0.0));
    // Changed again, it does not become smaller each time.
    let wide = piece.new_picture(Some(&square), ImageRef(3), (100, 50));
    assert_eq!(
        wide.unwrap().placement,
        placed((140.0, 120.0), (80.0, 40.0), 0.0)
    );
    let draws = square.draw();
    let [Draw::Image { image, to_page, .. }] = &draws[..] else {
        panic!()
    };
    assert_eq!(*image, ImageRef(2));
    assert!(near(
        to_page.apply(Point::new(1.0, 0.0)),
        Point::new(160.0, 100.0)
    ));

    // Cropped as a circle: the new one fills it.
    let PieceKind::Picture(old) = &mut piece.kind else {
        unreachable!()
    };
    old.is_shaped = true;
    let square = piece.new_picture(None, ImageRef(2), (50, 50)).unwrap();
    assert_eq!(square.placement, placed((140.0, 120.0), (80.0, 40.0), 0.0));
    for pixels in [(0, 9), (9, 0)] {
        assert_eq!(piece.new_picture(None, ImageRef(2), pixels), None);
    }
}

// --- The pointer ---------------------------------------------------------------------------------

fn spots(pieces: &[Piece]) -> Vec<Spot> {
    pieces.iter().filter_map(|p| p.spot(None, None)).collect()
}

const NOTHING: Selected = Selected::Objects(&[]);

fn taken_on(page: u32, pieces: &[Piece], x: f64, y: f64) -> Option<PageHit> {
    let (none, at): (&[Object], _) = (&[], Point::new(x, y));
    let spots = spots(pieces);
    hit_page(none, &spots, PageKey(page), NOTHING, at, 3.0, &Fonts::new())
}

fn taken(pieces: &[Piece], x: f64, y: f64) -> Option<PageHit> {
    taken_on(0, pieces, x, y)
}

#[test]
fn the_smallest_piece_is_taken_and_the_page_itself_last() {
    let small = picture(1, Rect::new(100.0, 100.0, 200.0, 200.0).into());
    let large = picture(2, Rect::new(50.0, 50.0, 300.0, 300.0).into());
    let words = line(3, Point::new(110.0, 150.0), 60.0, 0.0);
    let mut pieces = vec![scan(0), small, large, words];
    for _ in 0..2 {
        assert_eq!(taken(&pieces, 120.0, 148.0), Some(PageHit::Piece(id(3))));
        assert_eq!(taken(&pieces, 120.0, 190.0), Some(PageHit::Piece(id(1))));
        assert_eq!(taken(&pieces, 60.0, 60.0), Some(PageHit::Piece(id(2))));
        assert_eq!(taken(&pieces, 500.0, 60.0), Some(PageHit::WholePage(id(0))));
        // Near something small, not exactly on it.
        assert_eq!(taken(&pieces, 302.0, 60.0), Some(PageHit::Piece(id(2))));
        assert_eq!(taken(&pieces, 700.0, 60.0), None);
        pieces.reverse();
    }
    assert_eq!(taken_on(1, &pieces, 60.0, 60.0), None);
}

#[test]
fn of_two_equal_pieces_the_one_above_is_taken() {
    let place = Rect::new(100.0, 100.0, 200.0, 200.0);
    let pieces = [picture(0, place.into()), picture(1, place.into())];
    assert_eq!(taken(&pieces, 150.0, 150.0), Some(PageHit::Piece(id(1))));
}

#[test]
fn a_turned_line_is_taken_where_it_is_seen() {
    let pieces = [line(0, Point::new(100.0, 100.0), 100.0, 90.0)];
    assert_eq!(taken(&pieces, 100.0, 180.0), Some(PageHit::Piece(id(0))));
    assert_eq!(taken(&pieces, 180.0, 100.0), None);
}

#[test]
fn what_a_person_added_comes_before_what_was_there() {
    let fonts = Fonts::new();
    let pieces = [picture(0, Rect::new(100.0, 100.0, 120.0, 120.0).into())];
    let added = object(
        7,
        Rect::new(0.0, 0.0, 400.0, 400.0),
        Content::Image(ImageRef(0)),
    );
    let find = |objects: &[Object], x: f64| {
        let at = Point::new(x, 110.0);
        hit_page(
            objects,
            &spots(&pieces),
            PageKey(0),
            NOTHING,
            at,
            3.0,
            &fonts,
        )
    };
    let object = Some(PageHit::Object(ObjectId(7)));
    assert_eq!(find(std::slice::from_ref(&added), 110.0), object);
    // Also when it is only near.
    let mut beside = added;
    beside.placement = Placement::new(Rect::new(0.0, 0.0, 99.0, 400.0));
    assert_eq!(find(std::slice::from_ref(&beside), 101.0), object);
    assert_eq!(find(&[beside], 110.0), Some(PageHit::Piece(id(0))));
}

#[test]
fn a_picture_has_the_handles_of_an_added_image() {
    let place = Rect::new(100.0, 100.0, 200.0, 180.0);
    let piece = picture(0, place.into());
    let spot = piece.spot(None, None).unwrap();
    let added = object(1, place, Content::Image(ImageRef(0)));
    assert_eq!(piece_handles(&spot, 4.0), handles(&added, 4.0));
    for (handle, at) in piece_handles(&spot, 4.0) {
        // Also under an object: what is selected is what the person is working on.
        let over = [object(2, place.grown(50.0), Content::Image(ImageRef(0)))];
        let (selected, page) = (Selected::Piece(id(0)), PageKey(0));
        let found = hit_page(
            &over,
            std::slice::from_ref(&spot),
            page,
            selected,
            at,
            4.0,
            &Fonts::new(),
        );
        assert_eq!(found, Some(PageHit::Handle(handle)));
        for keep in [false, true] {
            let to = at + Point::new(13.0, 21.0);
            assert_eq!(
                resize_picture(&spot.placement, handle, to, keep),
                resize(&added, handle, to, keep)
            );
        }
    }
}

#[test]
fn a_line_has_one_handle_that_scales_it() {
    let start = Point::new(100.0, 100.0);
    for angle in [0.0, 60.0] {
        let piece = line(0, start, 60.0, angle);
        let spot = piece.spot(None, None).unwrap();
        let [(Handle::BottomRight, corner)] = piece_handles(&spot, 3.0)[..] else {
            panic!()
        };
        assert!(near(corner, piece.quad.0[2]));
        let to = start + (corner - start) * 1.5;
        let scale = scale_line(&spot, to);
        assert!((scale - 1.5).abs() < 1e-9);
        // Again, from where it is now.
        let change = To::Line(LineChange {
            scale,
            ..LineChange::default()
        });
        let spot = piece.spot(Some(&change), None).unwrap();
        assert!((scale_line(&spot, start + (corner - start) * 0.5) - 0.5).abs() < 1e-9);
        // It cannot vanish, or turn over.
        let least = scale_line(&spot, start - (corner - start));
        assert!(least > 0.0 && least < 0.2, "{least}");
        assert_eq!(scale_line(&spot, Point::new(f64::NAN, 0.0)), scale);
    }
}

#[test]
fn a_piece_that_cannot_change_has_no_handles() {
    for mut piece in [
        line(0, Point::new(100.0, 100.0), 60.0, 0.0),
        picture(0, Rect::new(100.0, 100.0, 200.0, 180.0).into()),
    ] {
        for action in [Action::Restyle, Action::Resize] {
            refuse(&mut piece, action);
        }
        let handles = |piece: &Piece| piece_handles(&piece.spot(None, None).unwrap(), 3.0);
        // An image can still be turned.
        let left = handles(&piece);
        assert!(left.iter().all(|(handle, _)| *handle == Handle::Rotate));
        assert_eq!(left.len(), usize::from(piece.picture().is_some()));
        refuse(&mut piece, Action::Turn);
        assert_eq!(handles(&piece), []);
    }
}

#[test]
fn a_piece_dragged_out_of_the_page_can_be_taken_again() {
    let page = Size::new(600.0, 800.0);
    let place = placed((900.0, 400.0), (100.0, 50.0), 0.0).corners();
    let by = keep_quad_on_page(place, page, 10.0);
    assert!(near(by, Point::new(-260.0, 0.0)), "{by:?}");
    let inside = placed((300.0, 400.0), (100.0, 50.0), 30.0).corners();
    assert_eq!(keep_quad_on_page(inside, page, 10.0), Point::default());
    let nowhere = Quad([Point::new(f64::NAN, 0.0); 4]);
    assert_eq!(keep_quad_on_page(nowhere, page, 10.0), Point::default());
}
