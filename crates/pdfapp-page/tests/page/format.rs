use pdfapp_page::*;

use crate::object;

/// A list saved by the first version of the format: it must be read for ever.
const SAVED: &str = include_str!("saved-1.json");

fn everything() -> EditFile {
    let place = Rect::new(10.5, 20.0, 310.0, 60.0);
    let stroke = Stroke {
        color: Color(0xff, 0x00, 0x7f),
        width: 1.1,
    };
    let zigzag: Vec<Point> = (0..5)
        .map(|i| Point::new(f64::from(i) * 7.3, f64::from(i % 2) * 11.1))
        .collect();
    let mut turned = object(1, place, Content::Text(TextBox::new("One\n\"two\" è €")));
    turned.placement.angle = 12.3;
    turned.opacity = 0.3;
    let mut other = object(
        2,
        place,
        Content::Text(TextBox {
            font: Family::Mono,
            bold: true,
            italic: true,
            size: 9.7,
            color: Color(1, 2, 3),
            align: Align::Right,
            line_spacing: 1.25,
            ..TextBox::new("")
        }),
    );
    other.page = PageKey(41);
    let shape = |kind, stroke, fill| Content::Shape(Shape { kind, stroke, fill });
    let words = Quad(
        [(20.0, 20.0), (90.0, 22.0), (90.0, 34.0), (20.0, 32.0)].map(|(x, y)| Point::new(x, y)),
    );
    let page = PageKey(0);
    EditFile {
        images: vec!["stamp.png".into(), "firma.jpg".into()],
        edits: EditList::new(vec![
            turned,
            other,
            object(3, place, Content::Image(ImageRef(0))),
            Object::highlight(ObjectId(4), page, &[words], Color::HIGHLIGHT).unwrap(),
            object(5, place, shape(ShapeKind::Rectangle, Some(stroke), None)),
            object(
                6,
                place,
                shape(ShapeKind::Ellipse, None, Some(Color(9, 9, 9))),
            ),
            object(7, place, shape(ShapeKind::Line, Some(stroke), None)),
            object(8, place, shape(ShapeKind::Arrow, Some(stroke), None)),
            Object::ink(
                ObjectId(9),
                page,
                std::slice::from_ref(&zigzag),
                stroke,
                0.5,
            )
            .unwrap(),
            Object::signature(ObjectId(10), page, &[zigzag], stroke, 0.5).unwrap(),
            object(11, place, Content::Signature(Signature::Image(ImageRef(1)))),
        ]),
    }
}

#[test]
fn what_is_written_is_read_back_equal() {
    let file = everything();
    assert_eq!(EditFile::from_json(&file.to_json()), Ok(file.clone()));
    // Between the app and the worker the list goes alone.
    let json = serde_json::to_string(&file.edits).unwrap();
    assert_eq!(serde_json::from_str::<EditList>(&json).unwrap(), file.edits);
}

#[test]
fn numbers_are_read_back_to_the_last_digit() {
    let mut list = EditList::default();
    let mut seed = 1_u64;
    for id in 1..500 {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let number = (seed >> 11) as f64 / 1e12 + 0.02;
        let mut one = object(
            id,
            Rect::new(0.0, 0.0, number, 1.0),
            Content::Image(ImageRef(0)),
        );
        one.placement.center.x = number;
        list.objects.push(one);
    }
    let json = serde_json::to_string(&list).unwrap();
    assert_eq!(serde_json::from_str::<EditList>(&json).unwrap(), list);
}

#[test]
fn a_list_already_saved_is_still_read_and_written_the_same() {
    let file = EditFile::from_json(SAVED).unwrap();
    assert_eq!(file, everything());
    // Git gives Windows its own ends of line.
    assert_eq!(file.to_json().trim(), SAVED.replace("\r\n", "\n").trim());
}

#[test]
fn the_shortest_objects_take_the_usual_values() {
    let file = EditFile::from_json(
        r#"{"version": 1, "objects": [
            {"page": 3, "placement": {"center": {"x": 1, "y": 2}, "size": {"width": 3, "height": 4}},
             "content": {"text": {"text": "a"}}},
            {"page": 1, "placement": {"center": {"x": 1, "y": 2}, "size": {"width": 3, "height": 4}},
             "content": {"highlight": {}}}]}"#,
    )
    .unwrap();
    let [text, highlight] = &file.edits.objects[..] else {
        panic!()
    };
    assert_eq!(text.page, PageKey(2));
    assert_eq!(text.opacity, 1.0);
    assert_eq!(text.content, Content::Text(TextBox::new("a")));
    let Content::Highlight(highlight) = &highlight.content else {
        panic!()
    };
    assert_eq!(highlight.quads, [Rect::new(0.0, 0.0, 1.0, 1.0).into()]);
}

fn refused(json: &str) -> String {
    EditFile::from_json(json).unwrap_err().to_string()
}

fn with(content: &str) -> String {
    format!(
        r#"{{"version": 1, "objects": [{{"page": 1, "placement": {{"center": {{"x": 1, "y": 2}}, "size": {{"width": 3, "height": 4}}}}, "content": {content}}}]}}"#
    )
}

#[test]
fn another_version_is_refused_before_looking_at_the_rest() {
    let later = r#"{"originals": [{"stream": 3}], "objects": [{"new": 1}], "version": 2}"#;
    assert_eq!(
        refused(later),
        "version 2 of the list is not supported, only 1 is"
    );
    assert!(refused(r#"{"version": 1.5, "objects": []}"#).starts_with("version 1.5 "));
    assert!(refused(r#"{"objects": []}"#).contains("missing field `version`"));
    let alone = serde_json::from_str::<EditList>(r#"{"version": 2, "objects": []}"#);
    assert!(alone.unwrap_err().to_string().contains("version 2"));
}

#[test]
fn unknown_fields_are_refused_by_place_with_the_known_ones() {
    let error = refused("{\n  \"version\": 1,\n  \"objects\": [],\n  \"originals\": []\n}");
    assert_eq!(
        error,
        "line 4, column 13: unknown field, expected one of `version`, `images`, `objects`, `changes`"
    );
    for (content, known) in [
        (r#"{"text": {"text": "a", "colour": "red"}}"#, "`color`"),
        (r#"{"video": 1}"#, "`image`"),
        (r#"{"shape": {"kind": "star"}}"#, "`ellipse`"),
        (
            r##"{"highlight": {"color": "#ffffff", "z": 1}}"##,
            "`quads`",
        ),
        (
            r#"{"ink": {"strokes": [], "width": 1, "cap": "round"}}"#,
            "`strokes`",
        ),
        (r#"{"signature": {"digital": 1}}"#, "`drawn`"),
    ] {
        let error = refused(&with(content));
        assert!(
            error.contains("unknown") && error.contains(known),
            "{error}"
        );
    }
}

#[test]
fn values_that_make_no_sense_are_refused() {
    for (content, reason) in [
        (r#"{"text": {"text": "a", "color": "red"}}"#, "#rrggbb"),
        (r##"{"text": {"text": "a", "color": "#12345"}}"##, "#rrggbb"),
        (
            r#"{"text": {"text": "a", "size": 0}}"#,
            "content.text.size must be between",
        ),
        (
            r#"{"text": {"text": "a", "size": 1e999}}"#,
            "number out of range",
        ),
        (
            r#"{"shape": {"kind": "line"}}"#,
            "content.shape.stroke must not be empty",
        ),
        (
            r#"{"highlight": {"quads": [[[0, 0], [90, 0], [90, 1], [0, 1]]]}}"#,
            "between 0 and 1",
        ),
        (
            r#"{"ink": {"strokes": [[]], "width": 1}}"#,
            "must not be empty",
        ),
        (
            r#"{"image": 0}"#,
            "not one of the images given, which are 0",
        ),
        (r#"{"image": -1}"#, r#"its place in "images", from 0"#),
        (r#"{"image": "a.png"}"#, r#"its place in "images", from 0"#),
        (r#"{}"#, r#""content" has one of "text", "image""#),
        (
            r#"{"image": 0, "highlight": {}}"#,
            r#""content" has one of "text", "image""#,
        ),
        (
            r#"{"signature": {}}"#,
            r#"a signature has "drawn" or "image""#,
        ),
    ] {
        let error = refused(&with(content));
        assert!(error.contains(reason), "{error}");
    }
    assert!(refused("[1]").contains("an object with \"version\" and \"objects\""));
    let zero = with(r#"{"highlight": {}}"#).replace(r#""page": 1"#, r#""page": 0"#);
    assert!(refused(&zero).contains("numbered from 1"));
}

#[test]
fn an_error_never_repeats_what_someone_wrote() {
    let secret = r#"Mario `Rossi`, expected "secret"#;
    let secret = serde_json::to_string(secret).unwrap();
    let mut texts: Vec<String> = [
        r#"{"text": {"text": "a", "size": @}}"#,
        r#"{"text": @}"#,
        r#"{"text": {"text": "a", "color": @}}"#,
        r#"{"text": {"text": "a", "bold": @}}"#,
        r#"{"text": {"text": "a", "font": @}}"#,
        r#"{"text": {"text": "a", "align": @}}"#,
        r#"{"text": {"text": "a", @: 1}}"#,
        r#"{"text": {"text": @, "size": -1}}"#,
        r#"{@: 1}"#,
        r#"@"#,
        r#"[@]"#,
        r#"{"image": @}"#,
        r#"{"shape": {"kind": @}}"#,
        r#"{"highlight": {"quads": @}}"#,
        r#"{"highlight": {"quads": [[@]]}}"#,
        r#"{"ink": {"strokes": [[[@, 1]]], "width": 1}}"#,
        r#"{"signature": @}"#,
        r#"{"signature": {@: 1}}"#,
    ]
    .iter()
    .map(|content| with(&content.replace('@', &secret)))
    .collect();
    let object = with(r#"{"highlight": {}}"#);
    for (from, to) in [
        (r#""page": 1"#, r#""page": @"#),
        (r#""page": 1"#, r#""page": 1, @: 1"#),
        (r#""version": 1"#, r#""version": @"#),
        (r#""version": 1"#, r#""version": 1, @: 1"#),
        (r#""version": 1"#, r#""version": 1, "images": @"#),
        (r#"{"x": 1, "y": 2}"#, "@"),
        (r#"{"x": 1, "y": 2}"#, r#"{"x": 1, "y": 2, @: 1}"#),
    ] {
        assert!(object.contains(from));
        texts.push(object.replace(from, &to.replace('@', &secret)));
    }
    for json in texts {
        // As a file, and as what goes between the app and the worker.
        let alone = serde_json::from_str::<EditList>(&json).unwrap_err();
        for error in [refused(&json), alone.to_string()] {
            assert!(
                !error.contains("Rossi") && !error.contains("secret"),
                "{error}"
            );
            assert!(
                error.contains("line 1") || error.contains("object 1"),
                "{error}"
            );
        }
    }
}

#[test]
fn a_line_can_be_written_with_its_ends() {
    let arrow = r##"{"shape": {"kind": "arrow", "stroke": {"color": "#000000", "width": 2}}}"##;
    let box_ = r#"{"center": {"x": 1, "y": 2}, "size": {"width": 3, "height": 4}}"#;
    let ends = r#"{"from": {"x": 100, "y": 200}, "to": {"x": 300, "y": 50}}"#;
    let json = with(arrow).replace(box_, ends);
    let file = EditFile::from_json(&json).unwrap();
    let object = &file.edits.objects[0];
    let shown: Vec<Point> = handles(object, 1.0).into_iter().map(|(_, at)| at).collect();
    for (at, expected) in shown.iter().zip([(100.0, 200.0), (300.0, 50.0)]) {
        assert!((at.x - expected.0).hypot(at.y - expected.1) < 1e-9);
    }
    // It is written in the other way, and it is the same.
    assert!(file.to_json().contains("center"));
    assert_eq!(EditFile::from_json(&file.to_json()).unwrap(), file);

    let on_a_highlight = with(r#"{"highlight": {}}"#).replace(box_, ends);
    assert!(refused(&on_a_highlight).contains(r#"only a line or an arrow is placed with "from""#));
    for half in [
        r#"{"from": {"x": 100, "y": 200}}"#,
        r#"{"center": {"x": 100, "y": 200}, "from": {"x": 1, "y": 2}, "to": {"x": 3, "y": 4}}"#,
        r#"{"size": {"width": 3, "height": 4}}"#,
        "{}",
    ] {
        let error = refused(&with(arrow).replace(box_, half));
        assert!(
            error.contains(r#"a placement has "center" and "size", or"#),
            "{error}"
        );
    }
    let nowhere = r#"{"from": {"x": 1, "y": 2}, "to": {"x": 1, "y": 2}}"#;
    assert!(refused(&with(arrow).replace(box_, nowhere)).contains("size.width must be between"));
}

#[test]
fn a_list_that_is_too_large_is_refused() {
    let place = Rect::new(0.0, 0.0, 9.0, 9.0);
    let one = |id: usize, content| object(id as u64, place, content);
    let many = |count: usize| {
        EditList::new(
            (1..=count)
                .map(|id| one(id, Content::Image(ImageRef(0))))
                .collect(),
        )
    };
    assert_eq!(many(MAX_OBJECTS).validate(), Ok(()));
    let error = many(MAX_OBJECTS + 1).validate().unwrap_err();
    assert_eq!(error.to_string(), "the list has more than 10000 objects");

    let texts = |count: usize| {
        let text = || Content::Text(TextBox::new("\u{1}".repeat(MAX_TEXT)));
        EditList::new((1..=count).map(|id| one(id, text())).collect())
    };
    let most = MAX_CONTENT / MAX_TEXT;
    assert_eq!(texts(most).validate(), Ok(()));
    let error = texts(most + 1).validate().unwrap_err();
    assert_eq!(error, EditsError::TooMuchContent { max: MAX_CONTENT });

    // The longest list that is valid can still be saved and read.
    let point = Point::new(0.123_456_789_012_345_67, 0.987_654_321_098_765_4);
    let strokes = |id| {
        let ink = Ink {
            strokes: vec![vec![point; MAX_POINTS]],
            color: Color::BLACK,
            width: 1.0,
        };
        one(id, Content::Ink(ink))
    };
    let edits = EditList::new((1..=MAX_CONTENT / MAX_POINTS).map(strokes).collect());
    let json = EditFile {
        images: Vec::new(),
        edits,
    }
    .to_json();
    assert!(json.len() < MAX_JSON, "{}", json.len());
    assert!(EditFile::from_json(&json).is_ok());
    let error = EditFile::from_json(&" ".repeat(MAX_JSON + 1)).unwrap_err();
    assert_eq!(error, EditsError::JsonTooLong { max: MAX_JSON });
}

#[test]
fn an_object_that_cannot_be_used_is_not_made() {
    let (id, page) = (ObjectId(0), PageKey(0));
    let stroke = Stroke {
        color: Color::BLACK,
        width: 1.0,
    };
    let ink = |points: Vec<Point>| Object::ink(id, page, &[points], stroke, 0.0).map(|_| ());
    assert_eq!(ink(vec![Point::new(1.0, 1.0)]), Ok(()));
    let problem = |points| ink(points).unwrap_err().problem;
    assert_eq!(problem(vec![]), Problem::Empty);
    assert!(matches!(
        problem(vec![Point::new(f64::NAN, 1.0)]),
        Problem::NotBetween { .. }
    ));
    assert!(matches!(
        problem(vec![Point::new(1e9, 1.0)]),
        Problem::NotBetween { .. }
    ));
    let endless = (0..=MAX_POINTS).map(|i| Point::new((i % 2) as f64, (i % 997) as f64));
    assert_eq!(
        problem(endless.collect()),
        Problem::TooLong { max: MAX_POINTS }
    );
}

#[test]
fn a_mistake_in_the_json_has_a_kind_that_can_be_told_in_any_language() {
    let kind = |json: &str| match EditFile::from_json(json) {
        Err(EditsError::Json { problem, .. }) => problem,
        other => panic!("{json}: {other:?}"),
    };
    let names = |names: &[&str]| -> Vec<String> { names.iter().map(|&n| n.into()).collect() };
    let page = |value: &str| {
        let one = with(r#"{"image": 0}"#);
        assert!(one.contains("\"page\": 1"), "{one}");
        kind(&one.replacen("\"page\": 1", &format!("\"page\": {value}"), 1))
    };
    for value in ["1.5", "\"1\"", "0", "-1", "null"] {
        assert_eq!(page(value), JsonProblem::Page, "{value}");
    }
    assert_eq!(kind("{"), JsonProblem::Syntax);
    assert_eq!(kind("not json"), JsonProblem::Syntax);
    assert_eq!(
        kind("[1]"),
        JsonProblem::NotAnObject(names(&["version", "objects"]))
    );
    let text = |fields: &str| kind(&with(&format!(r#"{{"text": {{{fields}}}}}"#)));
    assert_eq!(text(""), JsonProblem::Missing("text".into()));
    assert_eq!(text(r#""text": 3"#), JsonProblem::NotAText);
    assert_eq!(text(r#""text": "a", "size": "b""#), JsonProblem::NotANumber);
    assert_eq!(text(r#""text": "a", "bold": 1"#), JsonProblem::NotAFlag);
    assert_eq!(text(r#""text": "a", "color": "red""#), JsonProblem::Color);
    assert_eq!(
        text(r#""text": "a", "text": "b""#),
        JsonProblem::Twice("text".into())
    );
    let fonts = names(&["sans", "serif", "mono"]);
    assert_eq!(
        text(r#""text": "a", "font": "Arial""#),
        JsonProblem::Unknown(fonts)
    );
    let image = |value: &str| kind(&with(&format!(r#"{{"image": {value}}}"#)));
    assert_eq!(image("\"a.png\""), JsonProblem::Image);
}
