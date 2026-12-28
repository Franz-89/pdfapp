//! Keeping a repaired file from showing wrong text.
//!
//! A code in a text means a letter only through its font. When a font of a damaged file is
//! gone, or its program is gone and nothing else says what the codes mean, a reader would draw
//! whatever it guesses, as if it were the text. Such text is taken out of the content.
//! Fonts are never replaced: where the codes are known, the reader finds a similar one by
//! itself.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use qpdf::{
    QPdf, QPdfArray, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream,
    StreamDecodeLevel,
};

use crate::document;
use crate::tools::compress::content::{
    after_inline_image, after_string, after_word, is_space, unescape,
};

/// Forms inside forms, deeper than any real document.
const DEEPEST: u32 = 16;

/// What can still be shown with a font.
enum Usable {
    Whole,
    /// Only these codes, each written as the bytes given: a ligature as its letters.
    Codes(Box<[Option<Vec<u8>>; 256]>),
    Nothing,
}

/// What is left of a content stream.
struct Cleaned {
    /// The new content, when something had to be taken out.
    changed: Option<Vec<u8>>,
    /// Some text or image is still there.
    visible: bool,
    /// Some line or area is painted.
    painted: bool,
}

pub(super) struct Cleaner<'a> {
    pdf: &'a QPdf,
    /// Some font was not there as it should.
    pub(super) lost: bool,
    /// Forms already cleaned, and what came out of it: several pages share them.
    forms: HashMap<(u32, u32), (bool, bool)>,
    open: HashSet<(u32, u32)>,
}

impl<'a> Cleaner<'a> {
    pub(super) fn new(pdf: &'a QPdf) -> Self {
        Self {
            pdf,
            lost: false,
            forms: HashMap::new(),
            open: HashSet::new(),
        }
    }

    /// Cleans a page, its forms and its annotations, and tells whether there is something to
    /// see on it. Lines and boxes around a text that is gone are not enough.
    pub(super) fn clean(&mut self, page: &QPdfDictionary) -> bool {
        let resources = document::inherited(page, "/Resources").and_then(document::dict);
        let (content, damaged) = content_of(page);
        let cleaned = self.content(&content, resources.as_ref(), 0);
        let changed = cleaned.0.changed.is_some() || cleaned.1;
        if let Some(content) = cleaned.0.changed {
            page.set("/Contents", self.pdf.new_stream(content));
        }
        let mut annotated = false;
        let annotations = page.get("/Annots").and_then(document::array);
        for annotation in annotations.iter().flat_map(QPdfArray::iter) {
            let Some(annotation) = document::dict(annotation) else {
                continue;
            };
            // Hidden, or only for printing.
            let flags = annotation.get("/F").and_then(document::number);
            let shown = flags.unwrap_or(0.0) as i64 & (2 | 32) == 0;
            let normal = annotation
                .get("/AP")
                .and_then(document::dict)
                .and_then(|appearance| appearance.get("/N"));
            let forms = match normal {
                // One appearance for each state of a button.
                Some(states) if states.get_type() == QPdfObjectType::Dictionary => {
                    let states = QPdfDictionary::from(states);
                    let keys = states.keys();
                    keys.iter().filter_map(|key| states.get(key)).collect()
                }
                form => form.into_iter().collect::<Vec<_>>(),
            };
            for form in forms {
                let (_, visible) = self.form(form, None, 1);
                annotated |= visible && shown;
            }
        }
        // A stream that is damaged half way is still drawn up to there.
        cleaned.0.visible || annotated || (!changed && (cleaned.0.painted || damaged))
    }

    /// Cleans a form in place. Tells whether something was taken from it and whether there is
    /// something to see in it.
    fn form(
        &mut self,
        object: QPdfObject,
        outer: Option<&QPdfDictionary>,
        depth: u32,
    ) -> (bool, bool) {
        if object.get_type() != QPdfObjectType::Stream || depth > DEEPEST {
            return (false, false);
        }
        let id = (object.get_id(), object.get_generation());
        if let Some(&done) = self.forms.get(&id) {
            return done;
        }
        // One that draws itself.
        if !self.open.insert(id) {
            return (false, false);
        }
        let stream = QPdfStream::from(object);
        let resources = stream
            .get_dictionary()
            .get("/Resources")
            .and_then(document::dict);
        let done = match stream.get_data(StreamDecodeLevel::Generalized) {
            Ok(data) => {
                let (cleaned, inside) = self.content(&data, resources.as_ref().or(outer), depth);
                let changed = cleaned.changed.is_some();
                if let Some(content) = cleaned.changed {
                    stream.replace_data(content, self.pdf.new_null(), self.pdf.new_null());
                }
                let changed = changed || inside;
                (changed, cleaned.visible || (!changed && cleaned.painted))
            }
            Err(_) => (false, false),
        };
        self.open.remove(&id);
        self.forms.insert(id, done);
        done
    }

    /// Also tells whether something was taken from a form that the content draws.
    fn content(
        &mut self,
        content: &[u8],
        resources: Option<&QPdfDictionary>,
        depth: u32,
    ) -> (Cleaned, bool) {
        let category = |name: &str| resources.and_then(|r| r.get(name)).and_then(document::dict);
        let (fonts, objects, states) = (
            category("/Font"),
            category("/XObject"),
            category("/ExtGState"),
        );
        let (commands, read_up_to) = commands(content);
        let nothing = Rc::new(Usable::Nothing);
        let mut known: HashMap<String, Rc<Usable>> = HashMap::new();
        // Until a font is chosen, nothing says what a text means.
        let mut font = nothing.clone();
        let mut saved = Vec::new();
        let mut edits: Vec<(Range<usize>, Vec<u8>)> = Vec::new();
        let mut visible = false;
        let mut painted = false;
        let mut inside = false;
        for command in &commands {
            let operand = |from_end: usize| {
                command
                    .operands
                    .len()
                    .checked_sub(from_end)
                    .map(|index| &content[command.operands[index].clone()])
            };
            match &content[command.operator.clone()] {
                b"q" => saved.push(font.clone()),
                b"Q" => font = saved.pop().unwrap_or(font),
                b"Tf" => {
                    if let Some(name) = operand(2).filter(|name| name.starts_with(b"/")) {
                        let name = unescape(name);
                        font = match known.get(&name) {
                            Some(usable) => usable.clone(),
                            None => {
                                let entry = fonts.as_ref().and_then(|f| f.get(&name));
                                let usable = Rc::new(self.font(entry));
                                known.insert(name, usable.clone());
                                usable
                            }
                        };
                    }
                }
                // A graphics state may choose the font too.
                b"gs" => {
                    let chosen = operand(1)
                        .and_then(|name| states.as_ref()?.get(&unescape(name)))
                        .and_then(document::dict)
                        .and_then(|state| state.get("/Font"))
                        .and_then(document::array);
                    if let Some(chosen) = chosen {
                        font = Rc::new(self.font(chosen.get(0)));
                    }
                }
                operator @ (b"Tj" | b"TJ" | b"'" | b"\"") => {
                    let Some(text) = operand(1) else {
                        continue;
                    };
                    // What `'` and `"` do besides showing the text.
                    let mut instead = match operator {
                        b"'" => b"T*".to_vec(),
                        b"\"" => match (operand(3), operand(2)) {
                            (Some(word), Some(letter)) => {
                                [word, b" Tw ", letter, b" Tc T*"].concat()
                            }
                            _ => b"T*".to_vec(),
                        },
                        _ => Vec::new(),
                    };
                    match &*font {
                        Usable::Whole => visible = true,
                        Usable::Nothing => edits.push((command.whole.clone(), instead)),
                        Usable::Codes(codes) => {
                            let (rewritten, altered, left) = translate(text, codes);
                            visible |= left;
                            if altered {
                                self.lost = true;
                                if !instead.is_empty() {
                                    instead.push(b' ');
                                }
                                instead.extend(rewritten);
                                instead.extend(b" TJ");
                                edits.push((command.whole.clone(), instead));
                            }
                        }
                    }
                }
                b"Do" => {
                    let object = operand(1).and_then(|n| objects.as_ref()?.get(&unescape(n)));
                    match object {
                        Some(object) if is_form(&object) => {
                            let (changed, seen) = self.form(object, resources, depth + 1);
                            inside |= changed;
                            visible |= seen;
                        }
                        Some(_) => visible = true,
                        None => {}
                    }
                }
                b"BI" | b"sh" => visible = true,
                b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" => painted = true,
                _ => {}
            }
        }
        let changed = (!edits.is_empty()).then(|| {
            let mut out = Vec::with_capacity(content.len());
            let mut copied = 0;
            for (range, instead) in edits {
                out.extend_from_slice(&content[copied..range.start]);
                out.extend(instead);
                out.push(b'\n');
                copied = range.end;
            }
            // After something that cannot be read there may be any text: it goes too.
            out.extend_from_slice(&content[copied..read_up_to.max(copied)]);
            out
        });
        let cleaned = Cleaned {
            changed,
            visible,
            painted,
        };
        (cleaned, inside)
    }

    /// What can be shown with the font of a resource entry, noting whether it was lost.
    fn font(&mut self, entry: Option<QPdfObject>) -> Usable {
        let Some(font) = entry.and_then(document::dict) else {
            self.lost = true;
            return Usable::Nothing;
        };
        let name_of = |key: &str| name(font.get(key));
        let base = name_of("/BaseFont").unwrap_or_default();
        // `/ABCDEF+Name`: only the used part of the font was put in the file.
        let subset = base.len() > 8
            && base.as_bytes()[7] == b'+'
            && base.as_bytes()[1..7].iter().all(u8::is_ascii_uppercase);
        match name_of("/Subtype").as_deref() {
            // Its glyphs are drawings inside the file.
            Some("/Type3") => {
                let glyphs = font.get("/CharProcs").and_then(document::dict);
                let drawn = glyphs.is_some_and(|glyphs| {
                    glyphs
                        .keys()
                        .iter()
                        .any(|key| glyphs.get(key).is_some_and(readable_stream))
                });
                if drawn {
                    Usable::Whole
                } else {
                    self.lost = true;
                    Usable::Nothing
                }
            }
            Some("/Type0") => {
                let descendant = font
                    .get("/DescendantFonts")
                    .and_then(document::array)
                    .and_then(|fonts| fonts.get(0))
                    .and_then(document::dict);
                if descendant.as_ref().is_some_and(has_program) {
                    return Usable::Whole;
                }
                // The codes of an identity or private map are numbers of glyphs of the lost
                // program. Those of the standard maps are known.
                let map = name_of("/Encoding");
                let standard = map.is_some_and(|map| !map.starts_with("/Identity"));
                self.lost |= subset || !standard;
                if standard && descendant.is_some() {
                    Usable::Whole
                } else {
                    Usable::Nothing
                }
            }
            Some("/Type1" | "/MMType1" | "/TrueType") => {
                let embedded = names_a_program(&font);
                if has_program(&font) {
                    return Usable::Whole;
                }
                self.lost |= subset;
                let plain = if subset { "" } else { base.as_str() };
                // These two have their own, well known, codes.
                if matches!(plain, "/Symbol" | "/ZapfDingbats") {
                    return Usable::Whole;
                }
                let encoding = font.get("/Encoding");
                // Not in the file to begin with, with no encoding of its own and made of
                // Latin letters: the standard says what its codes are.
                if encoding.is_none()
                    && !subset
                    && !embedded
                    && !is_standard_font(plain)
                    && is_nonsymbolic(&font)
                {
                    return if name_of("/Subtype").as_deref() == Some("/TrueType") {
                        // Programs differ on what is beyond ASCII.
                        ascii_only()
                    } else {
                        Usable::Whole
                    };
                }
                let usable = codes(encoding, is_standard_font(plain));
                self.lost |= !matches!(usable, Usable::Whole);
                usable
            }
            _ => {
                self.lost = true;
                Usable::Nothing
            }
        }
    }
}

fn names_a_program(font: &QPdfDictionary) -> bool {
    font.get("/FontDescriptor")
        .and_then(document::dict)
        .is_some_and(|descriptor| {
            ["/FontFile", "/FontFile2", "/FontFile3"]
                .iter()
                .any(|key| descriptor.has(key))
        })
}

/// The flags of the font say that it has the usual Latin characters and nothing else.
fn is_nonsymbolic(font: &QPdfDictionary) -> bool {
    const SYMBOLIC: i64 = 1 << 2;
    const NONSYMBOLIC: i64 = 1 << 5;
    font.get("/FontDescriptor")
        .and_then(document::dict)
        .and_then(|descriptor| descriptor.get("/Flags"))
        .and_then(document::number)
        .is_some_and(|flags| flags as i64 & (SYMBOLIC | NONSYMBOLIC) == NONSYMBOLIC)
}

fn ascii_only() -> Usable {
    Usable::Codes(Box::new(std::array::from_fn(|code| {
        (32..127).contains(&code).then(|| vec![code as u8])
    })))
}

/// What the codes of a simple font without its program mean.
fn codes(encoding: Option<QPdfObject>, standard_font: bool) -> Usable {
    let base = |value: Option<QPdfObject>| {
        matches!(
            name(value).as_deref(),
            Some("/WinAnsiEncoding" | "/MacRomanEncoding" | "/StandardEncoding")
        )
    };
    let dictionary = match encoding {
        Some(value) if value.get_type() == QPdfObjectType::Dictionary => {
            QPdfDictionary::from(value)
        }
        Some(value) if base(Some(value.clone())) => return Usable::Whole,
        None if standard_font => return Usable::Whole,
        _ => return Usable::Nothing,
    };
    // Without a base, what is not listed comes from the lost program.
    let has_base = match dictionary.get("/BaseEncoding") {
        Some(value) => base(Some(value)),
        None => standard_font,
    };
    let mut codes: Box<[Option<Vec<u8>>; 256]> = Box::new(std::array::from_fn(|code| {
        (has_base && code >= 32).then(|| vec![code as u8])
    }));
    let mut names: HashMap<String, u8> = HashMap::new();
    let mut listed = Vec::new();
    let differences = dictionary.get("/Differences").and_then(document::array);
    let mut code = 0_usize;
    for item in differences.iter().flat_map(QPdfArray::iter) {
        if let Some(number) = document::number(item.clone()) {
            code = number.clamp(0.0, 256.0) as usize;
        } else if let Some(glyph) = name(Some(item))
            && code < 256
        {
            names.insert(glyph.clone(), code as u8);
            listed.push((code, glyph));
            code += 1;
        }
    }
    let letter = |letter: &str| {
        names
            .get(letter)
            .copied()
            .or_else(|| has_base.then(|| letter.as_bytes()[1]))
    };
    let mut altered = false;
    for (code, glyph) in &listed {
        codes[*code] = match glyph.as_str() {
            // Substitute fonts often lack these: their letters say the same.
            "/ff" | "/ffi" | "/ffl" => {
                altered = true;
                glyph[1..]
                    .chars()
                    .map(|c| letter(&format!("/{c}")))
                    .collect()
            }
            _ => is_known_glyph(glyph).then(|| vec![*code as u8]),
        };
        altered |= codes[*code].is_none();
    }
    if has_base && !altered {
        Usable::Whole
    } else {
        Usable::Codes(codes)
    }
}

fn is_known_glyph(name: &str) -> bool {
    const NAMES: &str = "space exclam quotedbl numbersign dollar percent ampersand quotesingle \
        quoteright quoteleft parenleft parenright asterisk plus comma hyphen period slash zero \
        one two three four five six seven eight nine colon semicolon less equal greater \
        question at bracketleft backslash bracketright asciicircum underscore grave braceleft \
        bar braceright asciitilde exclamdown cent sterling fraction yen florin section currency \
        quotedblleft guillemotleft guilsinglleft guilsinglright fi fl endash dagger daggerdbl \
        periodcentered paragraph bullet quotesinglbase quotedblbase quotedblright \
        guillemotright ellipsis perthousand questiondown acute circumflex tilde macron breve \
        dotaccent dieresis ring cedilla hungarumlaut ogonek caron emdash AE ordfeminine Lslash \
        Oslash OE ordmasculine ae dotlessi lslash oslash oe germandbls Euro Scaron Zcaron \
        scaron trademark zcaron Ydieresis brokenbar copyright logicalnot registered degree \
        plusminus twosuperior threesuperior mu onesuperior onequarter onehalf threequarters \
        Agrave Aacute Acircumflex Atilde Adieresis Aring Ccedilla Egrave Eacute Ecircumflex \
        Edieresis Igrave Iacute Icircumflex Idieresis Eth Ntilde Ograve Oacute Ocircumflex \
        Otilde Odieresis multiply Ugrave Uacute Ucircumflex Udieresis Yacute Thorn agrave \
        aacute acircumflex atilde adieresis aring ccedilla egrave eacute ecircumflex edieresis \
        igrave iacute icircumflex idieresis eth ntilde ograve oacute ocircumflex otilde \
        odieresis divide ugrave uacute ucircumflex udieresis yacute thorn ydieresis minus";
    let Some(name) = name.strip_prefix('/') else {
        return false;
    };
    let letter = name.len() == 1 && name.as_bytes()[0].is_ascii_alphabetic();
    let unicode = name.len() == 7
        && name.starts_with("uni")
        && name[3..].bytes().all(|b| b.is_ascii_hexdigit());
    letter || unicode || NAMES.split_ascii_whitespace().any(|known| known == name)
}

/// The fonts that every reader has, by their usual names.
fn is_standard_font(name: &str) -> bool {
    [
        "/Helvetica",
        "/Times-",
        "/Courier",
        "/Arial",
        "/TimesNewRoman",
    ]
    .iter()
    .any(|family| name.starts_with(family))
}

fn name(object: Option<QPdfObject>) -> Option<String> {
    object
        .filter(|object| object.get_type() == QPdfObjectType::Name)
        .map(|object| object.as_name())
}

fn readable_stream(object: QPdfObject) -> bool {
    object.get_type() == QPdfObjectType::Stream
        && QPdfStream::from(object)
            .get_data(StreamDecodeLevel::Generalized)
            .is_ok_and(|data| !data.is_empty())
}

/// Whether the font program is in the file and can be read. A broken one is taken out, so
/// that the reader looks for a substitute.
fn has_program(font: &QPdfDictionary) -> bool {
    let Some(descriptor) = font.get("/FontDescriptor").and_then(document::dict) else {
        return false;
    };
    for key in ["/FontFile", "/FontFile2", "/FontFile3"] {
        if let Some(program) = descriptor.get(key) {
            if readable_stream(program) {
                return true;
            }
            descriptor.remove(key);
        }
    }
    false
}

fn is_form(object: &QPdfObject) -> bool {
    object.get_type() == QPdfObjectType::Stream
        && name(
            QPdfStream::from(object.clone())
                .get_dictionary()
                .get("/Subtype"),
        )
        .as_deref()
            == Some("/Form")
}

/// The decoded content streams of a page, one after the other, and whether one of them
/// cannot be decoded.
pub(super) fn content_of(page: &QPdfDictionary) -> (Vec<u8>, bool) {
    let streams = match page.get("/Contents") {
        Some(contents) if contents.get_type() == QPdfObjectType::Array => {
            QPdfArray::from(contents).iter().collect()
        }
        contents => contents.into_iter().collect::<Vec<_>>(),
    };
    let mut content = Vec::new();
    let mut damaged = false;
    for stream in streams {
        if stream.get_type() != QPdfObjectType::Stream {
            continue;
        }
        match QPdfStream::from(stream).get_data(StreamDecodeLevel::Generalized) {
            Ok(data) => {
                content.extend_from_slice(&data);
                content.push(b'\n');
            }
            Err(_) => damaged = true,
        }
    }
    (content, damaged)
}

/// An operator with its operands, as places in the content.
pub(super) struct Command {
    pub(super) whole: Range<usize>,
    pub(super) operator: Range<usize>,
    pub(super) operands: Vec<Range<usize>>,
}

/// The commands, and up to where the content could be read.
pub(super) fn commands(content: &[u8]) -> (Vec<Command>, usize) {
    let mut found = Vec::new();
    let mut operands: Vec<Range<usize>> = Vec::new();
    // Where each open array or dictionary started.
    let mut open = Vec::new();
    let mut at = 0;
    let mut read = 0;
    while at < content.len() {
        let start = at;
        match content[at] {
            byte if is_space(byte) => {
                at += 1;
                continue;
            }
            b'%' => {
                while at < content.len() && !matches!(content[at], b'\n' | b'\r') {
                    at += 1;
                }
                continue;
            }
            b'(' => match after_string(content, at) {
                Some(end) => at = end,
                None => break,
            },
            b'[' => {
                open.push(at);
                at += 1;
                continue;
            }
            b'<' if content.get(at + 1) == Some(&b'<') => {
                open.push(at);
                at += 2;
                continue;
            }
            b'<' => match content[at..].iter().position(|&byte| byte == b'>') {
                Some(length) => at += length + 1,
                None => break,
            },
            b']' | b'>' => {
                let length = if content[at] == b']' { 1 } else { 2 };
                at = (at + length).min(content.len());
                let Some(begun) = open.pop() else { break };
                if open.is_empty() {
                    operands.push(begun..at);
                }
                continue;
            }
            b')' | b'{' | b'}' => break,
            b'/' => at = after_word(content, at + 1),
            b'+' | b'-' | b'.' | b'0'..=b'9' => at = after_word(content, at),
            _ => {
                at = after_word(content, at);
                if open.is_empty() {
                    if &content[start..at] == b"ID" {
                        match after_inline_image(content, at) {
                            Some(end) => at = end,
                            None => break,
                        }
                    }
                    let first = operands.first().map_or(start, |operand| operand.start);
                    found.push(Command {
                        whole: first..at,
                        operator: start..after_word(content, start),
                        operands: std::mem::take(&mut operands),
                    });
                    read = at;
                    continue;
                }
            }
        }
        if open.is_empty() {
            operands.push(start..at);
        }
    }
    (found, read)
}

/// The text of a `Tj` or `TJ` with only the codes that are known, as the array of a `TJ`;
/// whether something changed; whether something is left to read.
fn translate(text: &[u8], codes: &[Option<Vec<u8>>; 256]) -> (Vec<u8>, bool, bool) {
    let mut out = b"[".to_vec();
    let (mut altered, mut left) = (false, false);
    let mut at = 0;
    while at < text.len() {
        let (bytes, end) = match text[at] {
            b'(' => {
                let end = after_string(text, at).unwrap_or(text.len());
                (
                    literal(&text[at + 1..end.saturating_sub(1).max(at + 1)]),
                    end,
                )
            }
            b'<' => {
                let length = text[at..].iter().position(|&b| b == b'>');
                let end = length.map_or(text.len(), |length| at + length + 1);
                (hexadecimal(&text[at..end]), end)
            }
            // Numbers move the next letters: kept.
            b'+' | b'-' | b'.' | b'0'..=b'9' => {
                let end = after_word(text, at);
                out.extend_from_slice(&text[at..end]);
                out.push(b' ');
                at = end;
                continue;
            }
            _ => {
                at += 1;
                continue;
            }
        };
        out.push(b'<');
        for byte in bytes {
            match &codes[usize::from(byte)] {
                Some(written) => {
                    altered |= written[..] != [byte];
                    left |= byte != b' ';
                    for byte in written {
                        out.extend(format!("{byte:02X}").into_bytes());
                    }
                }
                None => altered = true,
            }
        }
        out.push(b'>');
        at = end;
    }
    out.push(b']');
    (out, altered, left)
}

/// The bytes of a literal string, without its parentheses.
fn literal(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.iter().copied().peekable();
    while let Some(byte) = bytes.next() {
        if byte != b'\\' {
            out.push(byte);
            continue;
        }
        match bytes.next() {
            Some(b'n') => out.push(b'\n'),
            Some(b'r') => out.push(b'\r'),
            Some(b't') => out.push(b'\t'),
            Some(b'b') => out.push(8),
            Some(b'f') => out.push(12),
            Some(digit @ b'0'..=b'7') => {
                let mut value = u32::from(digit - b'0');
                for _ in 0..2 {
                    let Some(next) = bytes.next_if(|b| (b'0'..=b'7').contains(b)) else {
                        break;
                    };
                    value = value * 8 + u32::from(next - b'0');
                }
                out.push(value as u8);
            }
            // A line that goes on.
            Some(b'\r') => {
                bytes.next_if_eq(&b'\n');
            }
            Some(b'\n') | None => {}
            Some(other) => out.push(other),
        }
    }
    out
}

/// The bytes of a `<...>` string.
fn hexadecimal(text: &[u8]) -> Vec<u8> {
    let mut digits: Vec<u8> = text
        .iter()
        .filter_map(|&b| char::from(b).to_digit(16))
        .map(|digit| digit as u8)
        .collect();
    // A missing last digit is a zero.
    if digits.len() % 2 == 1 {
        digits.push(0);
    }
    digits
        .as_chunks::<2>()
        .0
        .iter()
        .map(|[high, low]| high * 16 + low)
        .collect()
}
