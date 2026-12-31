//! The values before an operator.

use std::borrow::Cow;

use crate::edits::decimal;
use crate::edits::ending::{is_delimiter, is_space};

/// Deeper values are left out: no operator has them.
const DEEPEST: usize = 16;

/// PDFium keeps no more than these, the last ones.
const MOST: usize = 32;

#[derive(Clone, Debug, PartialEq)]
pub enum Operand<'a> {
    /// Always finite.
    Number(f64),
    /// Without its slash.
    Name(Cow<'a, [u8]>),
    Text(Cow<'a, [u8]>),
    Array(Vec<Operand<'a>>),
    /// Keys and values, one after the other.
    Dictionary(Vec<Operand<'a>>),
    /// `true`, `null` and what is not a value.
    Other(&'a [u8]),
}

impl Operand<'_> {
    /// In the way of a content.
    pub fn written(&self) -> Vec<u8> {
        let list = |all: &[Operand]| {
            let all: Vec<Vec<u8>> = all.iter().map(Operand::written).collect();
            all.join(&b' ')
        };
        match self {
            Operand::Number(number) => decimal(*number, 6).into_bytes(),
            Operand::Name(name) => {
                let mut written = vec![b'/'];
                for &byte in &**name {
                    let is_plain = (33..127).contains(&byte) && byte != b'#' && !is_delimiter(byte);
                    if is_plain {
                        written.push(byte);
                    } else {
                        written.extend(format!("#{byte:02X}").into_bytes());
                    }
                }
                written
            }
            Operand::Text(text) => {
                let digits: String = text.iter().map(|byte| format!("{byte:02X}")).collect();
                format!("<{digits}>").into_bytes()
            }
            Operand::Array(all) => [b"[", &list(all)[..], b"]"].concat(),
            Operand::Dictionary(all) => [b"<<", &list(all)[..], b">>"].concat(),
            Operand::Other(word) => word.to_vec(),
        }
    }
}

/// The operands of one operator. They are asked for from the last, as PDFium does: what is too
/// much before them does not count.
#[derive(Debug, Default)]
pub struct Operands<'a>(Vec<Operand<'a>>);

impl<'a> Operands<'a> {
    pub fn read(bytes: &'a [u8]) -> Operands<'a> {
        let mut all = Operands::read_all(bytes);
        let extra = all.0.len().saturating_sub(MOST);
        all.0.drain(..extra);
        all
    }

    /// However many they are: the entries of an image are not operands of one operator.
    pub fn read_all(bytes: &'a [u8]) -> Operands<'a> {
        Operands(Values { bytes, at: 0 }.all())
    }

    pub fn all(&self) -> &[Operand<'a>] {
        &self.0
    }

    /// Counted from the last, which is 0.
    pub fn get(&self, from_last: usize) -> Option<&Operand<'a>> {
        let index = self.0.len().checked_sub(from_last + 1)?;
        self.0.get(index)
    }

    /// 0 when it is not there, as for PDFium.
    pub fn number(&self, from_last: usize) -> f64 {
        match self.get(from_last) {
            Some(Operand::Number(number)) => *number,
            _ => 0.0,
        }
    }

    pub fn name(&self, from_last: usize) -> Option<&[u8]> {
        match self.get(from_last) {
            Some(Operand::Name(name)) => Some(name),
            _ => None,
        }
    }
}

struct Values<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Values<'a> {
    fn all(mut self) -> Vec<Operand<'a>> {
        // The arrays and dictionaries that are open, from the outermost.
        let mut open: Vec<Vec<Operand>> = vec![Vec::new()];
        let mut too_deep = 0usize;
        while let Some(&byte) = self.bytes.get(self.at) {
            let start = self.at;
            self.at += 1;
            let twice = self.bytes.get(self.at) == Some(&byte);
            let value = match byte {
                _ if is_space(byte) => continue,
                b'%' => {
                    self.word(|byte| matches!(byte, b'\n' | b'\r'));
                    continue;
                }
                b'[' | b'<' if byte == b'[' || twice => {
                    self.at += usize::from(byte == b'<');
                    if open.len() > DEEPEST {
                        too_deep += 1;
                    } else {
                        open.push(Vec::new());
                    }
                    continue;
                }
                b']' | b'>' if byte == b']' || twice => {
                    self.at += usize::from(byte == b'>');
                    if too_deep > 0 {
                        too_deep -= 1;
                        continue;
                    }
                    if open.len() == 1 {
                        continue;
                    }
                    let inside = open.pop().unwrap_or_default();
                    if byte == b']' {
                        Operand::Array(inside)
                    } else {
                        Operand::Dictionary(inside)
                    }
                }
                b'(' => Operand::Text(self.text()),
                b'<' => Operand::Text(Cow::Owned(self.hex())),
                b'/' => {
                    let name = self.word(|byte| is_space(byte) || is_delimiter(byte));
                    Operand::Name(unescaped(name))
                }
                b')' | b'>' | b'{' | b'}' => continue,
                _ => {
                    self.at = start;
                    number(self.word(|byte| is_space(byte) || is_delimiter(byte)))
                }
            };
            if too_deep == 0
                && let Some(inside) = open.last_mut()
            {
                inside.push(value);
            }
        }
        while open.len() > 1 {
            let inside = open.pop().unwrap_or_default();
            if let Some(outer) = open.last_mut() {
                outer.push(Operand::Array(inside));
            }
        }
        open.pop().unwrap_or_default()
    }

    fn word(&mut self, ends: impl Fn(u8) -> bool) -> &'a [u8] {
        let rest = &self.bytes[self.at..];
        let length = rest.iter().position(|&byte| ends(byte));
        let word = &rest[..length.unwrap_or(rest.len())];
        self.at += word.len();
        word
    }

    fn text(&mut self) -> Cow<'a, [u8]> {
        let rest = &self.bytes[self.at..];
        let special = |byte: &u8| matches!(byte, b'(' | b')' | b'\\' | b'\r');
        if let Some(end) = rest.iter().position(special)
            && rest[end] == b')'
        {
            self.at += end + 1;
            return Cow::Borrowed(&rest[..end]);
        }
        let mut text = Vec::new();
        let mut depth = 0;
        while let Some(byte) = self.next() {
            match byte {
                b'(' => depth += 1,
                b')' if depth == 0 => break,
                b')' => depth -= 1,
                b'\r' => {
                    self.skip(b'\n');
                    text.push(b'\n');
                    continue;
                }
                b'\\' => {
                    text.extend(self.escaped());
                    continue;
                }
                _ => {}
            }
            text.push(byte);
        }
        Cow::Owned(text)
    }

    /// What a backslash and the bytes after it are.
    fn escaped(&mut self) -> Option<u8> {
        let byte = self.next()?;
        Some(match byte {
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'b' => 8,
            b'f' => 12,
            // The line goes on.
            b'\n' => return None,
            b'\r' => {
                self.skip(b'\n');
                return None;
            }
            b'0'..=b'7' => {
                let mut code = u32::from(byte - b'0');
                for _ in 0..2 {
                    let Some(digit @ b'0'..=b'7') = self.bytes.get(self.at).copied() else {
                        break;
                    };
                    self.at += 1;
                    code = code * 8 + u32::from(digit - b'0');
                }
                code as u8
            }
            other => other,
        })
    }

    fn next(&mut self) -> Option<u8> {
        let byte = self.bytes.get(self.at).copied();
        self.at += usize::from(byte.is_some());
        byte
    }

    fn skip(&mut self, byte: u8) {
        self.at += usize::from(self.bytes.get(self.at) == Some(&byte));
    }

    fn hex(&mut self) -> Vec<u8> {
        let digits = self.word(|byte| byte == b'>');
        self.at = (self.at + 1).min(self.bytes.len());
        let digits = digits.iter().filter_map(|&byte| hex_digit(byte));
        let mut text = Vec::new();
        let mut first = None;
        for digit in digits {
            match first.take() {
                Some(high) => text.push(high << 4 | digit),
                None => first = Some(digit),
            }
        }
        text.extend(first.map(|high| high << 4));
        text
    }
}

fn hex_digit(byte: u8) -> Option<u8> {
    (byte as char).to_digit(16).map(|digit| digit as u8)
}

fn unescaped(name: &[u8]) -> Cow<'_, [u8]> {
    if !name.contains(&b'#') {
        return Cow::Borrowed(name);
    }
    let mut result = Vec::with_capacity(name.len());
    let mut rest = name;
    while let Some((&byte, after)) = rest.split_first() {
        rest = after;
        if byte == b'#'
            && let [high, low, after @ ..] = after
            && let (Some(high), Some(low)) = (hex_digit(*high), hex_digit(*low))
        {
            result.push(high << 4 | low);
            rest = after;
        } else {
            result.push(byte);
        }
    }
    Cow::Owned(result)
}

/// As PDFium reads it: what follows the first number in the word is not looked at.
fn number(word: &[u8]) -> Operand<'_> {
    let is_number = |byte: &u8| matches!(byte, b'0'..=b'9' | b'+' | b'-' | b'.');
    if !word.iter().all(is_number) {
        return Operand::Other(word);
    }
    let signs = word.iter().take_while(|b| matches!(b, b'+' | b'-')).count();
    let (mut value, mut part, mut in_fraction) = (0.0, 1.0, false);
    for &byte in &word[signs..] {
        match byte {
            b'0'..=b'9' if in_fraction => {
                part /= 10.0;
                value += f64::from(byte - b'0') * part;
            }
            b'0'..=b'9' => value = value * 10.0 + f64::from(byte - b'0'),
            b'.' if !in_fraction => in_fraction = true,
            _ => break,
        }
    }
    // So large that nothing can be seen of it, but still a number.
    let value = f64::min(value, 1e30);
    let is_negative = word.first() == Some(&b'-');
    Operand::Number(if is_negative { -value } else { value })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(bytes: &[u8]) -> Operand<'_> {
        Operand::Text(Cow::Borrowed(bytes))
    }

    #[test]
    fn values_are_read() {
        let read =
            Operands::read(b"/A#20b [(a\\(\\051\\n(x)) -1.5<41 4>]<</K 3>> true .5 -7 --3 % 9\n");
        let expected = [
            Operand::Name(Cow::Borrowed(b"A b")),
            Operand::Array(vec![text(b"a()\n(x)"), Operand::Number(-1.5), text(b"A@")]),
            Operand::Dictionary(vec![
                Operand::Name(Cow::Borrowed(b"K")),
                Operand::Number(3.0),
            ]),
            Operand::Other(b"true"),
            Operand::Number(0.5),
            Operand::Number(-7.0),
            Operand::Number(-3.0),
        ];
        assert_eq!(read.all(), expected);
        assert_eq!(read.number(1), -7.0);
        assert_eq!((read.number(3), read.number(99)), (0.0, 0.0));
    }

    #[test]
    fn what_is_written_is_read_the_same() {
        let bytes = b"/A#20b#23/ [(a\\)\\001) -1.5 [/x]] <</K true/L(\\377)>> .000001 null";
        let read = Operands::read_all(bytes);
        let written: Vec<Vec<u8>> = read.all().iter().map(Operand::written).collect();
        let written = written.join(&b' ');
        assert_eq!(Operands::read_all(&written).all(), read.all());
    }

    #[test]
    fn a_line_in_a_text_can_end_in_three_ways() {
        let read = Operands::read(b"(a\r\nb\rc\nd\\\r\ne\\\nf\\7x)");
        assert_eq!(read.all(), [text(b"a\nb\nc\ndef\x07x")]);
    }

    #[test]
    fn what_is_broken_still_ends() {
        for bytes in [
            b"(a\\".as_slice(),
            b"<4",
            b"[[<<(",
            b"]>>)",
            b"/",
            b"#",
            b"+-.",
        ] {
            Operands::read(bytes);
        }
        let deep = [b"[".repeat(100_000), b"1".to_vec(), b"]".repeat(100_000)].concat();
        assert_eq!(Operands::read(&deep).all().len(), 1);
        let long = "9".repeat(5000);
        assert_eq!(Operands::read(long.as_bytes()).number(0), 1e30);
        assert_eq!(Operands::read(&b"1 ".repeat(5000)).all().len(), MOST);
    }
}
