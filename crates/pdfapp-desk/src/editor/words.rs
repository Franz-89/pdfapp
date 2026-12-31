//! What the objects are called, for screen readers, and what is said after each action.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use pdfapp_page::{
    Content, Line, Object, ObjectId, PageKey, Piece, PieceKind, Quad, Rect, ShapeKind, To,
};

use super::Editor;
use super::existing::{number_of, piece_with};
use crate::words::counted;

/// What an element of a page is, for the role that a screen reader gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ObjectKind {
    /// Added by the person, as those up to [`ObjectKind::Signature`].
    Text,
    Image,
    /// A rectangle, an ellipse, a line or an arrow.
    Shape,
    /// By hand.
    Drawing,
    Highlight,
    /// Drawn by hand or an image.
    Signature,
    /// Of the document itself, as those that follow: a line of text.
    Line,
    Picture,
    /// An image as large as its page, such as a scan.
    PagePicture,
}

impl ObjectKind {
    fn of(object: &Object) -> ObjectKind {
        match &object.content {
            Content::Text(_) => ObjectKind::Text,
            Content::Image(_) => ObjectKind::Image,
            Content::Shape(_) => ObjectKind::Shape,
            Content::Ink(_) => ObjectKind::Drawing,
            Content::Highlight(_) => ObjectKind::Highlight,
            Content::Signature(_) => ObjectKind::Signature,
        }
    }

    fn of_piece(piece: &Piece) -> ObjectKind {
        match &piece.kind {
            PieceKind::Line(_) => ObjectKind::Line,
            PieceKind::Picture(picture) if picture.is_page => ObjectKind::PagePicture,
            PieceKind::Picture(_) => ObjectKind::Picture,
        }
    }

    /// It was already on the page, and nobody has added it.
    pub fn is_of_document(self) -> bool {
        matches!(
            self,
            ObjectKind::Line | ObjectKind::Picture | ObjectKind::PagePicture
        )
    }
}

/// An object as a screen reader needs it.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectView {
    pub id: ObjectId,
    pub kind: ObjectKind,
    pub page: PageKey,
    /// Such as "Text: Mario Rossi, page 1". When others on the page would have the same one, each has its
    /// number in the order of the page: "Rectangle 2, page 1". A text without words is "Text, page 1".
    pub name: String,
    /// Where it is in the window, also when it is out of sight.
    pub place: Rect,
    pub is_selected: bool,
    /// It is the text being written.
    pub is_writing: bool,
    /// A part of it is under a form field or an annotation.
    pub is_covered: bool,
}

/// What an object is called, before it is in words.
#[derive(PartialEq, Eq, Hash)]
enum Name {
    /// With what it says.
    Text(String),
    /// A line of the document, with what it says.
    Line(String),
    /// The key of a text.
    Kind(&'static str),
}

/// More of a text than this is not a name.
const LONGEST: usize = 60;

/// The start of a text, on one line. Only that is looked at: a text can be as long as a book.
pub(super) fn shortened(text: &str) -> String {
    let mut words = text.split_whitespace();
    let mut short = words.next().unwrap_or_default().chars();
    let mut start: String = short.by_ref().take(LONGEST).collect();
    let mut count = start.chars().count();
    let mut is_all = short.next().is_none();
    for word in words {
        let room = LONGEST.saturating_sub(count + 1);
        if !is_all || room == 0 {
            is_all = false;
            break;
        }
        start.push(' ');
        let mut letters = word.chars();
        start.extend(letters.by_ref().take(room));
        is_all = letters.next().is_none();
        count = start.chars().count();
    }
    if !is_all {
        start.push('…');
    }
    start
}

impl Editor {
    /// All that was added, in the order in which it is read: page by page, from above. Then the lines and
    /// the images of the document that are on the pages in sight, in the order in which they are painted.
    /// The focus goes through them in the same order.
    pub fn objects(&self) -> Vec<ObjectView> {
        let covered: HashSet<ObjectId> = self.covered().into_iter().collect();
        let selected: HashSet<ObjectId> = self.state.selected.iter().copied().collect();
        let writing_in = self.writing.as_ref().and_then(|writing| writing.line());
        let mut views: Vec<ObjectView> = Vec::new();
        // To tell apart those that would have the same name.
        let mut names: Vec<Name> = Vec::new();
        for object in self.in_reading_order() {
            let id = object.id;
            let object = self.now(object);
            names.push(self.name(&object));
            views.push(ObjectView {
                is_selected: selected.contains(&id),
                ..self.view_of(&object, covered.contains(&id))
            });
        }
        for page in self.view.visible().map(PageKey) {
            for piece in self.pieces_to_reach(page) {
                let writing = self.writing.as_ref();
                let writing = writing.filter(|writing| writing.line() == Some(piece.id));
                let quad = match writing {
                    Some(writing) => Some(writing.object.placement.corners()),
                    None => self.spot_now(piece).map(|spot| spot.quad),
                };
                let Some(quad) = quad else { continue };
                let to_window = self.view.to_window(page);
                let place = Rect::around(quad.0.map(|corner| to_window.apply(corner)));
                names.push(self.name_of(piece));
                views.push(ObjectView {
                    id: number_of(piece.id),
                    kind: ObjectKind::of_piece(piece),
                    page,
                    name: String::new(),
                    place: place.unwrap_or_default(),
                    is_selected: self.state.piece() == Some(piece.id),
                    is_writing: writing_in == Some(piece.id),
                    is_covered: false,
                });
            }
        }
        if let Some(writing) = self.writing.as_ref().filter(|_| writing_in.is_none()) {
            let object = Object {
                content: Content::Text(writing.typing.text_box().clone()),
                ..writing.object.clone()
            };
            let view = ObjectView {
                is_selected: selected.contains(&object.id),
                ..self.view_of(&object, false)
            };
            let name = self.name(&object);
            match views.iter().position(|other| other.id == view.id) {
                Some(place) => (views[place], names[place]) = (view, name),
                None => {
                    views.push(view);
                    names.push(name);
                }
            }
        }
        let mut same: HashMap<(PageKey, &Name), Vec<usize>> = HashMap::new();
        for (place, name) in names.iter().enumerate() {
            let key = (views[place].page, name);
            same.entry(key).or_default().push(place);
        }
        for ((page, name), places) in same {
            for (number, &place) in (1..).zip(&places) {
                let number = (places.len() > 1).then_some(number);
                views[place].name = self.name_in_words(name, number, page);
            }
        }
        views
    }

    /// All that a line of the document or a text box says now, also while it is written: the value for a screen
    /// reader. The name in [`Editor::objects`] has only the start of it. `None` for what has no text.
    pub fn words_of(&self, id: ObjectId) -> Option<String> {
        if let Some(piece) = piece_with(id) {
            let piece = self.piece(piece)?;
            return self.words_now(piece, piece.line()?);
        }
        let writing = self.writing.as_ref();
        if let Some(writing) = writing.filter(|writing| writing.object.id == id) {
            return Some(writing.typing.text().to_owned());
        }
        match &self.state.find(id)?.content {
            Content::Text(text) => Some(text.text.clone()),
            _ => None,
        }
    }

    /// `None` when the line is no longer there.
    fn words_now(&self, piece: &Piece, line: &Line) -> Option<String> {
        match self.to_now(piece)? {
            To::Line(change) => Some(change.text.unwrap_or_else(|| line.text.clone())),
            _ => None,
        }
    }

    fn view_of(&self, object: &Object, is_covered: bool) -> ObjectView {
        let to_window = self.view.to_window(object.page);
        let corners = Quad::from(object.bounds()).0;
        let place = Rect::around(corners.map(|corner| to_window.apply(corner)));
        let writing = self.writing.as_ref();
        ObjectView {
            id: object.id,
            kind: ObjectKind::of(object),
            page: object.page,
            name: String::new(),
            place: place.unwrap_or_default(),
            is_selected: false,
            is_writing: writing.is_some_and(|writing| writing.object.id == object.id),
            is_covered,
        }
    }

    pub(super) fn reading_order(&self) -> Vec<ObjectId> {
        let order = self.in_reading_order().into_iter();
        order.map(|object| object.id).collect()
    }

    /// Only those on pages that there are.
    fn in_reading_order(&self) -> Vec<&Arc<Object>> {
        let mut order = Vec::new();
        for page in self.state.pages().filter(|&page| self.is_there(page)) {
            let on_page = self.state.on(page).iter();
            let mut places: Vec<_> = on_page.map(|object| (object.bounds(), object)).collect();
            places.sort_by(|(one, _), (other, _)| {
                let down = one.top.total_cmp(&other.top);
                down.then(one.left.total_cmp(&other.left))
            });
            order.extend(places.into_iter().map(|(_, object)| object));
        }
        order
    }

    fn name(&self, object: &Object) -> Name {
        Name::Kind(match &object.content {
            Content::Text(text) => {
                let start = shortened(&text.text);
                if !start.is_empty() {
                    return Name::Text(start);
                }
                // One that has just been begun.
                "app.editor.tool.text"
            }
            Content::Image(_) => "app.editor.object.image",
            Content::Highlight(_) => "app.editor.object.highlight",
            Content::Shape(shape) => match shape.kind {
                ShapeKind::Rectangle => "app.editor.object.rectangle",
                ShapeKind::Ellipse => "app.editor.object.ellipse",
                ShapeKind::Line => "app.editor.object.line",
                ShapeKind::Arrow => "app.editor.object.arrow",
            },
            Content::Ink(_) => "app.editor.object.ink",
            Content::Signature(_) => "app.editor.object.signature",
        })
    }

    /// Such as "Rectangle, page 1", or "Rectangle 2, page 1" among others with the same name.
    fn name_in_words(&self, name: &Name, number: Option<usize>, page: PageKey) -> String {
        let number = number.map(|number| number.to_string());
        let name = match (name, &number) {
            (Name::Text(words), None) => self.text("app.editor.object.text", &[words]),
            (Name::Text(words), Some(number)) => {
                self.text("app.editor.object.text-numbered", &[words, number])
            }
            (Name::Line(words), None) => self.text("app.editor.piece.line", &[words]),
            (Name::Line(words), Some(number)) => {
                self.text("app.editor.piece.line-numbered", &[words, number])
            }
            (Name::Kind(key), None) => self.text(key, &[]),
            (Name::Kind(key), Some(number)) => self.text(
                "app.editor.object.numbered",
                &[&self.text(key, &[]), number],
            ),
        };
        let page = (u64::from(page.0) + 1).to_string();
        self.text("app.editor.object.on-page", &[&name, &page])
    }

    /// What it is, without what it says.
    pub(super) fn kind(&self, object: &Object) -> String {
        match self.name(object) {
            Name::Text(_) | Name::Line(_) => self.text("app.editor.tool.text", &[]),
            Name::Kind(key) => self.text(key, &[]),
        }
    }

    /// As in [`Editor::objects`].
    pub(super) fn name_on_page(&self, object: &Object) -> String {
        let name = self.name(object);
        let mut on_page = self.in_reading_order();
        on_page.retain(|other| other.page == object.page && self.name(other) == name);
        let place = on_page.iter().position(|other| other.id == object.id);
        let number = place.filter(|_| on_page.len() > 1).map(|place| place + 1);
        self.name_in_words(&name, number, object.page)
    }

    /// With what it says now, also while it is written.
    fn name_of(&self, piece: &Piece) -> Name {
        match (&piece.kind, self.to_now(piece)) {
            (PieceKind::Line(line), to) => {
                let new = match &to {
                    Some(To::Line(change)) => change.text.as_ref(),
                    _ => None,
                };
                Name::Line(shortened(new.unwrap_or(&line.text)))
            }
            (PieceKind::Picture(_), _) => Name::Kind("app.editor.piece.picture"),
        }
    }

    /// As in [`Editor::objects`].
    pub(super) fn name_of_piece(&self, piece: &Piece) -> String {
        let name = self.name_of(piece);
        let mut same = self.pieces_to_reach(piece.id.page);
        same.retain(|other| self.name_of(other) == name);
        let place = same.iter().position(|other| other.id == piece.id);
        let number = place.filter(|_| same.len() > 1).map(|place| place + 1);
        self.name_in_words(&name, number, piece.id.page)
    }

    /// The only one selected, or how many they are.
    pub(super) fn name_of_selected(&self) -> String {
        if let Some(piece) = self.state.piece().and_then(|piece| self.piece(piece)) {
            return self.name_of_piece(piece);
        }
        match self.state.only() {
            Some(only) => self.name_on_page(only),
            None => counted(self.lang, "app.editor.objects", self.state.selected.len()),
        }
    }

    pub(super) fn say_selected(&mut self) {
        if self.state.has_selection() {
            let words = self.name_of_selected();
            self.say(self.text("app.editor.said.selected", &[&words]));
        }
    }

    pub(super) fn say_added(&mut self) {
        self.say_added_as(self.name_of_selected());
    }

    pub(super) fn say_added_as(&mut self, words: String) {
        self.say(self.text("app.editor.said.added", &[&words]));
    }

    /// Where what is selected is now, and how large, for who cannot see it.
    pub(super) fn say_place(&mut self) {
        let of_piece = self.selected_spot();
        let around_piece = of_piece.as_ref().and_then(|spot| Rect::around(spot.quad.0));
        let Some(bounds) = self.state.bounds_of_chosen().or(around_piece) else {
            return;
        };
        let millimeters = |points: f64| format!("{:.0}", points * 25.4 / 72.0 + 0.0);
        let size = bounds.size();
        let placement = match &of_piece {
            Some(spot) => Some(spot.placement),
            None => self.state.only().map(|only| only.placement),
        };
        let turned = placement.map_or(0.0, |placement| placement.angle);
        let mut words = self.text(
            "app.editor.said.place",
            &[
                &millimeters(bounds.left),
                &millimeters(bounds.top),
                &millimeters(size.width),
                &millimeters(size.height),
            ],
        );
        if turned.round() != 0.0 {
            words.push(' ');
            words += &self.text("app.editor.said.turned", &[&format!("{turned:.0}")]);
        }
        self.say(words);
    }
}
