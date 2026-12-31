//! A content cut into its operations, each with the place of its bytes: a change replaces the bytes
//! of some of them, and every other byte stays.

use std::cell::OnceCell;
use std::ops::Range;

use super::blocks::Blocks;
use super::budget::Budget;
use crate::assemble::object::Id;
use crate::edits::ending::{Reader, is_delimiter, is_space};

/// The content of a page or of a form.
#[derive(Debug)]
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
    /// `pieces` are the objects of the content, decoded. When the budget ends, so do the operations.
    pub fn new(object: Option<Id>, pieces: Vec<(Option<Id>, Vec<u8>)>, budget: &Budget) -> Stream {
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
        let operations = split(&bytes, budget);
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
        let changes = changes.into_iter();
        let changes = changes.map(|(operation, bytes)| (operation.range(), bytes));
        self.spliced(0..self.bytes.len(), changes)
    }

    /// A part of the content with other bytes in place of some ranges, which are in it, in order and
    /// apart. An empty range adds. What is put in is whole operations, and stays apart from what is
    /// around it whatever it starts and ends with: whoever calls need not think of it.
    pub fn spliced<'a>(
        &self,
        part: Range<usize>,
        changes: impl IntoIterator<Item = (Range<usize>, &'a [u8])>,
    ) -> Vec<u8> {
        let mut result = Vec::with_capacity(part.len());
        let mut kept = part.start;
        for (range, bytes) in changes {
            let before = &self.bytes[kept..range.start];
            push_apart(&mut result, before);
            // Only at the end: a comment before an operation has ended.
            if range.start == part.end && ends_in_comment(before) {
                result.push(b'\n');
            }
            push_apart(&mut result, bytes);
            if ends_in_comment(bytes) {
                result.push(b'\n');
            }
            kept = range.end;
        }
        push_apart(&mut result, &self.bytes[kept..part.end]);
        result
    }
}

/// Adds bytes so that the last word there and the first one of them stay two.
fn push_apart(result: &mut Vec<u8>, bytes: &[u8]) {
    let is_in_word = |byte: &u8| !is_space(*byte) && !is_delimiter(*byte);
    let are_words = result.last().is_some_and(is_in_word) && bytes.first().is_some_and(is_in_word);
    // Readers look for a space after an image, which is where its bytes surely end.
    let is_image = result.ends_with(b"EI") && bytes.first().is_some_and(|byte| !is_space(*byte));
    if are_words || is_image {
        result.push(b' ');
    }
    result.extend_from_slice(bytes);
}

/// Whether what follows would be a part of a comment.
fn ends_in_comment(bytes: &[u8]) -> bool {
    let mut reader = Reader::new(bytes);
    let mut end = 0;
    while let Some((_, word)) = reader.operator() {
        if word == b"BI" {
            reader.inline_image();
        }
        end = reader.at();
    }
    let mut rest = &bytes[end..];
    while let Some(start) = rest.iter().position(|&byte| byte == b'%') {
        let line = rest[start..].iter();
        match line.clone().position(|byte| matches!(byte, b'\n' | b'\r')) {
            Some(length) => rest = &rest[start + length..],
            None => return true,
        }
    }
    false
}

fn word_length(word: &[u8]) -> usize {
    word.iter()
        .position(|&byte| is_space(byte) || is_delimiter(byte))
        .unwrap_or(word.len())
}

fn split(bytes: &[u8], budget: &Budget) -> Vec<Operation> {
    let mut reader = Reader::within(bytes, budget.work_left());
    let mut operations = Vec::new();
    if !budget.work(bytes.len()) {
        return operations;
    }
    loop {
        let (start, left) = (reader.at(), reader.left());
        let Some((operator, word)) = reader.operator() else {
            return operations;
        };
        if word == b"BI" && reader.inline_image().is_none() {
            // It has fewer bytes than it says. PDFium goes on after the next `EI`.
            while reader.operator().is_some_and(|(_, word)| word != b"EI") {}
        }
        if !budget.work(left - reader.left()) || !budget.keep_one::<Operation>() {
            return operations;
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
        Stream::new(None, vec![(None, content.to_vec())], &Budget::default())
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

    fn operators(stream: &Stream) -> Vec<Vec<u8>> {
        let all = stream.operations.iter();
        all.map(|&one| stream.operator(one).to_vec()).collect()
    }

    #[test]
    fn what_is_put_in_never_joins_what_is_around_it() {
        let stream = stream(b"BT /F1 9 Tf (a)Tj(b)Tj 5 w[]0 d ET");
        let put = |index: usize, bytes: &'static [u8]| {
            let after = stream.rewritten([(stream.operations[index], bytes)]);
            String::from_utf8(after).unwrap()
        };
        assert_eq!(
            put(3, b"2 Tc (c) Tj"),
            "BT /F1 9 Tf (a)Tj 2 Tc (c) Tj 5 w[]0 d ET"
        );
        // What was between two words.
        assert_eq!(put(3, b""), "BT /F1 9 Tf (a)Tj 5 w[]0 d ET");
        assert_eq!(put(5, b"q"), "BT /F1 9 Tf (a)Tj(b)Tj 5 w q ET");
        assert_eq!(
            put(2, b"BI ID x EI"),
            "BT /F1 9 Tf BI ID x EI (b)Tj 5 w[]0 d ET"
        );
        assert_eq!(put(2, b"q % why"), "BT /F1 9 Tf q % why\n(b)Tj 5 w[]0 d ET");
        let end = stream.bytes.len();
        let after = stream.spliced(20..end, [(end..end, b"q".as_slice()), (end..end, b"Q")]);
        assert_eq!(after, b"Tj 5 w[]0 d ET q Q");
        let open = self::stream(b"q Q %end");
        assert_eq!(
            open.spliced(0..8, [(8..8, b"q".as_slice())]),
            b"q Q %end\nq"
        );
    }

    /// Contents written close together, cut at random and with anything put in: each operation that
    /// stays and each one put in is there after, and no other.
    #[test]
    fn whatever_is_cut_and_put_in_is_read_back() {
        const SOME: [&[u8]; 14] = [
            b"q",
            b"Q",
            b"(a)Tj",
            b"[(b)-3<41>]TJ",
            b"/F1 9 Tf",
            b"1 0 0 1 5 5 cm",
            b"T*",
            b"5 w",
            b"/P<</A(%)>>BDC",
            b"EMC",
            b"(\\))'",
            b"0 g % note",
            b"BI /W 1/H 1/BPC 8/CS/G ID x EI",
            b"-.5 0 Td",
        ];
        let mut dice = crate::content::tests::Dice(0xc0de);
        for _ in 0..2000 {
            let mut content = Vec::new();
            for _ in 0..dice.next(12) {
                let next = SOME[dice.next(SOME.len())];
                // As close as they can be, or with something between.
                let between: &[u8] = [b"".as_slice(), b" ", b"\n", b"%x\r"][dice.next(4)];
                content.extend_from_slice(between);
                push_apart(&mut content, next);
                if next.contains(&b'%') {
                    content.push(b'\n');
                }
            }
            let stream = stream(&content);
            let mut expected = Vec::new();
            let mut changes = Vec::new();
            for &operation in &stream.operations {
                let range = operation.range();
                let new = SOME[dice.next(SOME.len())];
                let range = match dice.next(5) {
                    0 => range.start..range.start,
                    1 => range,
                    2 => {
                        changes.push((range, b"".as_slice()));
                        continue;
                    }
                    _ => {
                        expected.push(stream.operator(operation).to_vec());
                        continue;
                    }
                };
                let put = self::stream(new);
                expected.extend(operators(&put));
                if range.is_empty() {
                    expected.push(stream.operator(operation).to_vec());
                }
                changes.push((range, new));
            }
            let after = stream.spliced(0..content.len(), changes);
            let read = Stream::new(None, vec![(None, after.clone())], &Budget::default());
            let (before, after) = (content.escape_ascii(), after.escape_ascii());
            assert_eq!(operators(&read), expected, "{before} -> {after}");
        }
    }

    #[test]
    fn an_operation_can_be_in_two_objects() {
        let pieces = vec![
            (Some((4, 0)), b"/F1 9".to_vec()),
            (Some((5, 0)), b"Tf q".to_vec()),
        ];
        let stream = Stream::new(None, pieces, &Budget::default());
        assert_eq!(stream.operator(stream.operations[0]), b"Tf");
        assert_eq!(stream.operands(stream.operations[0]), b"/F1 9\n");
        assert_eq!(stream.parts[0].range, 0..5);
        assert_eq!(stream.parts[1].range, 6..10);
    }
}
