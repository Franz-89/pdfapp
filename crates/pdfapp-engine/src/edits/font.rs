//! The included fonts inside a document, with only the letters it uses.

use std::collections::HashMap;
use std::fmt::Write;
use std::hash::{DefaultHasher, Hash, Hasher};

use pdfapp_core::PdfError;
use pdfapp_page::{Family, FontId, Fonts};
use qpdf::{QPdf, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfStream};
use subsetter::GlyphRemapper;

use crate::assemble::object::{Id, id, new_indirect};
use crate::images::{deflate, object, stream};

/// A font of a document. Its letters are collected while the pages are written, and then
/// [`UsedFont::finish`] puts them in the document.
pub struct UsedFont {
    id: FontId,
    /// Empty until the end, so that the pages can refer to it.
    pub entry: QPdfDictionary,
    subset: GlyphRemapper,
    codes: HashMap<(u16, String), u16>,
    /// The glyph in the subset, its width and the text of each code, from 1.
    letters: Vec<Letter>,
}

struct Letter {
    glyph: u16,
    width: i64,
    text: String,
}

impl UsedFont {
    pub fn entry(&self) -> QPdfObject {
        self.entry.as_object().clone()
    }

    pub fn new(pdf: &QPdf, id: FontId) -> UsedFont {
        UsedFont {
            id,
            entry: new_indirect(pdf),
            subset: GlyphRemapper::new(),
            codes: HashMap::new(),
            letters: Vec::new(),
        }
    }

    /// The code of a glyph that stands for a text, and its width in thousandths of the size of the
    /// font. The same glyph has another code when it stands for something else: a code says only
    /// one thing to whoever copies the text.
    pub fn code(&mut self, fonts: &Fonts, glyph: u16, text: &str) -> Result<(u16, i64), PdfError> {
        let key = (glyph, text.to_owned());
        if let Some(&code) = self.codes.get(&key) {
            return Ok((code, self.letters[usize::from(code) - 1].width));
        }
        // Whole, as some readers cut what follows the point.
        let width = (fonts.advance(self.id, glyph) * 1000.0).round() as i64;
        self.letters.push(Letter {
            glyph: self.subset.remap(glyph),
            width,
            text: key.1.clone(),
        });
        let code = u16::try_from(self.letters.len())
            .map_err(|_| PdfError::internal("a font with more than 65,535 letters"))?;
        self.codes.insert(key, code);
        Ok((code, width))
    }

    pub fn finish(self, pdf: &QPdf) -> Result<(), PdfError> {
        let name = format!("{}+{}", self.tag(), self.id.postscript_name());
        let file = subsetter::subset(self.id.file(), 0, &self.subset)
            .map_err(|error| PdfError::internal(format!("the letters of a font: {error}")))?;
        let entries = format!("/Length1 {} /Filter /FlateDecode", file.len());
        let file = stream(pdf, &entries, &deflate(&file)?)?;

        let descriptor = self.descriptor(&name);
        let descriptor = QPdfDictionary::from(object(pdf, &descriptor)?.into_indirect());
        descriptor.set("/FontFile2", &file);

        let mut glyphs = vec![0, 0];
        for letter in &self.letters {
            glyphs.extend(letter.glyph.to_be_bytes());
        }
        let glyphs = stream(pdf, "/Filter /FlateDecode", &deflate(&glyphs)?)?;
        let texts = deflate(self.texts().as_bytes())?;
        let texts = stream(pdf, "/Filter /FlateDecode", &texts)?;
        let inner = self.write(pdf, &name, &texts)?;
        inner.set("/FontDescriptor", &descriptor);
        inner.set("/CIDToGIDMap", &glyphs);
        Ok(())
    }

    /// What a reader must know of the letters used until now, for who reads a page before the font is
    /// finished.
    pub fn describe(&self, pdf: &QPdf) -> Result<Id, PdfError> {
        let texts = stream(pdf, "", self.texts().as_bytes())?;
        self.write(pdf, self.id.postscript_name(), &texts)?;
        id(&self.entry).ok_or_else(|| PdfError::internal("a font that is no object"))
    }

    fn write(
        &self,
        pdf: &QPdf,
        name: &str,
        texts: &QPdfStream,
    ) -> Result<QPdfDictionary, PdfError> {
        let mut widths = String::new();
        for letter in &self.letters {
            let _ = write!(widths, " {}", letter.width);
        }
        let inner = format!(
            "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{name} /CIDSystemInfo \
             << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /W [1 [{widths} ]] >>"
        );
        let inner = QPdfDictionary::from(object(pdf, &inner)?.into_indirect());
        let inners = pdf.new_array();
        inners.push(&inner);
        for (key, value) in [
            ("/Type", "/Font"),
            ("/Subtype", "/Type0"),
            ("/BaseFont", &format!("/{name}")),
            ("/Encoding", "/Identity-H"),
        ] {
            self.entry.set(key, object(pdf, value)?);
        }
        self.entry.set("/DescendantFonts", &inners);
        self.entry.set("/ToUnicode", texts);
        Ok(inner)
    }

    /// Six letters that say that the font is not whole, different when its letters are.
    fn tag(&self) -> String {
        let mut hasher = DefaultHasher::new();
        self.subset.hash(&mut hasher);
        let mut left = hasher.finish();
        let letters = (0..6).map(|_| {
            let letter = b'A' + (left % 26) as u8;
            left /= 26;
            char::from(letter)
        });
        letters.collect()
    }

    fn descriptor(&self, name: &str) -> String {
        const FIXED: u32 = 1;
        const SERIF: u32 = 1 << 1;
        /// Its letters are not only those of the oldest set.
        const SYMBOLIC: u32 = 1 << 2;
        const ITALIC: u32 = 1 << 6;
        let mut flags = SYMBOLIC;
        match self.id.family {
            Family::Sans => {}
            Family::Serif => flags |= SERIF,
            Family::Mono => flags |= FIXED | SERIF,
        }
        if self.id.italic {
            flags |= ITALIC;
        }
        let tables = Tables(self.id.file());
        let em = f64::from(tables.number(b"head", 18));
        let measure = |table, at| {
            let value = f64::from(tables.number(table, at));
            (value * 1000.0 / em).round() as i64
        };
        let [left, bottom, right, top] = [36, 38, 40, 42].map(|at| measure(b"head", at));
        format!(
            "<< /Type /FontDescriptor /FontName /{name} /Flags {flags} \
             /FontBBox [{left} {bottom} {right} {top}] /ItalicAngle {} /Ascent {} /Descent {} \
             /CapHeight {} /StemV {} >>",
            tables.number(b"post", 4),
            measure(b"hhea", 4),
            measure(b"hhea", 6),
            measure(b"OS/2", 88),
            // Nowhere in the file: readers use it only to imitate a font that is missing.
            if self.id.bold { 140 } else { 80 },
        )
    }

    /// The text that each code stands for.
    fn texts(&self) -> String {
        let mut out = String::from(
            "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
             /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
             /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
             1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
        );
        let letters: Vec<_> = (1u16..).zip(&self.letters).collect();
        // No more in each part, says the format.
        for part in letters.chunks(100) {
            let _ = writeln!(out, "{} beginbfchar", part.len());
            for (code, letter) in part {
                let _ = write!(out, "<{code:04X}> <");
                for unit in letter.text.encode_utf16() {
                    let _ = write!(out, "{unit:04X}");
                }
                out.push_str(">\n");
            }
            out.push_str("endbfchar\n");
        }
        out.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
        out
    }
}

/// The tables of one of the included files, which are whole.
struct Tables(&'static [u8]);

impl Tables {
    fn number(&self, table: &[u8; 4], at: usize) -> i16 {
        let two = |at: usize| [self.0[at], self.0[at + 1]];
        let mut records = self.0[12..].as_chunks::<16>().0.iter();
        let record = records.find(|record| record.starts_with(table));
        let record = record.expect("the included fonts have all the tables");
        let start = u32::from_be_bytes([record[8], record[9], record[10], record[11]]);
        i16::from_be_bytes(two(start as usize + at))
    }
}
