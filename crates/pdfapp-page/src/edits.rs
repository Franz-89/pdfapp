//! The list of what was added to a document and changed in it, and its JSON form. See the documentation of the crate
//! for the format.

use std::collections::HashSet;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, de};

use crate::changes::Change;
use crate::geometry::{Point, Quad};
use crate::object;
use crate::object::{
    Content, DrawnSignature, Highlight, ImageRef, Ink, Object, ObjectId, Placement, Shape,
    Signature, Stroke, TextBox,
};

/// How far from the corner of the page something can be, and how large, in points: 350 meters.
/// The largest page is 14,400 units, usually of a point.
pub const MAX_LENGTH: f64 = 1_000_000.0;
/// The smallest side of a box, in points.
pub const MIN_LENGTH: f64 = 0.01;
/// The largest size of a font and width of a line, in points.
pub const MAX_THICKNESS: f64 = 10_000.0;
/// The longest text of a box, in bytes: letters that are not of the English alphabet take two or
/// more. [`TextBox::replace`] stops there and says it. An app that keeps the text in a field of the
/// system must stop there too.
pub const MAX_TEXT: usize = 100_000;
/// The most points in the lines of a drawing, and the most places of a highlight.
pub const MAX_POINTS: usize = 100_000;

/// The longest new text of a line of the original page, in bytes.
pub const MAX_LINE_TEXT: usize = 10_000;
/// How many times smaller or larger a line of the original page can become.
pub const MIN_SCALE: f64 = 0.001;
pub const MAX_SCALE: f64 = 1000.0;

/// The most objects of a list.
pub const MAX_OBJECTS: usize = 10_000;
/// The most changes of a list.
pub const MAX_CHANGES: usize = 10_000;
/// The largest list: the bytes of all its texts, those that were there before a change too, and the
/// points of all its drawings and highlights.
pub const MAX_CONTENT: usize = 1_000_000;
/// The longest JSON of a list, in bytes. Every list that is valid is shorter.
pub const MAX_JSON: usize = 128 << 20;

/// Everything added to a document and changed in it. It is always applied to the original, from the
/// start: saving twice does not add twice.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct EditList {
    /// The format of the JSON. Always [`EditList::VERSION`] here: other ones are refused.
    pub version: u32,
    /// From the one at the back to the one at the front.
    pub objects: Vec<Object>,
    /// Of what was already there: at most one for each piece. Their order does not matter.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<Change>,
}

/// What is in the JSON, before looking at whether it makes sense.
#[derive(Deserialize)]
#[serde(
    deny_unknown_fields,
    expecting = "an object with \"version\" and \"objects\""
)]
struct SavedList {
    version: u32,
    objects: Vec<Object>,
    #[serde(default)]
    changes: Vec<Change>,
}

impl<'de> Deserialize<'de> for EditList {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<EditList, D::Error> {
        let saved = SavedList::deserialize(deserializer)
            .map_err(|error| de::Error::custom(without_typed_text(&error.to_string())))?;
        EditList::try_from(saved).map_err(de::Error::custom)
    }
}

impl TryFrom<SavedList> for EditList {
    type Error = EditsError;

    fn try_from(saved: SavedList) -> Result<EditList, EditsError> {
        let mut list = EditList {
            version: saved.version,
            objects: saved.objects,
            changes: saved.changes,
        };
        list.number();
        list.validate()?;
        Ok(list)
    }
}

impl Default for EditList {
    fn default() -> EditList {
        EditList::new(Vec::new())
    }
}

impl EditList {
    /// The only version there is. A new kind of edit goes in a new field of the list, left out when
    /// empty: lists without it are written as before, and the lists already saved are still read.
    /// The version changes only for the lists that a program of today would apply wrongly.
    pub const VERSION: u32 = 1;

    pub fn new(objects: Vec<Object>) -> EditList {
        EditList {
            version: EditList::VERSION,
            objects,
            changes: Vec::new(),
        }
    }

    pub fn with_changes(self, changes: Vec<Change>) -> EditList {
        EditList { changes, ..self }
    }

    /// An identifier that no object has.
    pub fn free_id(&self) -> ObjectId {
        let highest = self.objects.iter().map(|object| object.id.0).max();
        match highest.unwrap_or(0).checked_add(1) {
            Some(id) => ObjectId(id),
            None => {
                let used: HashSet<u64> = self.objects.iter().map(|object| object.id.0).collect();
                let free = (1..).find(|id| !used.contains(id));
                ObjectId(free.expect("a list is shorter than all the numbers"))
            }
        }
    }

    /// Gives an identifier to the objects without one.
    fn number(&mut self) {
        let mut used: HashSet<u64> = self.objects.iter().map(|object| object.id.0).collect();
        let mut next = 1;
        for object in &mut self.objects {
            if object.id.0 == 0 {
                while !used.insert(next) {
                    next += 1;
                }
                object.id = ObjectId(next);
            }
        }
    }

    /// Whether everything in the list can be drawn and written. A list that was read already is.
    pub fn validate(&self) -> Result<(), EditsError> {
        if self.version != EditList::VERSION {
            return Err(EditsError::Version(self.version.into()));
        }
        if self.objects.len() > MAX_OBJECTS {
            return Err(EditsError::TooManyObjects { max: MAX_OBJECTS });
        }
        if self.changes.len() > MAX_CHANGES {
            return Err(EditsError::TooManyChanges { max: MAX_CHANGES });
        }
        let added: usize = self.objects.iter().map(|o| o.content.amount()).sum();
        let changed: usize = self.changes.iter().map(Change::amount).sum();
        if added + changed > MAX_CONTENT {
            return Err(EditsError::TooMuchContent { max: MAX_CONTENT });
        }
        let mut ids = HashSet::new();
        for (index, object) in self.objects.iter().enumerate() {
            object
                .validate()
                .map_err(|invalid| EditsError::Object { index, invalid })?;
            if !ids.insert(object.id) {
                let invalid = Invalid::new("id", Problem::AlreadyUsed);
                return Err(EditsError::Object { index, invalid });
            }
        }
        let mut pieces = HashSet::new();
        for (index, change) in self.changes.iter().enumerate() {
            change
                .validate()
                .map_err(|invalid| EditsError::Change { index, invalid })?;
            if !pieces.insert(change.piece) {
                let invalid = Invalid::new("piece", Problem::ChangedTwice);
                return Err(EditsError::Change { index, invalid });
            }
        }
        Ok(())
    }

    /// Whether the images it uses are among the `given` ones.
    pub fn validate_images(&self, given: usize) -> Result<(), EditsError> {
        for (index, object) in self.objects.iter().enumerate() {
            if let Some(image) = object.content.image()
                && image.0 as usize >= given
            {
                let invalid = Invalid::new("content.image", Problem::NoSuchImage { given });
                return Err(EditsError::Object { index, invalid });
            }
        }
        for (index, change) in self.changes.iter().enumerate() {
            if change
                .image()
                .is_some_and(|image| image.0 as usize >= given)
            {
                let invalid = Invalid::new("to.picture.image", Problem::NoSuchImage { given });
                return Err(EditsError::Change { index, invalid });
            }
        }
        Ok(())
    }
}

/// A list as a person writes it in a file: the images it uses are named there too.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EditFile {
    /// Their paths, for whoever opens them: a relative one starts from the folder of the JSON file,
    /// not from where the command is run. [`ImageRef`] counts along this list.
    pub images: Vec<String>,
    pub edits: EditList,
}

#[derive(Serialize)]
struct WrittenFile<'a> {
    version: u32,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    images: &'a [String],
    objects: &'a [Object],
    #[serde(skip_serializing_if = "<[Change]>::is_empty")]
    changes: &'a [Change],
}

#[derive(Deserialize)]
#[serde(
    deny_unknown_fields,
    expecting = "an object with \"version\" and \"objects\""
)]
struct SavedFile {
    version: u32,
    #[serde(default)]
    images: Vec<String>,
    objects: Vec<Object>,
    #[serde(default)]
    changes: Vec<Change>,
}

/// Only this is looked at first: a list of a later version has fields unknown here, and what must
/// be said is that the version is.
#[derive(Deserialize)]
#[serde(expecting = "an object with \"version\" and \"objects\"")]
struct OnlyVersion {
    version: Option<serde_json::Number>,
}

impl EditFile {
    pub fn from_json(json: &str) -> Result<EditFile, EditsError> {
        if json.len() > MAX_JSON {
            return Err(EditsError::JsonTooLong { max: MAX_JSON });
        }
        let first: OnlyVersion = serde_json::from_str(json).map_err(EditsError::json)?;
        if let Some(version) = first.version
            && version.as_u64() != Some(EditList::VERSION.into())
        {
            return Err(EditsError::Version(version));
        }
        let saved: SavedFile = serde_json::from_str(json).map_err(EditsError::json)?;
        let edits = EditList::try_from(SavedList {
            version: saved.version,
            objects: saved.objects,
            changes: saved.changes,
        })?;
        edits.validate_images(saved.images.len())?;
        Ok(EditFile {
            images: saved.images,
            edits,
        })
    }

    pub fn to_json(&self) -> String {
        let written = WrittenFile {
            version: self.edits.version,
            images: &self.images,
            objects: &self.edits.objects,
            changes: &self.edits.changes,
        };
        serde_json::to_string_pretty(&written).expect("these types always have a JSON form")
    }
}

/// Why a list was refused. The text is for developers, and never repeats what is written in the
/// list, except the number of a version: it says where to look.
#[derive(Clone, Debug, PartialEq)]
pub enum EditsError {
    /// Not JSON, or a field that is missing, unknown or of another kind.
    Json {
        line: usize,
        column: usize,
        /// For developers.
        reason: String,
        /// For who shows it in the language of the person.
        problem: JsonProblem,
    },
    /// Written for another version of the format: the number found.
    Version(serde_json::Number),
    JsonTooLong {
        max: usize,
    },
    TooManyObjects {
        max: usize,
    },
    TooManyChanges {
        max: usize,
    },
    /// The texts and the drawings of the list are too much together: see [`MAX_CONTENT`].
    TooMuchContent {
        max: usize,
    },
    /// The object at this place of the list, from 0, cannot be used.
    Object {
        index: usize,
        invalid: Invalid,
    },
    /// The change at this place of the list, from 0, cannot be made.
    Change {
        index: usize,
        invalid: Invalid,
    },
}

/// What is wrong in the JSON of a list. The names are those of the format, never what was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JsonProblem {
    /// It is not JSON from there on.
    Syntax,
    Missing(String),
    /// A field or a kind that does not exist: those that do.
    Unknown(Vec<String>),
    Twice(String),
    /// A value of another kind.
    NotANumber,
    NotAWholeNumber,
    NotAText,
    NotAFlag,
    NotAList,
    /// An object with these fields.
    NotAnObject(Vec<String>),
    Page,
    Image,
    Color,
    Placement,
    /// Another value that cannot be there.
    Value,
}

impl JsonProblem {
    /// From the message of serde, which has no other form.
    fn of(message: &str) -> JsonProblem {
        let known = [
            (object::PAGE_NUMBER, JsonProblem::Page),
            (object::IMAGE_PLACE, JsonProblem::Image),
            (object::COLOR_CODE, JsonProblem::Color),
            (object::PLACEMENT_FIELDS, JsonProblem::Placement),
        ];
        if let Some((_, problem)) = known.into_iter().find(|(text, _)| *text == message) {
            return problem;
        }
        let named = |text: &str, mark: char| -> Vec<String> {
            text.split(mark)
                .skip(1)
                .step_by(2)
                .map(Into::into)
                .collect()
        };
        let first = |text| named(text, '`').into_iter().next().unwrap_or_default();
        if message.starts_with("missing field ") {
            return JsonProblem::Missing(first(message));
        }
        if message.starts_with("duplicate field ") {
            return JsonProblem::Twice(first(message));
        }
        let expected = message
            .rsplit_once(", expected ")
            .map(|(_, expected)| expected);
        let is_about = |start: &str| message.starts_with(start);
        match expected {
            Some(expected) if is_about("unknown ") => JsonProblem::Unknown(named(expected, '`')),
            Some(expected) if is_about("invalid ") => match expected {
                "f32" | "f64" => JsonProblem::NotANumber,
                "u8" | "u32" | "u64" | "usize" => JsonProblem::NotAWholeNumber,
                "a string" => JsonProblem::NotAText,
                "a boolean" => JsonProblem::NotAFlag,
                "a sequence" => JsonProblem::NotAList,
                _ if expected.contains('"') => JsonProblem::NotAnObject(named(expected, '"')),
                _ => JsonProblem::Value,
            },
            _ if is_about("invalid type") || is_about("invalid value") => JsonProblem::Value,
            _ => JsonProblem::Syntax,
        }
    }
}

impl EditsError {
    fn json(error: serde_json::Error) -> EditsError {
        let (line, column) = (error.line(), error.column());
        let reason = error.to_string();
        let position = format!(" at line {line} column {column}");
        let reason = reason.strip_suffix(&position).unwrap_or(&reason);
        EditsError::Json {
            line,
            column,
            reason: without_typed_text(reason),
            problem: JsonProblem::of(reason),
        }
    }
}

/// The message of serde without the words found in the file, such as "unknown field `Mario Rossi`,
/// expected one of `text`, `size`" or "invalid type: string "Mario Rossi", expected f64".
fn without_typed_text(message: &str) -> String {
    let start = [
        ("unknown field ", "unknown field, "),
        ("unknown variant ", "unknown value, "),
        ("invalid ", ""),
    ];
    let known = start.iter().find(|(start, _)| message.starts_with(start));
    match (known, message.rsplit_once(", expected ")) {
        (Some((_, instead)), Some((_, expected))) => format!("{instead}expected {expected}"),
        // Its own messages on what is not JSON, such as "invalid number", repeat nothing.
        (Some((_, instead)), None) if message.contains(['`', '"']) => format!("{instead}not known"),
        _ => message.to_owned(),
    }
}

impl fmt::Display for EditsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditsError::Json {
                line,
                column,
                reason,
                ..
            } => write!(f, "line {line}, column {column}: {reason}"),
            EditsError::Version(found) => write!(
                f,
                "version {found} of the list is not supported, only {} is",
                EditList::VERSION
            ),
            EditsError::JsonTooLong { max } => {
                write!(f, "the list is longer than {max} bytes")
            }
            EditsError::TooManyObjects { max } => {
                write!(f, "the list has more than {max} objects")
            }
            EditsError::TooManyChanges { max } => {
                write!(f, "the list has more than {max} changes")
            }
            EditsError::TooMuchContent { max } => write!(
                f,
                "the texts and drawings of the list have more than {max} letters and points together"
            ),
            EditsError::Object { index, invalid } => {
                write!(f, "object {}: {invalid}", index + 1)
            }
            EditsError::Change { index, invalid } => {
                write!(f, "change {}: {invalid}", index + 1)
            }
        }
    }
}

impl std::error::Error for EditsError {}

/// The field of an object or of a change that cannot be used, and why.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Invalid {
    pub field: &'static str,
    pub problem: Problem,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Problem {
    /// Also for what is not a number.
    NotBetween {
        min: f64,
        max: f64,
    },
    Empty,
    TooLong {
        max: usize,
    },
    AlreadyUsed,
    NoSuchImage {
        given: usize,
    },
    /// A line or an arrow has no inside to fill.
    NoInside,
    /// A piece of the original page has one change at most.
    ChangedTwice,
    /// A line of text cannot become an image, nor the reverse.
    OtherKind,
    /// The pieces of a page go from the back to the front, each once.
    NotInOrder,
    /// The text of a line has something in it that would divide it, or a control character.
    NotOneLine,
}

impl Invalid {
    pub(crate) fn new(field: &'static str, problem: Problem) -> Invalid {
        Invalid { field, problem }
    }
}

impl fmt::Display for Invalid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ", self.field)?;
        match self.problem {
            Problem::NotBetween { min, max } => write!(f, "must be between {min} and {max}"),
            Problem::Empty => write!(f, "must not be empty"),
            Problem::TooLong { max } => write!(f, "is longer than {max}"),
            Problem::AlreadyUsed => write!(f, "is already used by another object"),
            Problem::NoSuchImage { given } => {
                write!(f, "is not one of the images given, which are {given}")
            }
            Problem::NoInside => write!(f, "is not possible for a line or an arrow"),
            Problem::ChangedTwice => write!(f, "is already changed by another one of the list"),
            Problem::OtherKind => write!(f, "is about another kind of thing than \"was\""),
            Problem::NotInOrder => write!(f, "is not after the one before it"),
            Problem::NotOneLine => {
                write!(f, "must be one line, without tabs and control characters")
            }
        }
    }
}

impl std::error::Error for Invalid {}

pub(crate) fn between(field: &'static str, value: f64, min: f64, max: f64) -> Result<(), Invalid> {
    if (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(Invalid::new(field, Problem::NotBetween { min, max }))
    }
}

pub(crate) fn not_empty(field: &'static str, is_empty: bool) -> Result<(), Invalid> {
    if is_empty {
        Err(Invalid::new(field, Problem::Empty))
    } else {
        Ok(())
    }
}

pub(crate) fn at_most(field: &'static str, length: usize, max: usize) -> Result<(), Invalid> {
    if length > max {
        Err(Invalid::new(field, Problem::TooLong { max }))
    } else {
        Ok(())
    }
}

fn inside_the_box(field: &'static str, p: Point) -> Result<(), Invalid> {
    between(field, p.x, 0.0, 1.0)?;
    between(field, p.y, 0.0, 1.0)
}

impl Object {
    /// Whether it can be drawn and written. One that cannot is not drawn at all.
    pub fn validate(&self) -> Result<(), Invalid> {
        not_empty("id", self.id.0 == 0)?;
        self.validate_look()
    }

    /// The same for an object that has no number yet.
    pub(crate) fn validate_look(&self) -> Result<(), Invalid> {
        between("opacity", self.opacity.into(), 0.0, 1.0)?;
        let is_line = matches!(&self.content, Content::Shape(shape) if shape.kind.is_line());
        self.placement.validate(is_line)?;
        match &self.content {
            Content::Text(text) => text.validate(),
            Content::Image(_) | Content::Signature(Signature::Image(_)) => Ok(()),
            Content::Highlight(highlight) => highlight.validate(),
            Content::Shape(shape) => shape.validate(),
            Content::Ink(ink) => ink.validate(),
            Content::Signature(Signature::Drawn(drawn)) => drawn.validate(),
        }
    }
}

impl Content {
    /// Its part of [`MAX_CONTENT`].
    pub fn amount(&self) -> usize {
        let points = |strokes: &[Vec<Point>]| strokes.iter().map(Vec::len).sum();
        match self {
            Content::Text(text) => text.text.len(),
            Content::Highlight(highlight) => highlight.quads.len() * 4,
            Content::Ink(ink) => points(&ink.strokes),
            Content::Signature(Signature::Drawn(drawn)) => points(&drawn.strokes),
            Content::Image(_) | Content::Shape(_) | Content::Signature(Signature::Image(_)) => 0,
        }
    }

    pub fn image(&self) -> Option<ImageRef> {
        match self {
            Content::Image(image) | Content::Signature(Signature::Image(image)) => Some(*image),
            _ => None,
        }
    }
}

impl Placement {
    pub(crate) fn validate(&self, is_line: bool) -> Result<(), Invalid> {
        let Placement {
            center,
            size,
            angle,
        } = self;
        between("placement.center.x", center.x, -MAX_LENGTH, MAX_LENGTH)?;
        between("placement.center.y", center.y, -MAX_LENGTH, MAX_LENGTH)?;
        between("placement.size.width", size.width, MIN_LENGTH, MAX_LENGTH)?;
        let min = if is_line { 0.0 } else { MIN_LENGTH };
        between("placement.size.height", size.height, min, MAX_LENGTH)?;
        between("placement.angle", *angle, -MAX_LENGTH, MAX_LENGTH)
    }
}

impl TextBox {
    pub(crate) fn validate(&self) -> Result<(), Invalid> {
        at_most("content.text.text", self.text.len(), MAX_TEXT)?;
        between("content.text.size", self.size, MIN_LENGTH, MAX_THICKNESS)?;
        between("content.text.line_spacing", self.line_spacing, 0.1, 100.0)
    }
}

impl Highlight {
    fn validate(&self) -> Result<(), Invalid> {
        const FIELD: &str = "content.highlight.quads";
        not_empty(FIELD, self.quads.is_empty())?;
        at_most(FIELD, self.quads.len(), MAX_POINTS)?;
        let mut corners = self.quads.iter().flat_map(|Quad(corners)| corners);
        corners.try_for_each(|&p| inside_the_box(FIELD, p))
    }
}

impl Shape {
    fn validate(&self) -> Result<(), Invalid> {
        if self.kind.is_line() {
            not_empty("content.shape.stroke", self.stroke.is_none())?;
            if self.fill.is_some() {
                return Err(Invalid::new("content.shape.fill", Problem::NoInside));
            }
        }
        not_empty(
            "content.shape",
            self.stroke.is_none() && self.fill.is_none(),
        )?;
        match self.stroke {
            Some(Stroke { width, .. }) => between(
                "content.shape.stroke.width",
                width,
                MIN_LENGTH,
                MAX_THICKNESS,
            ),
            None => Ok(()),
        }
    }
}

fn validate_strokes(field: &'static str, strokes: &[Vec<Point>]) -> Result<(), Invalid> {
    not_empty(field, strokes.is_empty())?;
    at_most(field, strokes.iter().map(Vec::len).sum(), MAX_POINTS)?;
    for stroke in strokes {
        not_empty(field, stroke.is_empty())?;
        stroke.iter().try_for_each(|&p| inside_the_box(field, p))?;
    }
    Ok(())
}

impl Ink {
    fn validate(&self) -> Result<(), Invalid> {
        validate_strokes("content.ink.strokes", &self.strokes)?;
        between("content.ink.width", self.width, MIN_LENGTH, MAX_THICKNESS)
    }
}

impl DrawnSignature {
    fn validate(&self) -> Result<(), Invalid> {
        validate_strokes("content.signature.drawn.strokes", &self.strokes)?;
        let field = "content.signature.drawn.width";
        between(field, self.width, MIN_LENGTH, MAX_THICKNESS)?;
        if let Some(size) = self.drawn_size {
            let field = "content.signature.drawn.drawn_size";
            between(field, size.width, MIN_LENGTH, MAX_LENGTH)?;
            between(field, size.height, MIN_LENGTH, MAX_LENGTH)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Rect;
    use crate::object::{Color, PageKey, ShapeKind};

    fn shape(id: u64) -> Object {
        Object {
            id: ObjectId(id),
            page: PageKey(0),
            placement: Placement::new(Rect::new(10.0, 10.0, 110.0, 60.0)),
            opacity: 1.0,
            content: Content::Shape(Shape {
                kind: ShapeKind::Rectangle,
                stroke: None,
                fill: Some(Color(1, 2, 3)),
            }),
        }
    }

    #[test]
    fn objects_without_a_number_get_a_free_one() {
        let json = r##"{"version":1,"objects":[
            {"page":1,"placement":{"center":{"x":1,"y":1},"size":{"width":1,"height":1}},"content":{"highlight":{}}},
            {"id":1,"page":1,"placement":{"center":{"x":1,"y":1},"size":{"width":1,"height":1}},"content":{"highlight":{}}},
            {"page":1,"placement":{"center":{"x":1,"y":1},"size":{"width":1,"height":1}},"content":{"highlight":{}}}]}"##;
        let file = EditFile::from_json(json).unwrap();
        let ids: Vec<u64> = file.edits.objects.iter().map(|o| o.id.0).collect();
        assert_eq!(ids, [2, 1, 3]);
        assert_eq!(file.edits.free_id(), ObjectId(4));
    }

    #[test]
    fn a_free_number_is_found_also_after_the_last_one() {
        let list = EditList::new(vec![shape(u64::MAX), shape(1)]);
        assert_eq!(list.free_id(), ObjectId(2));
    }

    #[test]
    fn a_number_used_twice_is_refused() {
        let error = EditList::new(vec![shape(7), shape(7)]).validate();
        assert_eq!(
            error.unwrap_err().to_string(),
            "object 2: id is already used by another object"
        );
    }

    #[test]
    fn numbers_that_make_no_sense_are_refused() {
        for bad in [f64::NAN, f64::INFINITY, -f64::INFINITY, 1e300, -1e300] {
            type Change = fn(&mut Object, f64);
            let changes: [Change; 5] = [
                |o, v| o.placement.center.x = v,
                |o, v| o.placement.center.y = v,
                |o, v| o.placement.size.width = v,
                |o, v| o.placement.size.height = v,
                |o, v| o.placement.angle = v,
            ];
            for change in changes {
                let mut object = shape(1);
                change(&mut object, bad);
                assert!(object.validate().is_err(), "{object:?}");
            }
            let mut object = shape(1);
            object.opacity = bad as f32;
            assert!(object.validate().is_err());
        }
        let mut flat = shape(1);
        flat.placement.size.height = 0.0;
        assert!(flat.validate().is_err());
    }

    #[test]
    fn only_a_line_can_be_flat_and_it_has_no_inside() {
        let mut line = shape(1);
        line.placement.size.height = 0.0;
        line.content = Content::Shape(Shape {
            kind: ShapeKind::Arrow,
            stroke: Some(Stroke {
                color: Color::BLACK,
                width: 1.0,
            }),
            fill: None,
        });
        assert_eq!(line.validate(), Ok(()));
        let Content::Shape(shape) = &mut line.content else {
            unreachable!()
        };
        shape.fill = Some(Color::BLACK);
        assert_eq!(line.validate().unwrap_err().problem, Problem::NoInside);
    }

    #[test]
    fn a_shape_with_nothing_to_see_is_refused() {
        let mut nothing = shape(1);
        nothing.content = Content::Shape(Shape {
            kind: ShapeKind::Ellipse,
            stroke: None,
            fill: None,
        });
        assert_eq!(nothing.validate().unwrap_err().problem, Problem::Empty);
    }
}
