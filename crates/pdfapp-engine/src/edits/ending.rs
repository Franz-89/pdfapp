//! How the content of a page ends: what must be closed before something else can be written after
//! it, so that it keeps neither its place, nor its colors, nor its clipping.
//!
//! One thing cannot be closed: an operator without its operands. Poppler stops reading the page there,
//! while the others go on.

use flate2::{Decompress, FlushDecompress, Status};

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
    /// What can still be spent, in the whole content, to find where images end. After that the first
    /// place that can be is the end: a content made on purpose would take minutes.
    left: usize,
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
        Reader::within(content, usize::MAX)
    }

    /// Like [`Reader::new`], with no more than so much to spend: see [`Reader::left`].
    pub fn within(content: &'a [u8], left: usize) -> Reader<'a> {
        Reader {
            content,
            at: 0,
            open: Vec::new(),
            left: left.min(128 << 20),
        }
    }

    /// Where what is not read yet starts.
    pub fn at(&self) -> usize {
        self.at.min(self.content.len())
    }

    /// What can still be spent to find where images end.
    pub fn left(&self) -> usize {
        self.left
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
        let is_measured = match (filter, samples) {
            (b"", Some(samples)) => {
                let row = width.saturating_mul(samples).saturating_mul(bits);
                let length = row.div_ceil(8).saturating_mul(height);
                if length > self.content.len() - start {
                    return None;
                }
                self.at = start + length;
                true
            }
            // What is not of these ends them too: the end can be missing.
            (b"/A85" | b"/ASCII85Decode", _) => {
                self.skip_until(|byte| {
                    !is_space(byte) && !(b'!'..=b'u').contains(&byte) && byte != b'z'
                });
                self.goes_over(b"~>") || self.goes_over(b"~")
            }
            (b"/AHx" | b"/ASCIIHexDecode", _) => {
                self.skip_until(|byte| !is_space(byte) && !byte.is_ascii_hexdigit());
                self.goes_over(b">")
            }
            (b"/Fl" | b"/FlateDecode", _) => self.skip_packed(),
            _ => false,
        };
        if is_measured && self.is_at_end_of_image() {
            return Some(b"");
        }
        let measured = self.at;
        self.at = start;
        if !self.find_end_of_image() {
            return Some(b"\nEI");
        }
        // The end is there, but inside the bytes it declares.
        (!is_measured || self.at > measured).then_some(b"")
    }

    fn goes_over(&mut self, bytes: &[u8]) -> bool {
        let rest = self.content.get(self.at..).unwrap_or_default();
        let is_here = rest.starts_with(bytes);
        self.at += if is_here { bytes.len() } else { 0 };
        is_here
    }

    /// Goes over compressed bytes, which say themselves where they end. `false` when they do not, and
    /// when finding it costs too much.
    fn skip_packed(&mut self) -> bool {
        let mut packed = Decompress::new(true);
        let mut out = [0; 16 << 10];
        loop {
            let from = self.at + packed.total_in() as usize;
            let rest = self.content.get(from..).unwrap_or_default();
            let done = packed.decompress(rest, &mut out, FlushDecompress::None);
            let Some(left) = self.left.checked_sub(out.len()) else {
                self.left = 0;
                return false;
            };
            self.left = left;
            match done {
                Ok(Status::StreamEnd) => {
                    self.at += packed.total_in() as usize;
                    return true;
                }
                Ok(Status::Ok) if !rest.is_empty() => {}
                _ => return false,
            }
        }
    }

    /// Goes over the `EI` that is here, if it is.
    fn is_at_end_of_image(&mut self) -> bool {
        let rest = self.content.get(self.at..).unwrap_or_default();
        let blank = rest.iter().take_while(|&&byte| is_space(byte)).count();
        let is_end = rest[blank..].starts_with(b"EI") && is_apart(&rest[blank + 2..]);
        if is_end {
            self.at += blank + 2;
        }
        is_end
    }

    /// Goes over the next `EI` that is not a part of the bytes of an image, where the same letters can
    /// be by chance: after it there is a content, or at least plain text. When there is none it goes
    /// to the end.
    fn find_end_of_image(&mut self) -> bool {
        let rest = self.content.get(self.at..).unwrap_or_default();
        let ends = rest.windows(2).enumerate().filter(|(_, two)| *two == b"EI");
        let ends = ends.map(|(at, _)| at + 2);
        let (mut alone, mut looked_at) = (None, 0);
        for end in ends.filter(|&end| is_apart(&rest[end..])) {
            let after = &rest[end..];
            self.left = self.left.saturating_sub(end - looked_at + LOOKED_AT);
            looked_at = end;
            if self.left == 0 || is_plain(after) || is_content(after) {
                self.at += end;
                return true;
            }
            // What follows can be broken too.
            if alone.is_none()
                && end
                    .checked_sub(3)
                    .is_none_or(|before| is_space(rest[before]))
            {
                alone = Some(end);
            }
        }
        self.left = self.left.saturating_sub(rest.len() - looked_at);
        self.at += alone.unwrap_or(rest.len());
        alone.is_some()
    }
}

/// Whether a word ends before these bytes.
fn is_apart(rest: &[u8]) -> bool {
    rest.first()
        .is_none_or(|&byte| is_space(byte) || is_delimiter(byte))
}

/// Whether what follows is text that a person can read, as nearly all contents are, also with words that
/// no operator is.
fn is_plain(bytes: &[u8]) -> bool {
    let bytes = &bytes[..bytes.len().min(24)];
    let is_plain = |&byte: &u8| byte != 0 && (is_space(byte) || (32..127).contains(&byte));
    bytes.iter().all(is_plain)
}

/// How much of what follows an image says whether it is a content.
const LOOKED_AT: usize = 400;

/// Whether some bytes start as a content does: with operators that exist, whatever their texts have in
/// them.
fn is_content(bytes: &[u8]) -> bool {
    const OPERATORS: [&[u8]; 73] = [
        b"b", b"B", b"b*", b"B*", b"BDC", b"BI", b"BMC", b"BT", b"BX", b"c", b"cm", b"CS", b"cs",
        b"d", b"d0", b"d1", b"Do", b"DP", b"EMC", b"ET", b"EX", b"f", b"F", b"f*", b"G", b"g",
        b"gs", b"h", b"i", b"j", b"J", b"K", b"k", b"l", b"m", b"M", b"MP", b"n", b"q", b"Q",
        b"re", b"RG", b"rg", b"ri", b"s", b"S", b"SC", b"sc", b"SCN", b"scn", b"sh", b"T*", b"Tc",
        b"Td", b"TD", b"Tf", b"Tj", b"TJ", b"TL", b"Tm", b"Tr", b"Ts", b"Tw", b"Tz", b"v", b"w",
        b"W", b"W*", b"y", b"'", b"\"", b"true", b"false",
    ];
    let looked_at = &bytes[..bytes.len().min(LOOKED_AT)];
    let mut reader = Reader::new(looked_at);
    let mut known = 0;
    while let Some((start, word)) = reader.operator() {
        // The last word can be cut.
        let is_cut = looked_at.len() < bytes.len() && start + word.len() == looked_at.len();
        if word == b"BI" || is_cut {
            return true;
        }
        if !OPERATORS.contains(&word) {
            return false;
        }
        known += 1;
    }
    // Nothing but values, or a text without an end.
    known > 0 || looked_at.iter().all(|&byte| is_space(byte))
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

    /// Each of these made every image look at all the others.
    #[test]
    fn many_images_without_a_clear_end_take_no_time() {
        let packed = |zeros: usize| {
            let mut packed =
                flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
            std::io::Write::write_all(&mut packed, &vec![0; zeros]).unwrap();
            [
                b"BI/F/Fl ID ".as_slice(),
                &packed.finish().unwrap(),
                b" EI \x01 ",
            ]
            .concat()
        };
        for content in [
            b"BI/F/Fl ID EI x ".repeat(50_000),
            b"BI/F/Fl ID EI \x01 ".repeat(50_000),
            b"BI/F/A85 ID EI (\x01 ".repeat(50_000),
            b"BI ID ".repeat(50_000),
            packed(1 << 20).repeat(2000),
            [b"BI/F/Fl ID EI \x01 ".repeat(300), vec![b'E'; 8 << 20]].concat(),
        ] {
            let start = std::time::Instant::now();
            of(&content);
            let seconds = if cfg!(debug_assertions) { 20.0 } else { 0.5 };
            let took = start.elapsed().as_secs_f64();
            assert!(took < seconds, "{} {took}", content[..12].escape_ascii());
        }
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
        // Its length is known: what follows can be anything.
        check(
            b"q BI /W 1 /H 1 /BPC 8 /CS /G ID x EI Q\nBT (\xe9t\xe9) Tj q",
            &[],
            "ET Q",
        );
        check(
            b"BI /W 4 /H 2 /BPC 8 /CS /G ID a EI Q b\nEI(\x00\xe9)Tj q",
            &[],
            "Q",
        );
        check(b"BI /W 1 /H 1 /F /AHx ID 00 > EI <\xe9> q", &[], "Q");
        // It is not: what follows has operators, whatever its texts are.
        check(
            b"q BI /W 9 /F /Fl ID \x00 EI\x01q EI Q q BT (\xe9 \x00\xff) Tj",
            &[],
            "ET Q",
        );
        let two =
            b"BI /W 9 /F /Fl ID \x00\xff EI q (\xe9) Tj BI /W 9 /F /Fl ID \x00 EI (\x99) Tj q";
        check(two, &[], "Q Q");
        // A text so long that its operator is not seen.
        let long = [
            b"BI /W 9 /F /Fl ID \x00\xff\nEI (".to_vec(),
            vec![0xe9; 900],
            b") Tj q".to_vec(),
        ];
        check(&long.concat(), &[], "Q");
        // Words that no operator is, and an image after.
        let nan =
            b"q BI /W 9 /F /Fl ID \x00\xff EI Q BT nan 0 0 rg (A) Tj ET q BI /F /Fl ID \x00 EI";
        check(nan, &[], "Q");
        // Without its end mark, and with one in the page after.
        check(
            b"BI /F /A85 ID abc EI q (~>) Tj BI /F /AHx ID 00 EI q (>) Tj",
            &[],
            "Q Q",
        );
        // Compressed bytes say where they end, whatever is in them and after.
        let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::none());
        std::io::Write::write_all(&mut packed, b"\x01 EI Q q q (a) Tj ").unwrap();
        let packed = packed.finish().unwrap();
        let exact = [b"BI /F /Fl ID ".as_slice(), &packed, b"\nEI \x80 q"].concat();
        check(&exact, &[], "Q");
        let mask = b"BI /IM true /D [1 0] /W 8 /H 2 ID (( EI Q";
        check(mask, &[mask.len() - 1], "");
    }
}
