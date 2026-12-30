//! One function for Swift: commands and answers in JSON. Enough for a trial.
use std::ffi::{CStr, CString, c_char};
use std::sync::OnceLock;

use pdfapp_page::{Fonts, Point};
use serde_json::{Value, json};

use crate::cases;
use crate::typing::{Motion, Typing, WordStop};

pub struct Handle {
    typing: Typing,
    size: f64,
    width: f64,
}

fn fonts() -> &'static Fonts {
    static FONTS: OnceLock<Fonts> = OnceLock::new();
    FONTS.get_or_init(Fonts::new)
}

fn motion(name: &str) -> Motion {
    match name {
        "Left" => Motion::Left,
        "Right" => Motion::Right,
        "WordLeft" => Motion::WordLeft,
        "WordRight" => Motion::WordRight,
        "LineStart" => Motion::LineStart,
        "LineEnd" => Motion::LineEnd,
        "Up" => Motion::Up,
        "Down" => Motion::Down,
        "TextStart" => Motion::TextStart,
        _ => Motion::TextEnd,
    }
}

impl Handle {
    pub fn new(size: f64, width: f64, stop: WordStop) -> Handle {
        Handle {
            typing: Typing::new("", stop),
            size,
            width,
        }
    }

    pub fn run(&mut self, c: &Value) -> Value {
        let t = &mut self.typing;
        let layout = cases::lay(fonts(), t.text(), self.size, self.width);
        let number = |name: &str| c[name].as_u64().map(|n| n as usize);
        let range = match (number("from"), number("to")) {
            (Some(from), Some(to)) => Some(t.from_utf16(from)..t.from_utf16(to)),
            _ => None,
        };
        let text = c["text"].as_str().unwrap_or_default();
        match c["do"].as_str().unwrap_or_default() {
            "insert" => t.insert(text, range),
            "mark" => {
                let inner = Typing::new(text, WordStop::End);
                let a = inner.from_utf16(number("a").unwrap_or(0));
                let b = inner.from_utf16(number("b").unwrap_or(0));
                t.set_marked(text, a..b, range);
            }
            "unmark" => t.unmark(),
            "select" => t.select(range.unwrap_or(0..0)),
            "all" => t.select_all(),
            "go" => t.go(
                motion(c["motion"].as_str().unwrap_or("")),
                c["extend"] == true,
                &layout,
            ),
            "delete" => t.delete(motion(c["motion"].as_str().unwrap_or("")), &layout),
            "undo" => drop(t.undo()),
            "redo" => drop(t.redo()),
            "press" => t.press(
                Point::new(
                    c["x"].as_f64().unwrap_or(0.0),
                    c["y"].as_f64().unwrap_or(0.0),
                ),
                number("clicks").unwrap_or(1) as u32,
                c["extend"] == true,
                &layout,
            ),
            "rects" => {
                let rects = t.rects(range.unwrap_or(0..0), &layout);
                return json!(
                    rects
                        .iter()
                        .map(|r| [r.left, r.top, r.right, r.bottom])
                        .collect::<Vec<_>>()
                );
            }
            "index" => {
                let p = layout.position(Point::new(
                    c["x"].as_f64().unwrap_or(0.0),
                    c["y"].as_f64().unwrap_or(0.0),
                ));
                return json!(t.utf16(p.index));
            }
            _ => {}
        }
        let layout = cases::lay(fonts(), t.text(), self.size, self.width);
        let caret = layout.caret(t.head());
        let selection = t.selection();
        json!({
            "text": t.text(),
            "selection": [t.utf16(selection.start), t.utf16(selection.end)],
            "marked": t.marked().map(|m| [t.utf16(m.start), t.utf16(m.end)]),
            "caret": [caret.x, caret.top, caret.bottom, caret.line as f64],
            "layout": cases::json(t.text(), &layout),
        })
    }
}

/// # Safety
/// `command` ends with a zero. A null handle and the command "new" make a handle, returned as a number.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trial(handle: *mut Handle, command: *const c_char) -> *mut c_char {
    let command: Value =
        serde_json::from_str(unsafe { CStr::from_ptr(command) }.to_str().unwrap()).unwrap();
    let answer = match command["do"].as_str() {
        Some("new") => {
            let handle = Handle::new(
                command["size"].as_f64().unwrap(),
                command["width"].as_f64().unwrap(),
                WordStop::End,
            );
            json!(Box::into_raw(Box::new(handle)) as usize)
        }
        Some("cases") => cases::all(),
        _ => unsafe { &mut *handle }.run(&command),
    };
    CString::new(answer.to_string()).unwrap().into_raw()
}

/// # Safety
/// `text` came from [`trial`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trial_free(text: *mut c_char) {
    drop(unsafe { CString::from_raw(text) });
}
