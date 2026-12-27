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
pub fn operations(content: &[u8]) -> Vec<Operation> {
    let mut found = Vec::new();
    let mut numbers: Vec<f64> = Vec::new();
    let mut last_name = None;
    let mut at = 0;
    while at < content.len() {
        let byte = content[at];
        match byte {
            _ if is_space(byte) => at += 1,
            b'%' => {
                while at < content.len() && !matches!(content[at], b'\n' | b'\r') {
                    at += 1;
                }
            }
            b'(' => at = after_string(content, at),
            b'<' if content.get(at + 1) == Some(&b'<') => at += 2,
            b'<' => {
                while at < content.len() && content[at] != b'>' {
                    at += 1;
                }
                at += 1;
            }
            b'/' => {
                let end = after_word(content, at + 1);
                last_name = Some(unescape(&content[at..end]));
                at = end;
            }
            b'[' | b']' | b'>' | b')' | b'{' | b'}' => at += 1,
            _ => {
                let end = after_word(content, at);
                let word = &content[at..end];
                at = end;
                if let Some(number) = std::str::from_utf8(word)
                    .ok()
                    .and_then(|word| word.parse::<f64>().ok())
                {
                    numbers.push(number);
                    continue;
                }
                match word {
                    b"q" => found.push(Operation::Save),
                    b"Q" => found.push(Operation::Restore),
                    b"cm" => {
                        if let Some(&matrix) = numbers.last_chunk::<6>() {
                            found.push(Operation::Transform(matrix));
                        }
                    }
                    b"Do" => {
                        if let Some(name) = last_name.take() {
                            found.push(Operation::Draw(name));
                        }
                    }
                    b"ID" => at = after_inline_image(content, at),
                    _ => {}
                }
                numbers.clear();
            }
        }
    }
    found
}

fn is_space(byte: u8) -> bool {
    matches!(byte, 0 | b'\t' | b'\n' | 12 | b'\r' | b' ')
}

fn after_word(content: &[u8], mut at: usize) -> usize {
    while at < content.len() && !is_space(content[at]) && !b"()<>[]{}/%".contains(&content[at]) {
        at += 1;
    }
    at
}

/// A literal string can have parentheses inside, balanced or escaped.
fn after_string(content: &[u8], mut at: usize) -> usize {
    let mut depth = 0_usize;
    while at < content.len() {
        match content[at] {
            b'\\' => at += 1,
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return at + 1;
                }
            }
            _ => {}
        }
        at += 1;
    }
    content.len()
}

/// The bytes of an inline image are anything: they end at an `EI` that stands alone.
fn after_inline_image(content: &[u8], from: usize) -> usize {
    (from + 1..content.len().saturating_sub(1))
        .find(|&at| {
            &content[at..at + 2] == b"EI"
                && is_space(content[at - 1])
                && content.get(at + 2).is_none_or(|&next| is_space(next))
        })
        .map_or(content.len(), |at| at + 2)
}

/// A name can have any byte written as `#xx`.
fn unescape(name: &[u8]) -> String {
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

    #[test]
    fn the_drawing_of_an_image_is_found() {
        let found = operations(b"q 200 0 0 -100.5 10 20 cm/Im1 Do Q");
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
        let found = operations(
            b"% q\n(q \\) (Q) Do) Tj <710051> Tj /P <</MCID 0>> BDC\n\
              BI /W 2 /H 1 /CS /G /BPC 8 ID q\x00EIQ EI\n/A#20b Do",
        );
        assert_eq!(found, [Draw("/A b".into())]);
    }

    #[test]
    fn a_damaged_content_ends() {
        for content in [
            &b"(never closed"[..],
            b"<4142",
            b"BI ID abc",
            b"1 2 cm Do",
            b"/a#",
        ] {
            assert_eq!(operations(content), [], "{content:?}");
        }
    }
}
