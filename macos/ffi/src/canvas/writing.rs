//! Writing in a text, and the images: what `NSTextInputClient` and the clipboard need. Places in a text are in
//! UTF-16, as the Mac counts them.

use std::ops::Range;

use pdfapp_page::{Counted, Fonts, Motion, Part, TextBox};

use super::records::same;
use super::*;

/// A part of a text, in UTF-16. The Mac gives `NSNotFound` for no part: it is `None` here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct EditorSpan {
    pub start: u32,
    pub end: u32,
}

impl From<Range<usize>> for EditorSpan {
    fn from(range: Range<usize>) -> EditorSpan {
        EditorSpan {
            start: range.start as u32,
            end: range.end as u32,
        }
    }
}

impl EditorSpan {
    fn range(self) -> Range<usize> {
        self.start as usize..self.end as usize
    }
}

same! {
    EditorMotion = Motion {
        Left, Right, WordLeft, WordRight, LineStart, LineEnd, Up, Down, ParagraphStart, ParagraphEnd,
        TextStart, TextEnd,
    }
}

/// The text being written.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EditorTyping {
    pub text: String,
    /// The caret when it is empty.
    pub selection: EditorSpan,
    /// What an input method is composing.
    pub marked: Option<EditorSpan>,
    pub font: EditorFont,
    /// In points of the page.
    pub size: f64,
    pub color: EditorColor,
}

impl Canvas {
    fn in_text<T>(&self, read: impl FnOnce(&Editor, &pdfapp_page::Typing) -> T) -> Option<T> {
        self.read(|editor| editor.typing().map(|typing| read(editor, typing)))
            .flatten()
    }

    fn bytes(&self, span: Option<EditorSpan>) -> Option<Range<usize>> {
        let span = span?;
        self.in_text(|_, typing| typing.from_utf16(span.range()))
    }
}

#[uniffi::export]
impl Canvas {
    pub fn typing(&self) -> Option<EditorTyping> {
        self.in_text(|_, typing| {
            let text: &TextBox = typing.text_box();
            EditorTyping {
                text: typing.text().to_owned(),
                selection: typing.to_utf16(typing.selection()).into(),
                marked: typing.marked().map(|marked| typing.to_utf16(marked).into()),
                font: EditorFont {
                    family: text.font.into(),
                    bold: text.bold,
                    italic: text.italic,
                },
                size: text.size,
                color: text.color.into(),
            }
        })
    }

    /// What the system asks for after every letter, without the text: that can be very long.
    pub fn selected_span(&self) -> Option<EditorSpan> {
        self.in_text(|_, typing| typing.to_utf16(typing.selection()).into())
    }

    pub fn marked_span(&self) -> Option<EditorSpan> {
        self.in_text(|_, typing| Some(typing.to_utf16(typing.marked()?).into()))
            .flatten()
    }

    pub fn is_composing(&self) -> bool {
        self.in_text(|_, typing| typing.marked().is_some())
            .unwrap_or(false)
    }

    pub fn written_color(&self) -> Option<EditorColor> {
        self.in_text(|_, typing| typing.text_box().color.into())
    }

    /// `insertText`.
    pub fn replace_text(&self, new: String, range: Option<EditorSpan>) {
        let range = self.bytes(range);
        self.edit(|editor| editor.replace_text(&new, range));
    }

    /// `setMarkedText`: `selected` is in `new`.
    pub fn compose(&self, new: String, selected: EditorSpan, range: Option<EditorSpan>) {
        let range = self.bytes(range);
        let selected = Counted::Utf16.to_bytes(&new, selected.range());
        self.edit(|editor| editor.compose(&new, selected, range));
    }

    pub fn confirm(&self) {
        self.edit(Editor::confirm);
    }

    /// After every call: when it is so, tell the input method to finish, and then call
    /// `input_method_finished`.
    pub fn must_finish_input_method(&self) -> bool {
        self.read(Editor::must_finish_input_method).unwrap_or(false)
    }

    pub fn input_method_finished(&self) {
        self.edit(Editor::input_method_finished);
    }

    pub fn go(&self, motion: EditorMotion, extend: bool) {
        self.edit(|editor| editor.go(motion.into(), extend));
    }

    pub fn delete_to(&self, motion: EditorMotion) {
        self.edit(|editor| editor.delete_to(motion.into()));
    }

    pub fn select_text(&self, span: EditorSpan) {
        if let Some(range) = self.bytes(Some(span)) {
            self.edit(|editor| editor.select_text(range.start, range.end));
        }
    }

    /// Where a part of the text is in the window, one shape for each line.
    pub fn text_quads(&self, span: EditorSpan) -> Vec<EditorQuad> {
        let quads =
            self.in_text(|editor, typing| editor.text_quads(typing.from_utf16(span.range())));
        let quads = quads.unwrap_or_default();
        quads.into_iter().map(Into::into).collect()
    }

    /// The place in the text nearest to a point of the window.
    pub fn text_at(&self, at: EditorPoint) -> Option<u32> {
        let place = self.in_text(|editor, typing| {
            let at = editor.text_at(at.into())?;
            Some(typing.to_utf16(at..at).start as u32)
        });
        place.flatten()
    }

    /// The part of the text on each line, as it is seen.
    pub fn text_lines(&self) -> Vec<EditorSpan> {
        let lines = self.in_text(|_, typing| {
            let fonts: &Fonts = ed::fonts();
            let starts = typing.boundaries(Part::Line, fonts);
            let mut lines: Vec<_> = starts
                .windows(2)
                .map(|ends| typing.to_utf16(ends[0]..ends[1]).into())
                .collect();
            // The empty line after the last return, or a text without a letter.
            if lines.len() < typing.layout(fonts).lines.len() {
                let end = typing.text().len();
                lines.push(typing.to_utf16(end..end).into());
            }
            lines
        });
        lines.unwrap_or_default()
    }

    /// The text selected while writing.
    pub fn copy_text(&self) -> Option<String> {
        self.edit(Editor::copy_text).flatten()
    }

    pub fn paste_text(&self, text: String) {
        self.edit(|editor| editor.paste_text(&text));
    }

    /// A line to show near the text for as long as it is there.
    pub fn warning(&self) -> Option<String> {
        self.read(|editor| editor.warning().map(str::to_owned))
            .flatten()
    }

    /// The files go around a point of the window, or in the middle of what is in sight.
    pub fn add_images(&self, paths: Vec<String>, at: Option<EditorPoint>) {
        let paths = paths.into_iter().map(Into::into).collect();
        self.edit(|editor| editor.add_images(paths, at.map(Into::into)));
    }

    /// A PNG, a JPEG or a photo that macOS reads.
    pub fn add_image_bytes(&self, bytes: Vec<u8>, at: Option<EditorPoint>) {
        self.edit(|editor| editor.add_image_bytes(bytes, at.map(Into::into)));
    }

    /// Let go there. A single one over `drop_target` takes its place.
    pub fn drop_images(&self, paths: Vec<String>, at: EditorPoint) {
        let paths = paths.into_iter().map(Into::into).collect();
        self.edit(|editor| editor.drop_images(paths, at.into()));
    }

    pub fn drop_image_bytes(&self, bytes: Vec<u8>, at: EditorPoint) {
        self.edit(|editor| editor.drop_image_bytes(bytes, at.into()));
    }

    /// The number of the image of the document that one let go there would replace.
    pub fn drop_target(&self, at: EditorPoint) -> Option<u64> {
        let target = self.read(|editor| editor.drop_target(at.into()));
        target.flatten().map(|id| id.0)
    }
}
