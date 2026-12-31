//! Writing in a text of a page: the letters come from the input method of the system, and the text, its
//! caret and its lines are the editor's.
//!
//! The input method is asked first about every key, and answers when it wants, also from another program.
//! When something else has ended its composition it cannot be told to forget it in time: so it is left, with
//! nobody to answer to, and a new one takes its place.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::{gdk, glib};
use pdfapp_desk::editor::Editor;
use pdfapp_page::{Color, Quad, Rect};

use super::EditorView;

#[derive(Default)]
pub struct Input {
    /// With who hears it, while a text is written.
    method: RefCell<Option<(gtk::IMMulticontext, Vec<glib::SignalHandlerId>)>>,
    is_looking: Cell<bool>,
}

impl EditorView {
    /// After everything that was done: the input method must be there only while a text is written, and must
    /// not go on composing what is already in the text.
    pub(super) fn look_after_the_input(self: &Rc<Self>) {
        // Ending a composition answers with other changes.
        if self.input.is_looking.replace(true) {
            return;
        }
        let (is_writing, must_finish) = self.session.read(|desk| {
            let editor = desk.editor();
            editor.map_or((false, false), |editor| {
                (editor.is_writing(), editor.must_finish_input_method())
            })
        });
        let is_there = self.input.method.borrow().is_some();
        if must_finish || is_there && !is_writing {
            self.drop_the_input_method();
        }
        if must_finish {
            self.write(Editor::input_method_finished);
        }
        if is_writing && self.input.method.borrow().is_none() {
            self.take_an_input_method();
        }
        self.input.is_looking.set(false);
        if is_writing {
            self.tell_the_caret();
        }
    }

    fn drop_the_input_method(&self) {
        let Some((method, heard)) = self.input.method.take() else {
            return;
        };
        self.keys.set_im_context(None::<&gtk::IMContext>);
        // First nobody hears it: what it answers from now on has nowhere to go.
        heard
            .into_iter()
            .for_each(|signal| method.disconnect(signal));
        method.reset();
        method.focus_out();
        method.set_client_widget(gtk::Widget::NONE);
    }

    fn take_an_input_method(self: &Rc<Self>) {
        let method = gtk::IMMulticontext::new();
        method.set_client_widget(Some(&self.canvas));
        let this = || Rc::downgrade(self);
        let with = |view: &Weak<EditorView>, work: &dyn Fn(&Rc<EditorView>)| {
            if let Some(view) = view.upgrade() {
                work(&view);
            }
        };
        let mut heard = Vec::new();
        let view = this();
        heard.push(method.connect_commit(move |_, letters| {
            with(&view, &|view| {
                view.write(|editor| editor.type_text(letters))
            });
        }));
        let view = this();
        heard.push(method.connect_preedit_changed(move |method| {
            let (letters, _, caret) = method.preedit_string();
            let caret = in_bytes(&letters, caret.max(0) as usize);
            with(&view, &|view| {
                view.write(|editor| editor.compose(&letters, caret..caret, None));
            });
        }));
        let view = this();
        heard.push(method.connect_retrieve_surrounding(move |method| {
            let Some(view) = view.upgrade() else {
                return false;
            };
            let around = view.session.read(|desk| {
                let typing = desk.editor()?.typing()?;
                // What is being composed is not in the text yet, for who composes it.
                let marked = typing.marked();
                let selection = marked.clone().unwrap_or_else(|| typing.selection());
                let mut text = typing.text().to_owned();
                if let Some(marked) = marked {
                    text.replace_range(marked.clone(), "");
                    return Some((text, marked.start..marked.start));
                }
                Some((text, selection))
            });
            let Some((text, selection)) = around else {
                return false;
            };
            method.set_surrounding_with_selection(
                &text,
                selection.end as i32,
                selection.start as i32,
            );
            true
        }));
        let view = this();
        heard.push(method.connect_delete_surrounding(move |_, offset, count| {
            let Some(view) = view.upgrade() else {
                return false;
            };
            let range = view.session.read(|desk| {
                let typing = desk.editor()?.typing()?;
                let caret = typing.marked().unwrap_or_else(|| typing.selection()).start;
                around(typing.text(), caret, offset, count)
            });
            range.is_some_and(|range| {
                view.write(|editor| editor.replace_text("", Some(range)));
                true
            })
        }));
        self.keys.set_im_context(Some(&method));
        if self.has_keyboard() {
            method.focus_in();
        }
        self.input.method.replace(Some((method, heard)));
    }

    /// Where the window with the letters to choose from goes: under the caret, or under what is composed.
    fn tell_the_caret(&self) {
        let method = self.input.method.borrow();
        let Some((method, _)) = &*method else { return };
        let place = self.session.read(|desk| {
            let editor = desk.editor()?;
            let typing = editor.typing()?;
            let start = typing.marked().map(|marked| marked.start);
            let at = start.unwrap_or(typing.head().index);
            bounds(&editor.text_quads(at..at))
        });
        if let Some(place) = place {
            let (left, top) = self.canvas.shift();
            let size = place.size();
            method.set_cursor_location(&gdk::Rectangle::new(
                (place.left + left) as i32,
                (place.top + top) as i32,
                (size.width.ceil() as i32).max(1),
                (size.height.ceil() as i32).max(1),
            ));
        }
    }

    /// The window has lost the keyboard: what was being composed stays as it is.
    pub(super) fn confirm_the_composition(self: &Rc<Self>) {
        self.edit(Editor::confirm);
        self.look_after_the_input();
    }

    pub(super) fn color_of_the_text(&self) -> Option<Color> {
        self.session
            .read(|desk| Some(desk.editor()?.typing()?.text_box().color))
    }
}

/// The box around some shapes.
pub fn bounds(quads: &[Quad]) -> Option<Rect> {
    Rect::around(quads.iter().flat_map(|quad| quad.0))
}

/// Where a character is, in bytes.
pub fn in_bytes(text: &str, characters: usize) -> usize {
    text.char_indices()
        .nth(characters)
        .map_or(text.len(), |(index, _)| index)
}

/// How many characters there are before a place.
pub fn in_characters(text: &str, bytes: usize) -> usize {
    text[..text.floor_char_boundary(bytes)].chars().count()
}

/// Some characters counted from the caret, back when `offset` is negative, as a part of the text.
fn around(text: &str, caret: usize, offset: i32, count: i32) -> Option<Range<usize>> {
    let from = in_characters(text, caret) as i64 + i64::from(offset);
    let end = from + i64::from(count);
    let all = text.chars().count() as i64;
    let is_there = from >= 0 && count > 0 && end <= all;
    is_there.then(|| in_bytes(text, from as usize)..in_bytes(text, end as usize))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_around_the_caret_is_counted_in_characters() {
        // The caret is after the second letter.
        let text = "aèi日o";
        assert_eq!(around(text, 3, -1, 1), Some(1..3));
        assert_eq!(around(text, 3, 0, 2), Some(3..7));
        assert_eq!(around(text, 3, -3, 1), None);
        assert_eq!(around(text, 3, 0, 9), None);
        assert_eq!(in_characters(text, 7), 4);
        assert_eq!(in_bytes(text, 9), text.len());
    }
}
