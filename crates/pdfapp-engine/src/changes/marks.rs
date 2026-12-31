//! What a piece of the content says of itself, for who copies it or listens to it.

use qpdf::QPdf;

use super::Out;
use crate::assemble::object::text;
use crate::content::{Operand, Operands, PageContent};
use crate::document::{dict, number};
use crate::edits::own;

/// The texts that a mark can say in place of its letters.
const TEXTS: [&str; 3] = ["/ActualText", "/Alt", "/E"];

/// Takes the texts of a mark away: it would go on saying letters that are not there. Those that stay
/// say what they are. What describes the mark goes only when nothing is left of it, `is_all`.
pub fn forget_text(page: &PageContent, mark: u32, is_all: bool, out: &mut Out) {
    let texts = if is_all { &TEXTS[..] } else { &TEXTS[..1] };
    let at = page.marks[mark as usize].at;
    let (stream, operation) = (page.stream(at), page.operation(at));
    let operands = Operands::read(stream.operands(operation));
    let (Some(tag @ Operand::Name(_)), Some(said)) = (operands.get(1), operands.get(0)) else {
        return;
    };
    let said = match said {
        Operand::Dictionary(entries) => {
            let is_text = |entry: &[Operand]| match &entry[0] {
                Operand::Name(key) => texts.iter().any(|text| text.as_bytes()[1..] == **key),
                _ => false,
            };
            let kept = entries.chunks(2).filter(|entry| !is_text(entry));
            let kept: Vec<Operand> = kept.flatten().cloned().collect();
            if kept.len() == entries.len() {
                return;
            }
            Operand::Dictionary(kept).written()
        }
        Operand::Name(name) => {
            let entries = page.find(at.run, "/Properties", name).and_then(dict);
            let Some(entries) = entries.filter(|all| texts.iter().any(|text| all.has(text))) else {
                return;
            };
            // Another page can have the same one.
            let copy = own(&entries);
            for text in texts {
                copy.remove(text);
            }
            let new = out.add(at.run, "/Properties", &copy.into());
            if let Ok(old) = std::str::from_utf8(name) {
                out.drop_name(at.run, "/Properties", format!("/{old}"));
            }
            new.into_bytes()
        }
        _ => return,
    };
    let bytes = [&tag.written()[..], b" ", &said, b" BDC"].concat();
    out.splice(at.run, operation.range(), bytes);
}

/// What a mark says of itself, and is left when only a part of what is in it goes.
pub fn descriptions(pdf: &QPdf, page: &PageContent, mark: u32) -> Vec<String> {
    let at = page.marks[mark as usize].at;
    let operands = Operands::read(page.stream(at).operands(page.operation(at)));
    let is_left = |key: &[u8]| TEXTS[1..].iter().any(|text| text.as_bytes()[1..] == *key);
    match operands.get(0) {
        Some(Operand::Dictionary(entries)) => {
            let texts = entries.chunks(2).filter_map(|pair| match pair {
                [Operand::Name(key), Operand::Text(said)] if is_left(key) => {
                    text(&pdf.new_binary_string(said))
                }
                _ => None,
            });
            texts.collect()
        }
        Some(Operand::Name(name)) => {
            let entries = page.find(at.run, "/Properties", name).and_then(dict);
            let entries = entries.iter();
            let texts = entries.flat_map(|all| TEXTS[1..].iter().filter_map(|key| all.get(key)));
            texts.filter_map(|said| text(&said)).collect()
        }
        _ => Vec::new(),
    }
}

/// The number by which the accessibility tags know a mark.
pub fn number_of(page: &PageContent, mark: u32) -> Option<f64> {
    let at = page.marks[mark as usize].at;
    let operands = Operands::read(page.stream(at).operands(page.operation(at)));
    match operands.get(0)? {
        Operand::Dictionary(entries) => entries.chunks(2).find_map(|pair| match pair {
            [Operand::Name(name), Operand::Number(tag)] if **name == *b"MCID" => Some(*tag),
            _ => None,
        }),
        Operand::Name(name) => {
            let entries = page.find(at.run, "/Properties", name).and_then(dict);
            entries?.get("/MCID").and_then(number)
        }
        _ => None,
    }
}
