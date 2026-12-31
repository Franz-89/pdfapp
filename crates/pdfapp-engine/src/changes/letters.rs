//! The letters of a line as [`Letters`] has them, and what each of them is in the document.

use std::collections::HashMap;

use pdfapp_core::PdfError;
use pdfapp_page::{Family, FontId, Letter, Letters, Matrix, Point, Style, Written};

use crate::content::PageContent;
use crate::content::font::{Code, Font};
use crate::content::lines::{InLine, Line};
use crate::content::pieces::seen_color;
use crate::edits::place;

/// The letters that a font can write besides those of the line. The largest fonts have thousands
/// that nobody types.
const MOST_LETTERS: usize = 3000;

/// The pieces of the shapes of all of them.
const MOST_SEGMENTS: usize = 300_000;

/// How wide a typed space is when the font has none and the line has no other.
const SPACE: f64 = 0.3;

/// What the parts of [`Letters`] are in the document.
pub struct LineLetters {
    pub letters: Letters,
    /// For each of [`Letters::styles`].
    pub styles: Vec<StyleSource>,
    /// For each of [`Letters::line`], in [`PageContent::letters`]. `None` for white without a letter.
    pub line: Vec<Option<u32>>,
}

impl LineLetters {
    /// The show of a letter of the line and its style, or those of the nearest one before it that is
    /// not only white.
    pub fn among(&self, page: &PageContent, index: u32) -> Option<(u32, u32)> {
        let index = index as usize;
        let before = (0..=index).rev();
        let at = before.chain(index..self.line.len());
        let mut found = at.filter_map(|at| Some((at, (*self.line.get(at)?)?)));
        let (at, letter) = found.next()?;
        let style = self.letters.line().get(at)?.style;
        Some((page.letters[letter as usize].show, style))
    }
}

pub struct StyleSource {
    /// In [`PageContent::shows`]: one that has this style.
    pub show: u32,
    /// For each of [`Style::letters`]. `None` for a space that is only white.
    pub codes: Vec<Option<Code>>,
}

/// From the page as it is written to a line: from its start, along it, with y going down.
pub fn to_line(page: &PageContent, line: &Line) -> Matrix {
    let start = page.to_view.apply(line.start);
    let along = page.to_view.apply(line.start + line.direction) - start;
    let along = along * (1.0 / along.length());
    let turn = Matrix {
        a: along.x,
        b: -along.y,
        c: along.y,
        d: along.x,
        e: -(along.x * start.x + along.y * start.y),
        f: along.y * start.x - along.x * start.y,
    };
    place::compose(turn, page.to_view)
}

/// `has_outlines` is for whoever draws them: they take the most time.
pub fn of(page: &PageContent, line: &Line, has_outlines: bool) -> Result<LineLetters, PdfError> {
    let mut styles = Styles {
        page,
        to_line: to_line(page, line),
        has_outlines,
        by_show: HashMap::new(),
        all: Vec::new(),
    };
    let mut written = Vec::with_capacity(line.letters.len());
    let mut indexes = Vec::with_capacity(line.letters.len());
    let (mut read, mut end) = (0, 0.0);
    for one in in_order_of_text(line) {
        let letter = &page.letters[one.letter as usize];
        let style = styles.of_show(letter.show);
        let at = styles.to_line.apply(letter.start);
        let letter_start = at.x;
        if !one.text.is_empty() {
            // What no letter says is white between two.
            if read < one.text.start {
                let making = &mut styles.all[style as usize];
                let at = Point::new(end, 0.0);
                let letter = making.white((letter_start - end) / making.shape.a);
                written.push(Written { style, letter, at });
                indexes.push(None);
            }
            read = one.text.end;
        }
        end = styles.to_line.apply(letter.end).x;
        let text = &line.text[one.text.start as usize..one.text.end as usize];
        written.push(Written {
            style,
            letter: styles.all[style as usize].letter(letter.code, text),
            at,
        });
        indexes.push(Some(one.letter));
    }
    let mut left = MOST_LETTERS;
    let (styles, sources): (Vec<Style>, Vec<StyleSource>) = styles
        .all
        .into_iter()
        .map(|making| making.finish(&mut left))
        .unzip();
    let letters = Letters::new(styles, written).map_err(|invalid| {
        PdfError::internal(format!("the letters of a line: {}", invalid.field))
    })?;
    if letters.text() != line.text {
        let detail = "the letters of a line do not say its text";
        return Err(PdfError::internal(detail));
    }
    Ok(LineLetters {
        letters,
        styles: sources,
        line: indexes,
    })
}

/// Those that say nothing, as the copies of others, go after the one that they are seen with.
fn in_order_of_text(line: &Line) -> Vec<&InLine> {
    let mut last = 0;
    let mut placed: Vec<(u32, &InLine)> = Vec::with_capacity(line.letters.len());
    for one in &line.letters {
        if !one.text.is_empty() {
            last = one.text.start;
        }
        placed.push((last, one));
    }
    placed.sort_by_key(|(start, one)| (*start, one.text.is_empty()));
    placed.into_iter().map(|(_, one)| one).collect()
}

struct Styles<'a> {
    page: &'a PageContent,
    to_line: Matrix,
    has_outlines: bool,
    by_show: HashMap<u32, u32>,
    all: Vec<Making<'a>>,
}

impl<'a> Styles<'a> {
    fn of_show(&mut self, index: u32) -> u32 {
        if let Some(&known) = self.by_show.get(&index) {
            return known;
        }
        let show = &self.page.shows[index as usize];
        let making = Making::new(self.page, index, self.to_line, self.has_outlines);
        let same = self.all.iter().position(|other| {
            let before = &self.page.shows[other.show as usize];
            before.state.font == show.state.font
                && self.page.is_same_paint(before.paint(), show.paint())
                && before.state.mode == show.state.mode
                && other.is_as(&making)
        });
        let style = same.unwrap_or_else(|| {
            self.all.push(making);
            self.all.len() - 1
        });
        self.by_show.insert(index, style as u32);
        style as u32
    }
}

/// A style whose letters are being gathered.
struct Making<'a> {
    show: u32,
    font: &'a Font,
    shape: Matrix,
    spacing: f64,
    /// What a space of one byte is wider by, where the size of the font is 1.
    word_space: f64,
    color: pdfapp_page::Color,
    has_outlines: bool,
    letters: Vec<Letter>,
    codes: Vec<Option<Code>>,
    known: HashMap<(Code, String), u32>,
    /// The letter for white.
    white: Option<u32>,
}

impl<'a> Making<'a> {
    fn new(page: &'a PageContent, index: u32, to_line: Matrix, has_outlines: bool) -> Making<'a> {
        let show = &page.shows[index as usize];
        let state = &show.state;
        let shape = place::compose(to_line, show.to_page());
        let along = |x: f64| shape.apply(Point::new(x, 0.0)).x - shape.e;
        let font = page.font(show);
        let mut making = Making {
            show: index,
            font,
            // The letters of a font go up.
            // Those of the included ones are as tall as their size, these as their own box.
            shape: {
                let size = state.size * font.em;
                let shape = shape.after(size * state.stretch, -size, Point::default());
                Matrix {
                    e: 0.0,
                    f: 0.0,
                    ..shape
                }
            },
            spacing: along(state.letter_space * state.stretch),
            word_space: state.word_space / (state.size * font.em),
            color: show.paint().color.map_or(BLACK, seen_color),
            has_outlines,
            letters: Vec::new(),
            codes: Vec::new(),
            known: HashMap::new(),
            white: None,
        };
        // Before white, which is only for a font without it.
        let says_space = |code: &&Code| font.glyph(**code).characters.as_deref() == Some(" ");
        if let Some(space) = font.typeable().iter().find(says_space) {
            making.letter(*space, " ");
        }
        making
    }

    fn is_as(&self, other: &Making) -> bool {
        let near = |a: f64, b: f64, size: f64| (a - b).abs() <= 1e-4 * size.abs().max(1e-9);
        let (a, b) = (self.shape, other.shape);
        let size = b.a.abs() + b.b.abs() + b.c.abs() + b.d.abs();
        near(a.a, b.a, size)
            && near(a.b, b.b, size)
            && near(a.c, b.c, size)
            && near(a.d, b.d, size)
            && near(self.spacing, other.spacing, size)
            && near(self.word_space, other.word_space, 1.0)
    }

    fn letter(&mut self, code: Code, text: &str) -> u32 {
        let key = (code, text.to_owned());
        if let Some(&known) = self.known.get(&key) {
            return known;
        }
        let is_space = code.length == 1 && code.value == 32;
        let outline = self.has_outlines.then(|| self.font.outline(code)).flatten();
        self.letters.push(Letter {
            text: key.1.clone(),
            outline,
            width: self.font.glyph(code).width / self.font.em
                + if is_space { self.word_space } else { 0.0 },
        });
        self.codes.push(Some(code));
        let index = self.letters.len() as u32 - 1;
        self.known.insert(key, index);
        index
    }

    /// White without a letter. One that is typed is as wide as the first of the line.
    fn white(&mut self, width: f64) -> u32 {
        if let Some(index) = self.white {
            return index;
        }
        self.letters.push(Letter {
            text: " ".into(),
            outline: Some(Default::default()),
            width: if (0.1..1.0).contains(&width) {
                width
            } else {
                SPACE
            },
        });
        self.codes.push(None);
        let index = self.letters.len() as u32 - 1;
        self.white = Some(index);
        index
    }

    /// Adds what else the font can write.
    fn finish(mut self, left: &mut usize) -> (Style, StyleSource) {
        self.white(SPACE);
        let mut segments = 0;
        for &code in self.font.typeable() {
            if *left == 0 || segments > MOST_SEGMENTS {
                break;
            }
            let Some(text) = self.font.glyph(code).characters else {
                continue;
            };
            let count = self.letters.len();
            let index = self.letter(code, &text) as usize;
            if self.letters.len() > count {
                *left -= 1;
                let outline = self.letters[index].outline.as_ref();
                segments += outline.map_or(0, |outline| outline.segments.len());
            }
        }
        let style = Style {
            letters: self.letters,
            shape: self.shape,
            spacing: self.spacing,
            color: self.color,
            similar: similar(self.font),
        };
        let source = StyleSource {
            show: self.show,
            codes: self.codes,
        };
        (style, source)
    }
}

const BLACK: pdfapp_page::Color = pdfapp_page::Color(0, 0, 0);

/// The included font that looks most like another one, as far as its name and its flags say.
fn similar(font: &Font) -> FontId {
    const FIXED: i64 = 1;
    const SERIF: i64 = 1 << 1;
    const ITALIC: i64 = 1 << 6;
    const BOLD: i64 = 1 << 18;
    let name = font.name.rsplit('+').next().unwrap_or(&font.name);
    let name = name.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
    let starts = |words: &[&str]| words.iter().any(|word| name.starts_with(word));
    let is = |flag: i64| font.flags & flag != 0;
    let family = if is(FIXED) || has(&["mono", "courier", "consolas"]) || starts(&["cmtt"]) {
        Family::Mono
    } else if has(&["sans", "arial", "helvetica"]) || starts(&["cmss"]) {
        Family::Sans
    } else if is(SERIF)
        || has(&[
            "times", "serif", "roman", "georgia", "garamond", "cambria", "palatino", "book",
        ])
        || starts(&[
            "cmr", "cmb", "cmti", "cmsl", "cmcsc", "cmmi", "sfr", "sfb", "sfti",
        ])
    {
        Family::Serif
    } else {
        Family::Sans
    };
    FontId {
        family,
        bold: is(BOLD) || has(&["bold", "black", "heavy"]) || starts(&["cmb", "sfb"]),
        italic: is(ITALIC) || has(&["italic", "oblique"]) || starts(&["cmti", "cmsl", "cmmi"]),
    }
}
