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
fn unknown_fields_are_refused_by_name_and_place() {
    let error = refused("{\n  \"version\": 1,\n  \"objects\": [],\n  \"originals\": []\n}");
    assert!(
        error.starts_with("line 4, column 13: unknown field `originals`"),
        "{error}"
    );
    for (content, name) in [
        (r#"{"text": {"text": "a", "colour": "red"}}"#, "colour"),
        (r#"{"video": 1}"#, "video"),
        (r#"{"shape": {"kind": "star"}}"#, "star"),
        (r##"{"highlight": {"color": "#ffffff", "z": 1}}"##, "`z`"),
        (
            r#"{"ink": {"strokes": [], "width": 1, "cap": "round"}}"#,
            "cap",
        ),
        (r#"{"signature": {"digital": 1}}"#, "digital"),
    ] {
        let error = refused(&with(content));
        assert!(error.contains("unknown") && error.contains(name), "{error}");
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
        (r#"{"image": -1}"#, "expected u32"),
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
    for content in [
        r#"{"text": {"text": "a", "size": "very secret, expected nothing"}}"#,
        r#"{"text": "very secret"}"#,
        r#"{"text": {"text": "a", "color": "very secret"}}"#,
        r#"{"text": {"text": "a", "bold": "very secret"}}"#,
        r#""very secret" "#,
        r#"{"text": {"text": "very secret", "size": -1}}"#,
    ] {
        let json = with(content);
        let error = refused(&json);
        // The name of a kind of object or of a field is said: it is what has to be corrected.
        if content.starts_with('{') {
            assert!(!error.contains("secret"), "{error}");
        }
    }
}
