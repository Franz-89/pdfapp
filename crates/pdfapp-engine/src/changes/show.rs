//! Writes an operator that shows text again, with some of its letters changed.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;
use std::iter::Peekable;

use pdfapp_core::PdfError;
use pdfapp_page::{Blend, Color, FontId, Matrix, Point};

use super::Out;
use super::line::{Added, Glyph};
use super::way::layers_of;
use crate::content::font::Font;
use crate::content::{At, Operand, Operands, PageContent, Paint, Show};
use crate::edits::{decimal, place};

/// What happens to the letters of a show, by their number in [`PageContent::letters`].
#[derive(Default)]
pub struct ShowChange {
    /// Not shown any more where they are.
    pub gone: BTreeSet<u32>,
    pub colors: HashMap<u32, Color>,
    /// Each shown before the letters of the show from this number on, which can be of another line: so
    /// all of them are read in their order.
    pub added: Vec<(u32, Added)>,
}

pub fn write(
    page: &PageContent,
    show: &Show,
    change: &ShowChange,
    out: &mut Out,
) -> Result<(), PdfError> {
    let (stream, operation) = (page.stream(show.at), page.operation(show.at));
    let mut pen = Pen::new(page, show);
    let operator = stream.operator(operation);
    if operator == b"\"" {
        pen.set(&[show.state.word_space], "Tw");
        pen.set(&[show.state.letter_space], "Tc");
    }
    if operator == b"\"" || operator == b"'" {
        pen.set(&[], "T*");
    }
    let mut added: Vec<&(u32, Added)> = change.added.iter().collect();
    added.sort_by_key(|(before, _)| *before);
    let mut added = added.into_iter().peekable();
    pen.stay(
        &Operands::read(stream.operands(operation)),
        change,
        &mut added,
        out,
    )?;
    for (_, one) in added {
        pen.add(one, out)?;
    }
    pen.go_back(show.advance, out)?;
    pen.show_waiting();
    out.splice(show.at.run, operation.range(), pen.text);
    Ok(())
}

/// The operators that show some letters at the end of the page, each with the looks of a show.
pub fn lifted(page: &PageContent, letters: &[Added], out: &mut Out) -> Result<String, PdfError> {
    let mut text = String::new();
    for letters in letters.chunk_by(|a, b| (a.looks, a.stands) == (b.looks, b.stands)) {
        let show = &page.shows[letters[0].looks as usize];
        let mut pen = Pen::new(page, show);
        pen.run = 0;
        // What is on a layer stays there.
        let layers = layers_of(page, letters[0].stands).unwrap_or_default();
        for layer in layers.iter().rev() {
            let name = out.add(0, "/Properties", layer);
            pen.set(&[], &format!("/OC {name} BDC"));
        }
        pen.start(out)?;
        for letter in letters {
            pen.add(letter, out)?;
        }
        pen.set(&[], "ET\nQ");
        layers.iter().for_each(|_| pen.set(&[], "EMC"));
        text.push_str(&pen.text);
    }
    Ok(text)
}

/// Writes operators, and knows the state in which they leave the text.
struct Pen<'a> {
    page: &'a PageContent,
    /// The one whose operator is written again.
    host: &'a Show,
    /// The one whose looks the letters have now.
    show: &'a Show,
    font: &'a Font,
    /// The one that is written: that of the show, or the page.
    run: u32,
    text: String,
    /// The array of the next `TJ`.
    array: String,
    /// The array ends with a text that is still open.
    is_in_text: bool,
    /// A distance not written yet, as `TJ` counts it.
    back: f64,
    /// Where it is from the start of the show, in the units of the text: right, or up in a vertical
    /// font.
    along: f64,
    /// How many times larger than those of the show the letters are now.
    scale: f64,
    rise: f64,
    similar: Option<FontId>,
    /// `None` when it is that of the show.
    color: Option<Color>,
    /// The place of the text was set by itself, and not reached.
    is_placed: bool,
}

impl<'a> Pen<'a> {
    fn new(page: &'a PageContent, show: &'a Show) -> Pen<'a> {
        Pen {
            page,
            host: show,
            show,
            font: page.font(show),
            run: show.at.run,
            text: String::new(),
            array: String::new(),
            is_in_text: false,
            back: 0.0,
            along: 0.0,
            scale: 1.0,
            rise: show.state.rise,
            similar: None,
            color: None,
            is_placed: false,
        }
    }

    /// Sets all that the show has from the operators before it.
    fn start(&mut self, out: &mut Out) -> Result<(), PdfError> {
        let state = &self.show.state;
        self.set(&[], "q");
        self.set(&<[f64; 6]>::from(state.to_page), "cm");
        let alpha = if state.fills() {
            state.fill_alpha
        } else {
            state.stroke_alpha
        };
        if alpha != 1.0 {
            let look = out.shared.look(alpha as f32, Blend::Normal)?;
            let name = out.add(self.run, "/ExtGState", &look);
            self.set(&[], &format!("{name} gs"));
        }
        for (paint, is_used, gray) in [
            (&state.fill, state.fills(), "g"),
            (&state.stroke, state.strokes(), "G"),
        ] {
            if is_used {
                let paint = replayed_paint(self.page, paint, self.run, gray, out);
                self.set(&[], &paint);
            }
        }
        self.set(&[state.line_width], "w");
        self.set(&[], "BT");
        self.write_text_state(out);
        self.set(&<[f64; 6]>::from(state.text), "Tm");
        Ok(())
    }

    /// Takes the looks of another show, whose letters come here to be read in their order.
    fn wear(&mut self, show: &'a Show, out: &mut Out) -> Result<(), PdfError> {
        if std::ptr::eq(self.show, show) {
            return Ok(());
        }
        self.show_waiting();
        let before = &self.show.state;
        let state = &show.state;
        if (state.fill_alpha, state.stroke_alpha) != (before.fill_alpha, before.stroke_alpha) {
            let alpha = if state.fills() {
                state.fill_alpha
            } else {
                state.stroke_alpha
            };
            let look = out.shared.look(alpha as f32, Blend::Normal)?;
            let name = out.add(self.run, "/ExtGState", &look);
            self.set(&[], &format!("{name} gs"));
        }
        self.show = show;
        self.font = self.page.font(show);
        (self.scale, self.similar, self.rise) = (1.0, None, state.rise);
        // Written also when it was the same, because the letters before can have had another one.
        self.color = None;
        for (paint, gray) in [(&state.fill, "g"), (&state.stroke, "G")] {
            let paint = replayed_paint(self.page, paint, self.run, gray, out);
            self.set(&[], &paint);
        }
        self.set(&[state.line_width], "w");
        self.write_text_state(out);
        self.back = 0.0;
        self.set(&<[f64; 6]>::from(self.in_host(state.text)), "Tm");
        (self.is_placed, self.along) = (true, 0.0);
        Ok(())
    }

    /// A text matrix of the show whose looks are worn, in the units around the operator.
    fn in_host(&self, text: Matrix) -> Matrix {
        if self.run == self.host.at.run {
            let to_page = place::compose(self.show.state.to_page, text);
            place::compose(place::reverse(self.host.state.to_page), to_page)
        } else {
            text
        }
    }

    fn write_text_state(&mut self, out: &mut Out) {
        let state = &self.show.state;
        let name = self.font_name(out);
        self.set(
            &[],
            &format!("{name} {} Tf", decimal(state.size, digits(&[state.size]))),
        );
        self.set(&[state.letter_space], "Tc");
        self.set(&[state.word_space], "Tw");
        self.set(&[state.stretch * 100.0], "Tz");
        self.set(&[state.rise], "Ts");
        self.set(&[state.mode.into()], "Tr");
    }

    /// Writes an operator, after the letters that are waiting.
    fn set(&mut self, numbers: &[f64], operator: &str) {
        self.show_waiting();
        let digits = digits(numbers);
        for number in numbers {
            self.text.push_str(&decimal(*number, digits));
            self.text.push(' ');
        }
        self.text.push_str(operator);
        self.text.push('\n');
    }

    fn show_waiting(&mut self) {
        self.write_back();
        self.end_text();
        if !self.array.is_empty() {
            if self.font.is_vertical && !self.array.contains('<') {
                // PDFium takes one with only numbers for text that goes right.
                self.array.insert_str(0, "<>");
            }
            let _ = writeln!(self.text, "[{}] TJ", self.array);
            self.array.clear();
        }
    }

    fn end_text(&mut self) {
        if std::mem::take(&mut self.is_in_text) {
            self.array.push('>');
        }
    }

    fn write_back(&mut self) {
        // In letters of ten points, a millionth of a point.
        if self.back.abs() < 1e-4 {
            return;
        }
        self.end_text();
        let back = decimal(self.back, 4);
        self.back -= back.parse::<f64>().unwrap_or(0.0);
        if self.array.ends_with(|c: char| c.is_ascii_digit()) {
            self.array.push(' ');
        }
        self.array.push_str(&back);
    }

    fn codes(&mut self, codes: &[u8]) {
        self.write_back();
        if !self.is_in_text {
            self.array.push('<');
            self.is_in_text = true;
        }
        for byte in codes {
            let _ = write!(self.array, "{byte:02X}");
        }
    }

    /// 1 for a vertical font, which is not stretched along itself.
    fn stretch(&self) -> f64 {
        if self.font.is_vertical {
            1.0
        } else {
            self.show.state.stretch
        }
    }

    /// How far back one of the numbers of `TJ` goes.
    fn one(&self) -> f64 {
        self.font_size() * self.stretch() / 1000.0
    }

    fn font_size(&self) -> f64 {
        let size = self.show.state.size * self.scale;
        // Those of the included fonts are as tall as their size.
        size * if self.similar.is_some() {
            self.font.em
        } else {
            1.0
        }
    }

    /// The letters that stay where they are, and the distances that the others took, with those of
    /// `added` that come before one of them.
    fn stay<'b>(
        &mut self,
        operands: &Operands,
        change: &ShowChange,
        added: &mut Peekable<impl Iterator<Item = &'b (u32, Added)>>,
        out: &mut Out,
    ) -> Result<(), PdfError> {
        let elements = match operands.get(0) {
            Some(Operand::Array(elements)) => elements,
            Some(text) => std::slice::from_ref(text),
            None => return Ok(()),
        };
        let places: HashMap<(u32, u32), u32> = self
            .show
            .letters
            .clone()
            .map(|index| {
                let letter = &self.page.letters[index as usize];
                ((letter.element, letter.offset), index)
            })
            .collect();
        for (element, value) in (0..).zip(elements) {
            let text = match value {
                Operand::Number(back) => {
                    self.back += back;
                    continue;
                }
                Operand::Text(text) => text,
                _ => continue,
            };
            let mut offset = 0;
            while offset < text.len() {
                let length = usize::from(self.font.code(&text[offset..]).length);
                let letter = places.get(&(element, offset as u32));
                if let Some(gone) = letter.filter(|letter| change.gone.contains(letter)) {
                    let advance = self.page.letters[*gone as usize].advance;
                    self.back -= advance / self.one();
                } else {
                    if let Some(&letter) = letter {
                        let along = self.page.letters[letter as usize].along;
                        let mut is_away = false;
                        while let Some((_, one)) = added.next_if(|(before, _)| *before <= letter) {
                            if !is_away {
                                self.along = along;
                            }
                            is_away = true;
                            self.add(one, out)?;
                        }
                        if is_away {
                            self.go_back(along, out)?;
                        }
                    }
                    let color = letter.and_then(|letter| change.colors.get(letter));
                    self.paint(color.copied(), out);
                    self.codes(&text[offset..offset + length]);
                }
                offset += length;
            }
        }
        // What is added goes in the same operator if it can: programs read that as one text.
        self.along = self.show.advance;
        Ok(())
    }

    /// Shows a letter in a new place, and leaves the state as that needs it.
    fn add(&mut self, new: &Added, out: &mut Out) -> Result<(), PdfError> {
        self.wear(&self.page.shows[new.looks as usize], out)?;
        let similar = match new.glyph {
            Glyph::Similar(font, ..) => Some(font),
            _ => None,
        };
        self.paint(new.color, out);
        self.resize(new.scale, similar, out);
        self.go_to(place::reverse(self.show.to_page()).apply(new.at));
        let (width, is_space) = match &new.glyph {
            Glyph::Own(index) => {
                let letter = &self.page.letters[*index as usize];
                self.codes(&letter.code.bytes());
                (letter.width, letter.code.is_space())
            }
            Glyph::Same(code) => {
                self.codes(&code.bytes());
                (self.font.glyph(*code).width, code.is_space())
            }
            Glyph::Similar(font, glyph, text) => {
                let fonts = out.shared.fonts;
                let (code, width) = out.shared.font(*font).code(fonts, *glyph, text)?;
                self.codes(&code.to_be_bytes());
                (width as f64 / 1000.0, false)
            }
        };
        let state = &self.show.state;
        let space = state.letter_space + if is_space { state.word_space } else { 0.0 };
        self.along += width * 1000.0 * self.one() + space * self.scale * self.stretch();
        Ok(())
    }

    /// Goes to a place in the units of the text, from the start of the show.
    fn go_to(&mut self, at: Point) {
        let state = &self.show.state;
        if self.font.is_vertical {
            // Sideways there is no other way.
            let to = state
                .text
                .after(1.0, 1.0, Point::new(at.x, at.y - state.rise));
            self.back = 0.0;
            self.set(&<[f64; 6]>::from(self.in_host(to)), "Tm");
            (self.is_placed, self.along) = (true, 0.0);
            return;
        }
        if (at.y - self.rise).abs() > 1e-6 {
            self.set(&[at.y], "Ts");
            self.rise = at.y;
        }
        self.reach(at.x);
    }

    fn reach(&mut self, along: f64) {
        self.back -= (along - self.along) / self.one();
        self.along = along;
    }

    fn resize(&mut self, scale: f64, similar: Option<FontId>, out: &mut Out) {
        if (scale, similar) == (self.scale, self.similar) {
            return;
        }
        let state = &self.show.state;
        // What waits is in the units of before.
        self.show_waiting();
        let is_scaled = scale != self.scale;
        (self.scale, self.similar) = (scale, similar);
        let name = self.font_name(out);
        let size = self.font_size();
        let size = decimal(size, digits(&[size]));
        self.set(&[], &format!("{name} {size} Tf"));
        if is_scaled {
            for (space, operator) in [(state.letter_space, "Tc"), (state.word_space, "Tw")] {
                if space != 0.0 {
                    self.set(&[space * scale], operator);
                }
            }
            if state.strokes() {
                self.set(&[state.line_width * scale], "w");
            }
        }
    }

    fn font_name(&self, out: &mut Out) -> String {
        let run = self.run;
        if let Some(font) = self.similar {
            let entry = out.shared.font(font).entry();
            return out.add(run, "/Font", &entry);
        }
        let Some(entry) = &self.font.entry else {
            // Readers take Helvetica for any name that says nothing.
            return "/Helvetica".into();
        };
        let known = self.page.name_of(run, "/Font", entry);
        known.unwrap_or_else(|| out.add(run, "/Font", entry))
    }

    /// `None` is the color of the show.
    fn paint(&mut self, color: Option<Color>, out: &mut Out) {
        if color == self.color {
            return;
        }
        self.color = color;
        let state = &self.show.state;
        for (paint, is_used, [mixed, gray]) in [
            (&state.fill, state.fills(), ["rg", "g"]),
            (&state.stroke, state.strokes(), ["RG", "G"]),
        ] {
            let part = |byte: u8| f64::from(byte) / 255.0;
            match color {
                _ if !is_used => {}
                // One ink in print, where three would make another black.
                Some(Color(red, green, blue)) if red == green && green == blue => {
                    self.set(&[part(red)], gray);
                }
                Some(Color(red, green, blue)) => {
                    self.set(&[part(red), part(green), part(blue)], mixed);
                }
                None => {
                    let paint = replayed_paint(self.page, paint, self.run, gray, out);
                    self.set(&[], &paint);
                }
            }
        }
    }

    /// Leaves everything as the show had it at some distance from its start.
    fn go_back(&mut self, along: f64, out: &mut Out) -> Result<(), PdfError> {
        self.wear(self.host, out)?;
        let state = &self.show.state;
        self.paint(None, out);
        self.resize(1.0, None, out);
        if self.rise != state.rise {
            self.set(&[state.rise], "Ts");
            self.rise = state.rise;
        }
        if self.is_placed {
            self.back = 0.0;
            self.set(&<[f64; 6]>::from(state.line), "Tm");
            // The show starts at some distance along its line, and also across it after text that goes
            // the other way.
            let start = Point::new(state.text.e, state.text.f);
            let start = place::reverse(state.line).apply(start);
            let (start, across) = if self.font.is_vertical {
                (-start.y, start.x)
            } else {
                (start.x, start.y)
            };
            self.go_across(across, out);
            self.along = -start;
            self.is_placed = false;
        }
        self.reach(along);
        Ok(())
    }

    /// Goes to the side of the writing. Only a font that is written that way can, and there was one, or
    /// the show would start on its line.
    fn go_across(&mut self, across: f64, out: &mut Out) {
        if across.abs() < 1e-4 {
            return;
        }
        let is_other = |show: &&Show| {
            show.at.run == self.run
                && show.at.operation < self.host.at.operation
                && self.page.font(show).is_vertical != self.font.is_vertical
        };
        let Some(other) = self.page.shows.iter().rev().find(is_other) else {
            return;
        };
        let (show, font) = (self.show, self.font);
        (self.show, self.font) = (other, self.page.font(other));
        // A thousandth of a unit for each number.
        let name = self.font_name(out);
        self.set(&[], &format!("{name} 1 Tf"));
        let goes = if self.font.is_vertical {
            across
        } else {
            across / show.state.stretch
        };
        let empty = if self.font.is_vertical { "<>" } else { "" };
        self.set(&[], &format!("[{empty}{}] TJ", decimal(goes * -1000.0, 3)));
        (self.show, self.font) = (show, font);
        let name = self.font_name(out);
        self.set(
            &[],
            &format!(
                "{name} {} Tf",
                decimal(show.state.size, digits(&[show.state.size]))
            ),
        );
    }
}

/// How many decimals say some numbers that go together, such as those of a matrix: a content can have units
/// of a millionth of a point.
fn digits(numbers: &[f64]) -> usize {
    // The last two of a matrix say where it goes.
    let sizes = numbers.iter().take(4).map(|number| number.abs());
    let largest = sizes.fold(0.0, f64::max);
    if largest == 0.0 {
        return 6;
    }
    (6.0 - largest.log10().floor()).clamp(6.0, 12.0) as usize
}

/// The operators that set a color, as the content wrote them.
fn replayed_paint(
    page: &PageContent,
    paint: &Paint,
    run: u32,
    gray: &str,
    out: &mut Out,
) -> String {
    let space = match paint.space {
        None => format!("0 {gray}"),
        Some((at, _)) => replayed(page, at, "/ColorSpace", run, out),
    };
    let set = paint
        .set
        .filter(|at| paint.space.is_none_or(|(space, _)| space != *at));
    let Some(set) = set else { return space };
    // Its numbers mean nothing without the space.
    let set = replayed(page, set, "/Pattern", run, out);
    format!("{space} {set}")
}

/// An operation written again in a run, maybe not its own, where its name must mean the same. `part` is
/// that of the resources in which the name is.
pub fn replayed(page: &PageContent, at: At, part: &'static str, run: u32, out: &mut Out) -> String {
    let (stream, operation) = (page.stream(at), page.operation(at));
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let written = stream.operands(operation);
    let operands = Operands::read(written);
    let name = operands.name(0).filter(|_| at.run != run);
    let object = name.and_then(|name| page.find(at.run, part, name));
    let Some(object) = object else {
        return text(&stream.bytes[operation.range()]);
    };
    let slash = written.iter().rposition(|&byte| byte == b'/');
    let numbers = text(&written[..slash.unwrap_or(0)]);
    let name = out.add(run, part, &object);
    format!("{numbers}{name} {}", text(stream.operator(operation)))
}
