//! What a piece of the content says of itself, for who copies it or listens to it.

use super::Out;
use crate::content::{Operand, Operands, PageContent};
use crate::document::dict;
use crate::edits::own;

/// The texts that a mark can say in place of its letters.
const TEXTS: [&str; 3] = ["/ActualText", "/Alt", "/E"];

/// Takes the texts of a mark away: it would go on saying letters that are not there. Those that stay
/// say what they are.
pub fn forget_text(page: &PageContent, mark: u32, out: &mut Out) {
    let at = page.marks[mark as usize].at;
    let (stream, operation) = (page.stream(at), page.operation(at));
    let operands = Operands::read(stream.operands(operation));
    let (Some(tag @ Operand::Name(_)), Some(said)) = (operands.get(1), operands.get(0)) else {
        return;
    };
    let said = match said {
        Operand::Dictionary(entries) => {
            let is_text = |entry: &[Operand]| match &entry[0] {
                Operand::Name(key) => TEXTS.iter().any(|text| text.as_bytes()[1..] == **key),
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
            let Some(entries) = entries.filter(|all| TEXTS.iter().any(|text| all.has(text))) else {
                return;
            };
            // Another page can have the same one.
            let copy = own(&entries);
            for text in TEXTS {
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
