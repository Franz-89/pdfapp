//! The few operators of a content stream that tell where an XObject is drawn.

/// What matters for the size of what is drawn.
#[derive(Debug, PartialEq)]
pub enum Operation {
    /// `q`
    Save,
    /// `Q`
    Restore,
    /// `cm`
    Transform([f64; 6]),
    /// `Do`, with the name of the XObject, slash included.
    Draw(String),
}

/// Reads the operations, skipping everything else: text, paths, inline images.
///
/// `None` when something could be read in more than one way: readers repair such things each in
/// their own way, and a size worked out from a wrong guess would ruin an image.
pub fn operations(content: &[u8], most: usize) -> Option<Vec<Operation>> {
    let mut found = Vec::new();
    // The numbers since the last operator or other operand.
    let mut numbers: Vec<f64> = Vec::new();
    let mut last_name = None;
    let mut at = 0;
    while at < content.len() {
        if found.len() > most {
            return None;
        }
        let byte = content[at];
        match byte {
            _ if is_space(byte) => at += 1,
            b'%' => {
                while at < content.len() && !matches!(content[at], b'\n' | b'\r') {
                    at += 1;
                }
            }
            b'(' => {
                at = after_string(content, at)?;
                numbers.clear();
            }
            b'<' if content.get(at + 1) == Some(&b'<') => {
                at += 2;
                numbers.clear();
            }
            b'<' => {
                at += content[at..].iter().position(|&byte| byte == b'>')? + 1;
                numbers.clear();
            }
            b'/' => {
                let end = after_word(content, at + 1);
                last_name = Some(unescape(&content[at..end]));
                numbers.clear();
                at = end;
            }
            b'[' | b']' | b'>' | b'{' | b'}' => {
                numbers.clear();
                at += 1;
            }
            b')' => return None,
            b'+' | b'-' | b'.' | b'0'..=b'9' => {
                let end = after_word(content, at);
                numbers.push(number(&content[at..end])?);
                at = end;
            }
            _ => {
                let end = after_word(content, at);
                let word = &content[at..end];
                at = end;
                match word {
                    b"q" => found.push(Operation::Save),
                    b"Q" => found.push(Operation::Restore),
                    b"cm" => found.push(Operation::Transform(*numbers.last_chunk::<6>()?)),
                    b"Do" => {
                        if let Some(name) = last_name.take() {
                            found.push(Operation::Draw(name));
                        }
                    }
                    b"ID" => at = after_inline_image(content, at)?,
                    _ => {}
                }
                numbers.clear();
            }
        }
    }
    Some(found)
}

/// A number as PDF writes it: a sign, digits and at most one point. No exponents.
fn number(word: &[u8]) -> Option<f64> {
    let digits = word.strip_prefix(b"+").or_else(|| word.strip_prefix(b"-"));
    let plain = digits
        .unwrap_or(word)
        .iter()
        .all(|byte| byte.is_ascii_digit() || *byte == b'.');
    if !plain {
        return None;
    }
    std::str::from_utf8(word).ok()?.parse().ok()
}

pub(crate) fn is_space(byte: u8) -> bool {
    matches!(byte, 0 | b'\t' | b'\n' | 12 | b'\r' | b' ')
}

fn is_delimiter(byte: u8) -> bool {
    is_space(byte) || b"()<>[]{}/%".contains(&byte)
}

pub(crate) fn after_word(content: &[u8], mut at: usize) -> usize {
    while at < content.len() && !is_delimiter(content[at]) {
        at += 1;
    }
    at
}

/// A literal string can have parentheses inside, balanced or escaped.
pub(crate) fn after_string(content: &[u8], mut at: usize) -> Option<usize> {
    let mut depth = 0_usize;
    while at < content.len() {
        match content[at] {
            b'\\' => at += 1,
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at + 1);
                }
            }
            _ => {}
        }
        at += 1;
    }
    None
}

/// The bytes of an inline image are anything: they end at an `EI` that stands alone. If another
/// `EI` follows before the next image, the first may have been a part of the bytes.
pub(crate) fn after_inline_image(content: &[u8], from: usize) -> Option<usize> {
    let word = |at: usize, word: &[u8]| {
        content[at..].starts_with(word)
            && content
                .get(at + word.len())
                .is_none_or(|&next| is_delimiter(next))
    };
    let end =
        (from + 1..content.len()).find(|&at| is_space(content[at - 1]) && word(at, b"EI"))? + 2;
    let another = (end..content.len())
        .take_while(|&at| !(is_space(content[at - 1]) && word(at, b"BI")))
        .any(|at| word(at, b"EI"));
    (!another).then_some(end)
}

/// A name can have any byte written as `#xx`.
pub(crate) fn unescape(name: &[u8]) -> String {
    let mut out = Vec::with_capacity(name.len());
    let mut at = 0;
    while at < name.len() {
        let escaped = (name[at] == b'#')
            .then(|| name.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match escaped {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(name[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::Operation::{Draw, Restore, Save, Transform};
    use super::*;

    fn read(content: &[u8]) -> Option<Vec<Operation>> {
        operations(content, 100)
    }

    #[test]
    fn the_drawing_of_an_image_is_found() {
        let found = read(b"q +200 .0 0. -100.5 10 20 cm/Im1 Do Q").unwrap();
        assert_eq!(
            found,
            [
                Save,
                Transform([200.0, 0.0, 0.0, -100.5, 10.0, 20.0]),
                Draw("/Im1".into()),
                Restore
            ]
        );
    }

    #[test]
    fn what_looks_like_an_operator_inside_something_else_is_not_one() {
        let found = read(
            b"% q\n(q \\) (Q) Do) Tj <710051> Tj /P <</MCID 0>> BDC\n\
              BI /W 2 /H 1 /CS /G /BPC 8 ID q\x00EIQ EI\n/A#20b Do\n\
              BI /W 1 /H 1 /CS /G /BPC 8 ID x EI",
        );
        assert_eq!(found.unwrap(), [Draw("/A b".into())]);
    }

    #[test]
    fn what_can_be_read_in_two_ways_is_not_read() {
        for content in [
            // Numbers that readers repair, each in its own way.
            &b"288 0.00-1 0 288 6 6 cm"[..],
            b"288 --288 0 288 6 6 cm",
            b"288 0- 0 288 6 6 cm",
            b"288 0.0.0 0 288 6 6 cm",
            b"288 0 0 288 6 --6 cm",
            b"2e2 0 0 288 6 6 cm",
            b"288cm",
            // Operands missing, or of another kind.
            b"1 2 cm",
            b"288 0 0 288 /x 6 cm",
            // The bytes of an inline image hold an `EI`.
            b"BI /W 8 /H 1 ID ab EI (x EI Q q 288 0 0 288 6 6 cm /Im0 Do Q",
            b"BI /W 8 /H 1 ID ab EI 1 0 0 1 0 0 cm xEI Q",
            // Never closed.
            b"(never closed",
            b"<4142",
            b"BI ID abc",
            b"a ) b",
        ] {
            assert_eq!(
                read(content),
                None,
                "{:?}",
                String::from_utf8_lossy(content)
            );
        }
        assert_eq!(operations(&b"q ".repeat(200), 100), None);
    }
}
