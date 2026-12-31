//! How the content of a page ends: what must be closed before something else can be written after
//! it, so that it keeps neither its place, nor its colors, nor its clipping.
//!
//! One thing cannot be closed: an operator without its operands. Poppler stops reading the page there,
//! while the others go on.

/// What is read in the content of a page, one after the other as the readers do.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Ending {
    /// Where, in the content, a state is restored that was never saved. Readers ignore it. Once the
    /// whole content is inside a saved state it would restore that one, and move or color what
    /// comes next: a state saved just before it makes it again a thing that does nothing.
    pub unmatched: Vec<usize>,
    /// What closes all that was left open.
    pub closing: Vec<u8>,
    /// An image written in the content has fewer bytes than it declares. Some readers take them from
    /// what comes next, whatever it is: nothing can be added safely.
    pub takes_what_follows: bool,
}

/// Reads the content of a page to its end.
pub fn of(content: &[u8]) -> Ending {
    let mut reader = Reader::new(content);
    let mut state = State::default();
    let mut image_end: &[u8] = b"";
    let mut takes_what_follows = false;
    while let Some((start, word)) = reader.operator() {
        if word == b"BI" {
            match reader.inline_image() {
                Some(end) => image_end = end,
                None => takes_what_follows = true,
            }
        } else {
            state.after(start, word);
        }
    }
    // The innermost first.
    let mut closing: Vec<u8> = Vec::new();
    for open in reader.open.iter().rev() {
        closing.extend_from_slice(open.closed_by());
    }
    closing.extend_from_slice(image_end);
    let mut close = |times: usize, with: &str| {
        for _ in 0..times {
            closing.push(b' ');
            closing.extend_from_slice(with.as_bytes());
        }
    };
    close(state.has_path.into(), "n");
    close(state.in_text.into(), "ET");
    close(state.marked, "EMC");
    close(state.lenient, "EX");
    close(state.saved, "Q");
    Ending {
        unmatched: state.unmatched,
        closing,
        takes_what_follows,
    }
}

#[derive(Default)]
struct State {
    saved: usize,
    marked: usize,
    lenient: usize,
    in_text: bool,
    /// A path that is not painted yet: the next one would be added to it.
    has_path: bool,
    unmatched: Vec<usize>,
}

impl State {
    fn after(&mut self, start: usize, operator: &[u8]) {
        match operator {
            b"q" => self.saved += 1,
            b"Q" if self.saved == 0 => self.unmatched.push(start),
            b"Q" => self.saved -= 1,
            b"BT" => self.in_text = true,
            b"ET" => self.in_text = false,
            b"BMC" | b"BDC" => self.marked += 1,
            b"EMC" => self.marked = self.marked.saturating_sub(1),
            b"BX" => self.lenient += 1,
            b"EX" => self.lenient = self.lenient.saturating_sub(1),
            b"m" | b"l" | b"c" | b"v" | b"y" | b"re" => self.has_path = true,
            b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"S" | b"s" | b"n" => {
                self.has_path = false;
            }
            _ => {}
        }
    }
}

/// Something with a start and an end.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    Array,
    Dictionary,
    Text,
    /// After a backslash, which would take what closes the text as a part of it.
    TextEscape,
    Hex,
}

impl Open {
    fn closed_by(self) -> &'static [u8] {
        match self {
            Open::Array => b"]",
            Open::Dictionary => b">>",
            Open::Text => b")",
            Open::TextEscape => b"\\",
            Open::Hex => b">",
        }
    }
}

/// Finds the operators of a content, going over their values.
pub(crate) struct Reader<'a> {
    content: &'a [u8],
    at: usize,
    open: Vec<Open>,
}

pub(crate) fn is_space(byte: u8) -> bool {
    matches!(byte, 0 | 9 | 10 | 12 | 13 | 32)
}

pub(crate) fn is_delimiter(byte: u8) -> bool {
    matches!(
        byte,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

impl<'a> Reader<'a> {
    pub fn new(content: &'a [u8]) -> Reader<'a> {
        Reader {
            content,
            at: 0,
            open: Vec::new(),
        }
    }

    /// Where what is not read yet starts.
    pub fn at(&self) -> usize {
        self.at.min(self.content.len())
    }

    /// The next word that is not a value, and where it starts.
    pub fn operator(&mut self) -> Option<(usize, &'a [u8])> {
        loop {
            let (start, word) = self.word()?;
            let is_value = matches!(word[0], b'0'..=b'9' | b'+' | b'-' | b'.' | b'/');
            if !is_value && self.open.is_empty() {
                return Some((start, word));
            }
        }
    }

    /// The next number, name or operator. Goes over texts and comments, and remembers which arrays
    /// and dictionaries are open.
    fn word(&mut self) -> Option<(usize, &'a [u8])> {
        loop {
            let start = self.at;
            let byte = *self.content.get(start)?;
            self.at += 1;
            match byte {
                b'%' => self.skip_until(|byte| matches!(byte, b'\n' | b'\r')),
                b'(' => self.text(),
                b'<' if self.content.get(self.at) == Some(&b'<') => {
                    self.at += 1;
                    self.open.push(Open::Dictionary);
                }
                b'<' => {
                    self.skip_until(|byte| byte == b'>');
                    if self.at == self.content.len() {
                        self.open.push(Open::Hex);
                    }
                    self.at += 1;
                }
                b'>' if self.content.get(self.at) == Some(&b'>') => {
                    self.at += 1;
                    self.close(Open::Dictionary);
                }
                b'[' => self.open.push(Open::Array),
                b']' => self.close(Open::Array),
                b')' | b'>' | b'{' | b'}' => {}
                _ if is_space(byte) => {}
                _ => {
                    self.skip_until(|byte| is_space(byte) || is_delimiter(byte));
                    return Some((start, &self.content[start..self.at]));
                }
            }
        }
    }

    fn skip_until(&mut self, ends: impl Fn(u8) -> bool) {
        let rest = self.content.get(self.at..).unwrap_or_default();
        let length = rest.iter().position(|&byte| ends(byte));
        self.at += length.unwrap_or(rest.len());
    }

    fn close(&mut self, what: Open) {
        if self.open.last() == Some(&what) {
            self.open.pop();
        }
    }

    fn text(&mut self) {
        let mut depth = 1;
        while depth > 0 {
            let Some(&byte) = self.content.get(self.at) else {
                self.open.extend((0..depth).map(|_| Open::Text));
                return;
            };
            self.at += 1;
            match byte {
                b'\\' if self.at == self.content.len() => {
                    self.open.extend((0..depth).map(|_| Open::Text));
                    self.open.push(Open::TextEscape);
                    return;
                }
                b'\\' => self.at += 1,
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ => {}
            }
        }
    }

    /// Goes over an image written inside the content, whose bytes can look like anything. Returns
    /// what it needs to end, when it does not, or `None` when it has too few bytes.
    pub fn inline_image(&mut self) -> Option<&'static [u8]> {
        // Only what tells how long the bytes are.
        let (mut width, mut height, mut bits, mut samples) = (0, 0, 1, Some(1));
        let mut filter: &[u8] = b"";
        let mut key: &[u8] = b"";
        let mut in_array = false;
        loop {
            let Some((_, word)) = self.word() else {
                return Some(b" ID \nEI");
            };
            let was_in_array = std::mem::replace(&mut in_array, !self.open.is_empty());
            if was_in_array && !in_array {
                key = b"";
            }
            let number = || std::str::from_utf8(word).ok()?.parse::<usize>().ok();
            match (key, word) {
                (_, b"ID") => break,
                (b"/W" | b"/Width", _) => width = number().unwrap_or(0),
                (b"/H" | b"/Height", _) => height = number().unwrap_or(0),
                (b"/BPC" | b"/BitsPerComponent", _) => bits = number().unwrap_or(1),
                (b"/CS" | b"/ColorSpace", _) => {
                    samples = match word {
                        b"/G" | b"/DeviceGray" | b"/I" | b"/Indexed" => Some(1),
                        b"/RGB" | b"/DeviceRGB" => Some(3),
                        b"/CMYK" | b"/DeviceCMYK" => Some(4),
                        _ => None,
                    };
                }
                (b"/F" | b"/Filter", _) if filter.is_empty() => filter = word,
                _ => {}
            }
            if !in_array {
                // A name where the value before it has ended.
                let is_key = key.is_empty() && word.starts_with(b"/");
                key = if is_key { word } else { b"" };
            }
        }
        // The arrays of its dictionary are closed, or its bytes would not be found.
        self.open.clear();
        self.at += 1;
        let start = self.at.min(self.content.len());
        let mut is_measured = false;
        match (filter, samples) {
            (b"", Some(samples)) => {
                let row = width
                    .saturating_mul(samples)
                    .saturating_mul(bits)
                    .div_ceil(8);
                let length = row.saturating_mul(height);
                if length > self.content.len() - start {
                    return None;
                }
                self.at = start + length;
                is_measured = true;
            }
            (b"/A85" | b"/ASCII85Decode", _) => self.skip_until(|byte| byte == b'~'),
            (b"/AHx" | b"/ASCIIHexDecode", _) => self.skip_until(|byte| byte == b'>'),
            _ => {}
        }
        if self.end_of_image() {
            return Some(b"");
        }
        // The end is there, but inside the bytes it declares.
        self.at = start;
        if is_measured && self.end_of_image() {
            return None;
        }
        self.at = self.content.len();
        Some(b"\nEI")
    }

    fn end_of_image(&mut self) -> bool {
        // What follows is content again, not bytes that by chance have the same letters.
        const LOOKED_AT: usize = 24;
        let rest = self.content.get(self.at..).unwrap_or_default();
        let ends = |(at, two): (usize, &[u8])| {
            let after = &rest[at + 2..];
            let after = &after[..after.len().min(LOOKED_AT)];
            let is_plain = |&byte: &u8| byte != 0 && (is_space(byte) || (32..127).contains(&byte));
            two == b"EI" && after.first().is_none_or(|&b| is_space(b)) && after.iter().all(is_plain)
        };
        match rest.windows(2).enumerate().find(|&pair| ends(pair)) {
            Some((at, _)) => {
                self.at += at + 2;
                true
            }
            None => {
                self.at = self.content.len();
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn check(content: &[u8], unmatched: &[usize], closing: &str) {
        let ending = of(content);
        let found = String::from_utf8(ending.closing).unwrap();
        assert_eq!((&ending.unmatched[..], found.trim()), (unmatched, closing));
    }

    #[test]
    fn a_whole_content_needs_nothing() {
        check(b"", &[], "");
        check(
            b"q 1 0 0 1 5 5 cm BT (Q) Tj [(q) -3 (\\)q)] TJ ET Q",
            &[],
            "",
        );
        check(
            b"% q\n/q gs <71> Tj /P << /MCID 0 /q [1 2] >> BDC EMC",
            &[],
            "",
        );
        check(b"0 0 5 5 re W n 0 0 5 5 re f*", &[], "");
    }

    #[test]
    fn what_is_left_open_is_closed_from_the_inside() {
        check(b"q q Q q", &[], "Q Q");
        check(b"q /OC /L BDC BT 5 0 Td", &[], "ET EMC Q");
        check(b"q 0 0 5 5 re", &[], "n Q");
        check(b"0 0 5 5 re W n q BX", &[], "EX Q");
    }

    #[test]
    fn a_content_cut_in_the_middle_of_a_value_is_closed() {
        check(b"BT (a(b", &[], ")) ET");
        check(b"BT (a\\", &[], "\\) ET");
        check(b"BT [(a) <4", &[], ">] ET");
        check(b"BT <41", &[], "> ET");
        check(b"/P << /MCID [0", &[], "]>>");
        check(b"q 1 0 0", &[], "Q");
    }

    #[test]
    fn a_state_restored_without_being_saved_is_found() {
        check(b"Q 1 0 0 rg q Q Q", &[0, 15], "");
        check(b"q Q(Q)Q", &[6], "");
    }

    #[test]
    fn an_image_with_too_few_bytes_is_noticed() {
        let image = |bytes: usize, after: &str| {
            let start = b"q BI /W 9 /H 9 /BPC 8 /CS /G ID ".to_vec();
            let content = [start, vec![7; bytes], after.into()].concat();
            of(&content).takes_what_follows
        };
        assert!(!image(81, " EI Q"));
        assert!(!image(90, " EI Q"), "too many do no harm");
        assert!(!image(81, ""), "it only lacks its end");
        assert!(image(71, " EI Q"));
        assert!(image(3, ""));
        assert!(image(
            40,
            " EI Q BT (a text that goes on for long enough) Tj ET Q"
        ));
    }

    #[test]
    fn the_bytes_of_an_image_are_not_operators() {
        check(b"q BI /W 4 /H 2 /BPC 8 /CS /G ID q EI q q EI Q", &[], "");
        check(
            b"BI /W 9 /H 9 /F /Fl ID \x00q EI \x99 ( q\x01\nEI q",
            &[],
            "Q",
        );
        check(b"BI /W 9 /H 9 /F [/A85 /Fl] ID q EI q q~> EI", &[], "");
        check(b"BI /W 9 /H 9 /F /Fl ID \x00q", &[], "EI");
        check(b"BI /W 9", &[], "ID \nEI");
        let mask = b"BI /IM true /D [1 0] /W 8 /H 2 ID (( EI Q";
        check(mask, &[mask.len() - 1], "");
    }
}
