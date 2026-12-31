//! What a person adds to the pages of a PDF: text, images, highlights, shapes, lines drawn by hand
//! and signatures; and what they change of the lines of text and of the images that are already there.
//! This crate knows where all of it is, how the text is laid out, what it looks like and what is under
//! the pointer. It has no interface and never opens a PDF.
//!
//! **What is seen is what is saved.** [`draw()`] turns an object into a list of [`Draw`]. The apps
//! paint that list and the engine writes the same list in the PDF. Neither of them computes the
//! shape of anything, nor where a line of text wraps.
//!
//! # Measures
//!
//! PDF points on the page as it is seen, with its rotation and its crop already applied: the origin
//! is the top left corner, y goes down, angles are in degrees, clockwise.
//!
//! # Writing in a text
//!
//! While a person writes in a text box, [`Typing`] has the text, the caret, the selection and undo.
//! The system only gives keys, and its input method:
//!
//! | What the system says | What to call |
//! |---|---|
//! | letters typed, pasted, dictated or confirmed; Enter | [`Typing::insert`] |
//! | delete these letters around the caret, or replace them | [`Typing::insert`] with their range |
//! | the composition of an input method changed, or a dead key was pressed | [`Typing::compose`] |
//! | the composition stays as it is (`unmarkText`); the focus was lost | [`Typing::confirm`] |
//! | arrows, Home, End, with Shift or without | [`Typing::go`] |
//! | Backspace, Delete, also by words | [`Typing::delete`] |
//! | the pointer pressed, moved, with the number of clicks | [`Typing::press`], [`Typing::drag`] |
//!
//! After each, draw again [`Typing::draw`], [`Typing::rects`] of the selection and of
//! [`Typing::marked`], and [`Typing::caret`]. Letters that the fonts lack are not drawn there: while
//! they are composed the app draws [`Typing::stand_ins`] with a font of the system, and once they are
//! confirmed it says [`Typing::missing`]. Characters left out because the text is as long as it can
//! be are counted by [`Typing::insert`] and [`Typing::compose`]: say it too. The systems count the
//! places in the text in their own ways: see [`Counted`].
//!
//! Words are those of Unicode, so "l'uomo" and "dell'arte" are one word for a double click and for
//! the movement by words. The text fields of the Mac do the same, tried with Italian as the language
//! too; those of Windows and GTK were not compared.
//!
//! ## A command during a composition
//!
//! **After every call, when [`Typing::must_finish_input_method`] is true: tell the input method to
//! finish, then call [`Typing::input_method_finished`].** It is true when something that came during
//! a composition, such as a click elsewhere, has made it a part of the text and the input method does
//! not know it. All that the input method answers in between is dropped, whatever it is.
//!
//! | System | How to tell it |
//! |---|---|
//! | Mac | `NSTextInputContext.discardMarkedText()` |
//! | Windows | `ImmNotifyIME` with `NI_COMPOSITIONSTR` and `CPS_COMPLETE`. It answers inside the call: hold no borrow of the state of the window |
//! | GTK | disconnect the signals of the `GtkIMContext`, call `gtk_im_context_reset`, and go on with a new one. It can answer from another process, much later: an answer then has nowhere to go |
//!
//! - Before pasting, before a command of a menu that writes, and before the panel with the emoji:
//!   call [`Typing::confirm`] and then do as above. The text pasted would otherwise take the place of
//!   the composition.
//! - `unmarkText` on the Mac is the system itself that confirms: call [`Typing::confirm`] and then only
//!   [`Typing::input_method_finished`].
//! - When the focus is lost or another text box is opened: [`Typing::confirm`], and as above. On GTK
//!   each text box has a `GtkIMContext` of its own, so that a late answer never lands in the next one.
//! - An input method that ends its composition by itself, before the command, needs nothing of this.
//!
//! ```
//! use pdfapp_page::{Fonts, Motion, TextBox, Typing, WordStop};
//!
//! let fonts = Fonts::new();
//! let mut typing = Typing::new(TextBox::new("Mario"), 200.0, WordStop::End);
//! assert_eq!(typing.insert(" Rossi", None), 0);
//! typing.go(Motion::WordLeft, true, &fonts);
//! assert_eq!(typing.selected_text(), "Rossi");
//! assert_eq!(typing.rects(typing.selection(), &fonts).len(), 1);
//! assert!(typing.undo());
//! assert_eq!(typing.text(), "Mario");
//! ```
//!
//! # What is already on the page
//!
//! The engine reads the original page once and gives its [`Pieces`]: the lines of text and the images,
//! from the back to the front, each with what can be done with it. The original never changes, so they
//! stay the same while a person works. What changes is the list: at most one [`Change`] for each piece,
//! which says how it is in the end.
//!
//! - **Where a piece is now:** [`Piece::spot`]. [`hit_page`] says what a click takes, of the objects and
//!   of the pieces; [`piece_handles`], [`resize_picture`], [`rotate`], [`scale_line`] and
//!   [`Piece::moved`] do the rest.
//! - **What it looks like while it is dragged:** a line is drawn with [`Letters::draw`], a new image with
//!   [`PictureChange::draw`]. For the old image, and for letters without outlines, the engine draws the
//!   piece alone, and [`Piece::bitmap_to_page`] says where that goes. When the hand stops, the engine
//!   draws the page with the changes.
//! - **Writing in a line:** the engine gives its [`Letters`], and [`Typing::in_line`] is the same writing
//!   as in a text box. The letters, and where they go, are those of [`Letters::rewrite`]: the engine
//!   writes the same ones in the PDF.
//!
//! The box of an image is upright, however the image is turned or mirrored inside it:
//! [`Piece::placement`] is where it was, [`PictureChange::placement`] where it goes, and
//! [`Piece::to_page`] what that does to each of its points.
//!
//! # The JSON format
//!
//! The list of the objects is also a file that a person can write, with [`EditFile`]:
//!
//! ```
//! let file = pdfapp_page::EditFile::from_json(r##"{
//!   "version": 1,
//!   "images": ["stamp.png"],
//!   "objects": [
//!     {
//!       "page": 1,
//!       "placement": {
//!         "center": { "x": 200, "y": 100 },
//!         "size": { "width": 300, "height": 40 }
//!       },
//!       "content": { "text": { "text": "Approved\nMario Rossi", "size": 14, "bold": true } }
//!     },
//!     {
//!       "page": 1,
//!       "placement": {
//!         "center": { "x": 400, "y": 700 },
//!         "size": { "width": 120, "height": 60 },
//!         "angle": 350
//!       },
//!       "opacity": 0.8,
//!       "content": { "image": 0 }
//!     }
//!   ]
//! }"##).unwrap();
//! assert_eq!(file.edits.objects.len(), 2);
//! ```
//!
//! - `version` is always 1. Another one is refused, and so is every field that is not listed here.
//! - `images` are the paths of the images, starting from the folder of the JSON file when they are
//!   relative. They are used by their place in this list, from 0. A photo that is stored lying on a
//!   side is used upright, as a person sees it, and that is what its proportions are about.
//! - `objects` go from the back to the front. They are at most 10,000, with at most 1,000,000 bytes of
//!   text and points of drawings together.
//! - `changes` can be left out. They are what is different in the original page, at most one for each
//!   piece and 10,000 in all: see below.
//!
//! Every object has:
//!
//! | Field | Meaning | When left out |
//! |---|---|---|
//! | `id` | a number from 1, not used by another object | a free one |
//! | `page` | the page of the original document, from 1 | required |
//! | `placement` | `center` (`x`, `y`) and `size` (`width`, `height`) of its box in points, and its `angle` in degrees, clockwise around the center. A line or an arrow can have `from` and `to` instead, its two ends | the angle is 0 |
//! | `opacity` | from 0, invisible, to 1 | 1 |
//! | `content` | one of those below, by its name | required |
//!
//! | Content | Fields |
//! |---|---|
//! | `text` | `text`, of at most 100,000 bytes, and if needed `font` (`sans`, `serif`, `mono`), `bold`, `italic`, `size` (12), `color` (`#000000`), `align` (`left`, `center`, `right`), `line_spacing` (1). It starts at the top of the box and wraps at its width; what is taller than the box goes on below it |
//! | `image` | the index of the image, which fills the box |
//! | `highlight` | if needed `color` (`#ffe600`) and `quads`, lists of four corners `[x, y]` as parts of the box from 0 to 1. Without them, the whole box |
//! | `shape` | `kind` (`rectangle`, `ellipse`, `line`, `arrow`), and `stroke` (`color`, `width`), `fill` (a color) or both. A line and an arrow go from the middle of the left side of the box to the middle of the right one, and have only a `stroke` |
//! | `ink` | `strokes`, lists of points `[x, y]` as parts of the box from 0 to 1, `width` in points, and if needed `color` |
//! | `signature` | `{"image": 0}`, or `{"drawn": …}` with `strokes`, `width` in points, and if needed `color` and `drawn_size` (`width`, `height`): the pen gets thicker or thinner as the box changes from this size |
//!
//! Colors are written `"#rrggbb"`.
//!
//! ## The changes
//!
//! ```
//! let file = pdfapp_page::EditFile::from_json(r##"{
//!   "version": 1,
//!   "objects": [],
//!   "changes": [
//!     {
//!       "piece": { "page": 1, "index": 4 },
//!       "was": { "line": "Total 100" },
//!       "to": { "line": { "text": "Total 120", "color": "#ff0000" } }
//!     },
//!     { "piece": { "page": 1, "index": 7 }, "was": { "picture": [800, 600] }, "to": "gone" }
//!   ]
//! }"##).unwrap();
//! assert_eq!(file.edits.changes.len(), 2);
//! ```
//!
//! | Field | Meaning |
//! |---|---|
//! | `piece` | its `page`, from 1, and its `index`, from 0, among its lines and images in the order in which they are painted |
//! | `was` | what was there, `{"line": …}` with the text or `{"picture": [width, height]}` with the pixels: if something else is there, nothing is written |
//! | `to` | `"gone"`, or how it is in the end: `{"line": …}` or `{"picture": …}` |
//!
//! | In the end | Fields |
//! |---|---|
//! | `line` | those that are needed of `text`, on one line and of at most 10,000 bytes, `moved` (`x`, `y`), `scale`, from 0.001 to 1000 around the start of the line, and `color` |
//! | `picture` | `placement`, where the box around the old image goes, and if needed `image`, the index of a new one that fills it |
//!
//! ## Adding to the format
//!
//! See [`EditList::VERSION`] for how to add to it without breaking the lists already saved.
//!
//! # The fonts
//!
//! Liberation Sans, Serif and Mono, in four styles, are inside the program: see `fonts/README.md`.
//! [`Fonts::missing`] says which characters they cannot write.

mod changes;
mod covered;
mod draw;
mod edits;
mod font_files;
mod fonts;
mod geometry;
mod ink;
mod letters;
mod object;
mod outline;
mod pieces;
mod pointer;
mod selection;
mod text;
mod typing;

pub use changes::{Change, LineChange, PictureChange, Surprise, To, Warning, Was};
pub use covered::{OffPage, covered, off_page};
pub use draw::{Blend, Cap, Draw, Join, Paint, draw, draw_laid_out, drawn_bounds, glyph_to_page};
pub use edits::{
    EditFile, EditList, EditsError, Invalid, JsonProblem, MAX_CHANGES, MAX_CONTENT, MAX_JSON,
    MAX_LENGTH, MAX_LINE_TEXT, MAX_OBJECTS, MAX_POINTS, MAX_SCALE, MAX_TEXT, MAX_THICKNESS,
    MIN_LENGTH, MIN_SCALE, Problem,
};
pub use font_files::FontUnavailable;
pub use fonts::{Family, FontId, Fonts};
pub use geometry::{Matrix, Path, Point, Quad, Rect, Segment, Size};
pub use ink::HandLine;
pub use letters::{Letter, Letters, PlacedLetter, Rewritten, Source, Style, Written};
pub use object::{
    Align, Color, Content, DrawnSignature, Highlight, ImageRef, Ink, Object, ObjectId, PageKey,
    Placement, Replaced, Shape, ShapeKind, Signature, Stroke, TextBox,
};
pub use pieces::{
    Action, Line, Picture, Piece, PieceId, PieceKind, Pieces, Refusal, Spot, SpotKind, WhyNot,
};
pub use pointer::{
    Aligned, Guide, Handle, Hit, PageHit, Selected, Turning, align, handles, hit, hit_page,
    keep_on_page, keep_quad_on_page, piece_handles, resize, resize_picture, rotate, scale_line,
};
pub use selection::{bounds_of, handles_around, move_objects, resize_objects, rotate_objects};
pub use text::{Caret, LayoutLine, PlacedGlyph, StandIn, TextLayout, TextPosition};
pub use typing::{Counted, LineLook, Motion, Part, Typing, WordStop};
