//! A content cut into its operations, each with the place of its bytes: a change replaces the bytes
//! of some of them, and every other byte stays.

use std::cell::OnceCell;
use std::ops::Range;

use super::blocks::Blocks;
use crate::assemble::object::Id;
use crate::edits::ending::{Reader, is_delimiter, is_space};

/// The content of a page or of a form.
#[derive(Debug, Default)]
pub struct Stream {
    /// The object of a form. `None` for the page, whose content can be in many.
    pub object: Option<Id>,
    pub bytes: Vec<u8>,
    /// The pieces that `bytes` is made of, with one byte between them that is in none.
    pub parts: Vec<Part>,
    /// In order, without anything in common.
    pub operations: Vec<Operation>,
    blocks: OnceCell<Blocks>,
}

/// One of the objects that a content is written in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub object: Option<Id>,
    pub range: Range<usize>,
}

/// An operator with its operands. An image written in the content is one, from `BI` to `EI`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Operation {
    start: u32,
    operator: u32,
    end: u32,
}

impl Operation {
    pub fn range(self) -> Range<usize> {
        self.start as usize..self.end as usize
    }
}

impl Stream {
    /// `pieces` are the objects of the content, decoded.
    pub fn new(object: Option<Id>, pieces: Vec<(Option<Id>, Vec<u8>)>) -> Stream {
        let mut bytes = Vec::with_capacity(pieces.iter().map(|(_, piece)| piece.len() + 1).sum());
        let mut parts = Vec::with_capacity(pieces.len());
        for (object, piece) in pieces {
            if !parts.is_empty() {
                // Two pieces never make one word.
                bytes.push(b'\n');
            }
            let start = bytes.len();
            bytes.extend_from_slice(&piece);
            let range = start..bytes.len();
            parts.push(Part { object, range });
        }
        let operations = split(&bytes);
        Stream {
            object,
            bytes,
            parts,
            operations,
            blocks: OnceCell::new(),
        }
    }

    /// What is saved and restored around each thing that is painted.
    pub fn blocks(&self) -> &Blocks {
        self.blocks.get_or_init(|| Blocks::of(self))
    }

    /// The operator, such as `Tj`. For an image written in the content, `BI`.
    pub fn operator(&self, operation: Operation) -> &[u8] {
        let word = &self.bytes[operation.operator as usize..operation.end as usize];
        &word[..word_length(word)]
    }

    /// The bytes before the operator.
    pub fn operands(&self, operation: Operation) -> &[u8] {
        &self.bytes[operation.start as usize..operation.operator as usize]
    }

    /// The content with other bytes in place of some operations, which are in order.
    pub fn rewritten<'a>(
        &self,
        changes: impl IntoIterator<Item = (Operation, &'a [u8])>,
    ) -> Vec<u8> {
        let mut result = Vec::with_capacity(self.bytes.len());
        let mut kept = 0;
        for (operation, bytes) in changes {
            result.extend_from_slice(&self.bytes[kept..operation.start as usize]);
            result.extend_from_slice(bytes);
            kept = operation.end as usize;
        }
        result.extend_from_slice(&self.bytes[kept..]);
        result
    }
}

fn word_length(word: &[u8]) -> usize {
    word.iter()
        .position(|&byte| is_space(byte) || is_delimiter(byte))
        .unwrap_or(word.len())
}

fn split(bytes: &[u8]) -> Vec<Operation> {
    let mut reader = Reader::new(bytes);
    let mut operations = Vec::new();
    loop {
        let start = reader.at();
        let Some((operator, word)) = reader.operator() else {
            return operations;
        };
        if word == b"BI" && reader.inline_image().is_none() {
            // It has fewer bytes than it says. PDFium goes on after the next `EI`.
            while reader.operator().is_some_and(|(_, word)| word != b"EI") {}
        }
        operations.push(Operation {
            start: (start + blank_length(&bytes[start..operator])) as u32,
            operator: operator as u32,
            end: reader.at() as u32,
        });
    }
}

/// The length of the spaces and comments that something starts with.
fn blank_length(bytes: &[u8]) -> usize {
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        if byte == b'%' {
            let line = bytes[at..].iter().position(|b| matches!(b, b'\n' | b'\r'));
            at += line.unwrap_or(bytes.len() - at);
        } else if is_space(byte) {
            at += 1;
        } else {
            break;
        }
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(content: &[u8]) -> Stream {
        Stream::new(None, vec![(None, content.to_vec())])
    }

    fn pieces(content: &[u8]) -> Vec<(String, String)> {
        let stream = stream(content);
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        let operations = stream.operations.iter();
        operations
            .map(|&one| (text(stream.operator(one)), text(&stream.bytes[one.range()])))
            .collect()
    }

    #[test]
    fn each_operation_has_its_own_bytes() {
        let found = pieces(b"q % ) Tj\n 1 0 0 1\t5 5 cm\r[(a\\)Tj) -3 <4142>]TJ/F1 9 Tf(b)'\nQ ");
        let expected = [
            ("q", "q"),
            ("cm", "1 0 0 1\t5 5 cm"),
            ("TJ", "[(a\\)Tj) -3 <4142>]TJ"),
            ("Tf", "/F1 9 Tf"),
            ("'", "(b)'"),
            ("Q", "Q"),
        ];
        assert_eq!(found, expected.map(|(a, b)| (a.to_owned(), b.to_owned())));
    }

    #[test]
    fn an_image_in_the_content_is_one_operation() {
        let found = pieces(b"q BI /W 4 /H 1 /BPC 8 /CS /G ID Q Tj EI Q");
        let words: Vec<&str> = found.iter().map(|(word, _)| word.as_str()).collect();
        assert_eq!(words, ["q", "BI", "Q"]);
        assert!(found[1].1.starts_with("BI /W") && found[1].1.ends_with("EI"));
        // It says more bytes than there are.
        let found = pieces(b"BI /W 400 /H 100 /BPC 8 /CS /G ID xx Tj\nEI Q");
        let words: Vec<&str> = found.iter().map(|(word, _)| word.as_str()).collect();
        assert_eq!(words, ["BI", "Q"]);
        assert_eq!(pieces(b"q BI /W 4 ID abcd").len(), 2);
    }

    #[test]
    fn only_what_is_changed_changes() {
        let stream = stream(b" q  (a) Tj %x\n(b)Tj\nQ\n%end");
        let all = stream.operations.iter();
        let same = stream.rewritten(all.map(|&one| (one, &stream.bytes[one.range()])));
        assert_eq!(same, stream.bytes);
        let second = [(stream.operations[2], b"[-5]TJ".as_slice())];
        assert_eq!(stream.rewritten(second), b" q  (a) Tj %x\n[-5]TJ\nQ\n%end");
    }

    #[test]
    fn an_operation_can_be_in_two_objects() {
        let pieces = vec![
            (Some((4, 0)), b"/F1 9".to_vec()),
            (Some((5, 0)), b"Tf q".to_vec()),
        ];
        let stream = Stream::new(None, pieces);
        assert_eq!(stream.operator(stream.operations[0]), b"Tf");
        assert_eq!(stream.operands(stream.operations[0]), b"/F1 9\n");
        assert_eq!(stream.parts[0].range, 0..5);
        assert_eq!(stream.parts[1].range, 6..10);
    }
}
