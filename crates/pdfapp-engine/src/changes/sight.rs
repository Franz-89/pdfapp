//! Draws a page with its changes, and finds the letters that nobody would see.
//!
//! What can hide a letter is known by its shape in [`super::way`], and there is always one more way to hide
//! something. Here nothing is known: the page is drawn as it is written, without the changed lines, and with
//! them over all the rest. Where a letter has its ink over all the rest, and what is written looks as if the
//! letter were not there, something hides it.

use std::collections::HashMap;
use std::ffi::{c_int, c_void};

use pdfapp_core::PdfError;
use pdfapp_page::{Matrix, Rect, To};
use pdfium_render::prelude::*;
use qpdf::{QPdf, QPdfDictionary, QPdfError, QPdfObjectLike};

use super::line::{self, Glyph, LineTo, Places};
use super::uses::Uses;
use super::{Out, ink, picture, write};
use crate::assemble::object::bring;
use crate::content::{PageContent, shared as common};
use crate::document;
use crate::edits::{Shared, place};
use crate::open::qpdf_error;
use crate::render::{library, to_memory};

// Values of PDFium's headers.
const BGRA: c_int = 4;
const WHITE: u32 = 0xffff_ffff;

/// How many pixels high a letter is drawn, when the page is not too large for it. A full stop is then some
/// pixels wide.
const LETTER: f64 = 24.0;
const MOST_SCALE: f64 = 8.0;
const MOST_PIXELS: f64 = 4_000_000.0;
/// PDFium counts with less precision beyond this.
const MOST_SIDE: f64 = 100_000.0;

/// A difference between two shades that comes from rounding.
const ROUNDING: u8 = 2;
/// Less than this is no ink: the letter has the color of what is under it.
const FAINT: u8 = 6;

/// A letter must keep a quarter of the strength that it has over all the rest. With less a person does not read it.
const WEAK: u8 = 4;

/// The part of the ink of a letter that can be gone before it counts as hidden: an edge is not.
const EDGE: f64 = 0.3;
/// A new letter can be hidden as much as one of the line was, but not so much that it is not read, unless all
/// of them were: then it is how the line looks.
const MOST_HIDDEN: f64 = 0.5;

/// Takes, for each line that changes its place or its text, the first way in which its letters are seen. A
/// line that moves and has none is cut. A new text that has none is an error.
pub fn settle(
    shared: &Shared,
    page: &QPdfDictionary,
    content: &PageContent,
    lines: &[LineTo],
    pictures: &[picture::Changed],
    places: &mut [Option<Places>],
) -> Result<(), PdfError> {
    // A picture that a person puts over a line hides it because they want so.
    let pictures: Vec<picture::Changed> = pictures
        .iter()
        .map(|&(images, piece, _)| (images, piece, &To::Gone))
        .collect();
    let stage = Stage {
        shared,
        page,
        content,
        lines,
        pictures: &pictures,
    };
    // Whatever way they take, the letters go to the same places.
    let inks: Vec<Inks> = places
        .iter()
        .map(|one| moving(one).map_or_else(Inks::default, |to| stage.inks(to)))
        .collect();
    let mut left: Vec<usize> = (0..lines.len())
        .filter(|&at| moving(&places[at]).is_some())
        .collect();
    let mut scene = None;
    let mut before = None;
    while !left.is_empty() {
        if scene.is_none() {
            scene = stage.scene(places, &inks, [As::Written, As::Without, As::OnTop])?;
        } else if let Some(scene) = &mut scene {
            let again = stage.draw(places, &scene.view, &[As::Written])?;
            let Some(again) = again.and_then(|mut all| all.pop()) else {
                return without_eyes(lines, places, &left);
            };
            scene.written = again;
        }
        let Some(scene) = &scene else {
            return without_eyes(lines, places, &left);
        };
        let mut next = Vec::new();
        for at in left {
            let (mut is_hidden, mut is_lost) = (false, false);
            for (glyph, ink) in &inks[at].all {
                let look = scene.look(*ink);
                if matches!(look, Look::OffPage) || matches!(look, Look::Gone(gone) if gone <= EDGE)
                {
                    continue;
                }
                if before.is_none() {
                    before = Some(stage.before(places)?);
                }
                let Some(known) = before.as_ref().map(|all| &all[at]) else {
                    continue;
                };
                match look {
                    Look::Gone(gone) => is_hidden |= gone > EDGE + known.hidden(glyph),
                    _ => is_lost |= known.had_ink(glyph),
                }
            }
            let Some(to) = &mut places[at] else { continue };
            // No drawing shows that what is known of the shapes is wrong.
            is_hidden |= is_lost && to.is_unsure();
            to.is_lost = is_lost;
            if is_hidden && !take_next(&lines[at], to)? {
                next.push(at);
            }
        }
        left = next;
    }
    Ok(())
}

fn moving(one: &Option<Places>) -> Option<&Places> {
    one.as_ref().filter(|one| !one.is_still)
}

/// Whether there was no other way, and the line is cut.
fn take_next((index, _, to): &LineTo, places: &mut Places) -> Result<bool, PdfError> {
    places.take_next();
    let is_new_text = matches!(to, To::Line(change) if change.text.is_some());
    if places.is_cut && is_new_text {
        return Err(line::hidden(*index));
    }
    Ok(places.is_cut)
}

/// The page cannot be drawn: what is known of its shapes decides.
fn without_eyes(
    lines: &[LineTo],
    places: &mut [Option<Places>],
    left: &[usize],
) -> Result<(), PdfError> {
    for &at in left {
        while let Some(to) = places[at].as_mut().filter(|to| to.is_unsure()) {
            take_next(&lines[at], to)?;
        }
    }
    Ok(())
}

/// The page and what changes on it.
struct Stage<'a> {
    shared: &'a Shared<'a>,
    page: &'a QPdfDictionary,
    content: &'a PageContent,
    lines: &'a [LineTo<'a>],
    pictures: &'a [picture::Changed<'a>],
}

/// How a page is drawn: with all its changes, where the lines that move are as they are written, or not
/// there, or over all the rest. Or as it was, with the same three.
#[derive(Clone, Copy, PartialEq)]
enum As {
    Written,
    Without,
    OnTop,
    Was,
    WasWithout,
    WasOnTop,
}

/// Where the letters of a line are seen, and the size of the smallest.
struct Inks {
    all: Vec<(Glyph, Rect)>,
    smallest: f64,
}

impl Default for Inks {
    fn default() -> Inks {
        Inks {
            all: Vec::new(),
            smallest: f64::INFINITY,
        }
    }
}

/// How much of the letters of a line was hidden, from 0 to 1. Those without ink are not there.
#[derive(Default)]
struct Before {
    letters: HashMap<u32, f64>,
}

impl Before {
    fn hidden(&self, glyph: &Glyph) -> f64 {
        match glyph {
            Glyph::Own(letter) => self.letters.get(letter).copied().unwrap_or(0.0),
            _ => {
                let all = || self.letters.values().copied();
                let least = all().fold(1.0, f64::min);
                least.max(all().fold(0.0, f64::max).min(MOST_HIDDEN))
            }
        }
    }

    fn had_ink(&self, glyph: &Glyph) -> bool {
        match glyph {
            Glyph::Own(letter) => self.letters.contains_key(letter),
            _ => !self.letters.is_empty(),
        }
    }
}

impl Stage<'_> {
    fn inks(&self, places: &Places) -> Inks {
        let mut inks = Inks::default();
        for letter in places.letters() {
            let show = &self.content.shows[letter.looks as usize];
            let place = (letter.at, letter.scale);
            let ink = ink::around(self.content, show, &letter.glyph, place, self.shared.fonts);
            if let Some(ink) = ink {
                inks.all.push((letter.glyph.clone(), ink));
                inks.smallest = inks.smallest.min(show.size() * letter.scale);
            }
        }
        inks
    }

    fn before(&self, places: &[Option<Places>]) -> Result<Vec<Before>, PdfError> {
        let lines = self.lines.iter().zip(places);
        let inks: Vec<Inks> = lines
            .map(|((_, line, _), to)| {
                let was = moving(to).map(|_| Places::over_all(self.content, line));
                was.map_or_else(Inks::default, |was| self.inks(&was))
            })
            .collect();
        let scene = self.scene(places, &inks, [As::Was, As::WasWithout, As::WasOnTop])?;
        let of_line = |inks: Inks| {
            let mut before = Before::default();
            for (glyph, ink) in inks.all {
                let look = scene.as_ref().map(|scene| scene.look(ink));
                if let (Glyph::Own(letter), Some(Look::Gone(gone))) = (glyph, look) {
                    before.letters.insert(letter, gone);
                }
            }
            before
        };
        Ok(inks.into_iter().map(of_line).collect())
    }

    /// `None` when nothing is on the page, or PDFium does not draw it.
    fn scene(
        &self,
        places: &[Option<Places>],
        inks: &[Inks],
        three: [As; 3],
    ) -> Result<Option<Scene>, PdfError> {
        let Some(view) = View::around(self.content, inks) else {
            return Ok(None);
        };
        let drawn = self.draw(places, &view, &three)?;
        let drawn = drawn.and_then(|all| <[Pixels; 3]>::try_from(all).ok());
        Ok(drawn.map(|[written, without, on_top]| Scene {
            view,
            written,
            without,
            on_top,
        }))
    }

    fn draw(
        &self,
        places: &[Option<Places>],
        view: &View,
        all: &[As],
    ) -> Result<Option<Vec<Pixels>>, PdfError> {
        let mut scratch = self.shared.fresh();
        let pages = all.iter().map(|one| self.make(places, *one, &mut scratch));
        let pages = pages.collect::<Result<Vec<_>, _>>()?;
        scratch.finish()?;
        let bytes = alone(self.shared.pdf, &pages).map_err(|error| qpdf_error(&error))?;
        let library = library()?;
        let Some(document) = Document::load(library, &bytes) else {
            return Ok(None);
        };
        Ok((0..all.len())
            .map(|page| document.draw(page, view))
            .collect())
    }

    /// A page that is in no list of pages, so nobody finds it when the document is saved.
    fn make(
        &self,
        places: &[Option<Places>],
        as_: As,
        scratch: &mut Shared,
    ) -> Result<QPdfDictionary, PdfError> {
        let page = self.shared.pdf.new_dictionary();
        page.set("/Type", self.shared.pdf.new_name("/Page"));
        for key in ["/Contents", "/Resources", "/Group", "/Rotate"] {
            if let Some(value) = document::inherited(self.page, key) {
                page.set(key, value);
            }
        }
        let sides = self.shared.pdf.new_array();
        for side in document::visible_box(self.page) {
            sides.push(self.shared.pdf.new_real(side, 6));
        }
        page.set("/MediaBox", &sides);
        if as_ == As::Was {
            return Ok(page);
        }
        let is_before = matches!(as_, As::WasWithout | As::WasOnTop);
        let mut to = Vec::with_capacity(places.len());
        for ((_, line, _), places) in self.lines.iter().zip(places) {
            let new = match (as_, moving(places)) {
                (As::Written, _) => places.clone(),
                (_, None) if is_before => continue,
                (_, None) => places.clone(),
                (As::OnTop, Some(places)) => Some(places.lifted()),
                (As::WasOnTop, Some(_)) => Some(Places::over_all(self.content, line)),
                (_, Some(_)) => None,
            };
            to.push((*line, new));
        }
        let mut out = Out::new(scratch, self.content);
        let to = to.iter().map(|(line, to)| (*line, to.as_ref()));
        line::write(self.content, to, &mut out)?;
        if !is_before {
            picture::change(self.content, self.pictures, &mut out)?;
        }
        write::page(
            self.shared.pdf,
            &page,
            self.content,
            out,
            &mut Uses::everywhere(),
        )?;
        Ok(page)
    }
}

/// A document with these pages only.
fn alone(pdf: &QPdf, pages: &[QPdfDictionary]) -> Result<Vec<u8>, QPdfError> {
    let new = QPdf::empty();
    for page in pages {
        let page = QPdfDictionary::from(bring(&new, page.as_object().clone()));
        new.add_page(&page, false)?;
    }
    // Which layers are shown.
    let layers = pdf.get_root().and_then(|root| root.get("/OCProperties"));
    if let Some((root, layers)) = new.get_root().zip(layers) {
        root.set("/OCProperties", bring(&new, layers));
    }
    to_memory(&new)
}

/// The part of the page that is drawn, in pixels.
struct View {
    /// From the units of the page as it is written.
    to_view: Matrix,
    /// The size of the whole page.
    size: (c_int, c_int),
    left: c_int,
    top: c_int,
    width: usize,
    height: usize,
}

impl View {
    fn around(content: &PageContent, inks: &[Inks]) -> Option<View> {
        let size = place::around(content.to_view, content.sides)?.size();
        let all = inks.iter().flat_map(|one| &one.all);
        let seen = all.filter_map(|(_, ink)| common(*ink, content.sides));
        let seen = place::around(content.to_view, seen.reduce(|a, b| a.and(b))?)?;
        let smallest = inks.iter().map(|one| one.smallest);
        let smallest = smallest.fold(f64::INFINITY, f64::min);
        let unit = content.to_view.a.hypot(content.to_view.b);
        let scale = (LETTER / (smallest * unit))
            .min(MOST_SCALE)
            .min((MOST_PIXELS / (seen.size().width * seen.size().height)).sqrt())
            .min(MOST_SIDE / size.width.max(size.height));
        if !(scale > 0.0 && scale.is_finite()) {
            return None;
        }
        let pixels = |points: f64| (points * scale).round().max(1.0);
        let (width, height) = (pixels(size.width), pixels(size.height));
        let (across, down) = (width / size.width, height / size.height);
        let stretched = Matrix {
            a: across,
            d: down,
            ..Matrix::IDENTITY
        };
        // With what is around the letters.
        let left = (seen.left * across).floor() - 2.0;
        let top = (seen.top * down).floor() - 2.0;
        Some(View {
            to_view: stretched.following(content.to_view),
            size: (width as c_int, height as c_int),
            left: left as c_int,
            top: top as c_int,
            width: ((seen.right * across).ceil() + 2.0 - left) as usize,
            height: ((seen.bottom * down).ceil() + 2.0 - top) as usize,
        })
    }
}

/// The colors of a [`View`], four bytes for each pixel.
struct Pixels(Vec<u8>);

/// The same page drawn three times.
struct Scene {
    view: View,
    written: Pixels,
    without: Pixels,
    on_top: Pixels,
}

/// What is seen of a letter.
enum Look {
    OffPage,
    NoInk,
    /// The part of its ink that is not there, from 0 to 1.
    Gone(f64),
}

impl Scene {
    fn look(&self, ink: Rect) -> Look {
        let view = &self.view;
        let Some(on_view) = place::around(view.to_view, ink) else {
            return Look::OffPage;
        };
        let range = |from: f64, to: f64, start: c_int, size: usize| {
            let from = (from.floor() - f64::from(start)).clamp(0.0, size as f64);
            let to = (to.ceil() - f64::from(start)).clamp(0.0, size as f64);
            from as usize..to as usize
        };
        let across = range(on_view.left, on_view.right, view.left, view.width);
        let down = range(on_view.top, on_view.bottom, view.top, view.height);
        if across.is_empty() || down.is_empty() {
            return Look::OffPage;
        }
        let all = || {
            down.clone()
                .flat_map(|y| across.clone().map(move |x| (x, y)))
        };
        let most = all().map(|at| self.differs(&self.on_top, at)).max();
        let most = most.unwrap_or(0);
        if most < FAINT {
            return Look::NoInk;
        }
        let is_ink = |at: &(usize, usize)| self.differs(&self.on_top, *at) >= FAINT.max(most / 2);
        let trace = ROUNDING.max(most / WEAK);
        let (mut ink, mut gone) = (0_u32, 0_u32);
        for at in all().filter(is_ink) {
            ink += 1;
            gone += u32::from(self.is_gone(at, trace));
        }
        Look::Gone(f64::from(gone) / f64::from(ink))
    }

    /// How much a pixel changes for the lines that are drawn.
    fn differs(&self, with: &Pixels, (x, y): (usize, usize)) -> u8 {
        let at = (y * self.view.width + x) * 4;
        let (with, without) = (&with.0[at..at + 3], &self.without.0[at..at + 3]);
        let each = with.iter().zip(without).map(|(a, b)| a.abs_diff(*b));
        each.max().unwrap_or(0)
    }

    /// Whether nothing of the lines is there or beside, or no more than a trace: PDFium puts a letter on whole pixels, and the one over
    /// the rest can be one further.
    fn is_gone(&self, (x, y): (usize, usize), trace: u8) -> bool {
        let around = |at: usize, size: usize| at.saturating_sub(1)..(at + 2).min(size);
        let mut all = around(y, self.view.height)
            .flat_map(|y| around(x, self.view.width).map(move |x| (x, y)));
        all.all(|at| self.differs(&self.written, at) <= trace)
    }
}

/// A document open in PDFium.
struct Document<'a> {
    library: &'static Pdfium,
    document: FPDF_DOCUMENT,
    _bytes: &'a [u8],
}

impl<'a> Document<'a> {
    fn load(library: &'static Pdfium, bytes: &'a [u8]) -> Option<Document<'a>> {
        // SAFETY: the bytes live as long as the document.
        let document = unsafe { library.bindings().FPDF_LoadMemDocument64(bytes, None) };
        (!document.is_null()).then_some(Document {
            library,
            document,
            _bytes: bytes,
        })
    }

    fn draw(&self, page: usize, view: &View) -> Option<Pixels> {
        let bindings = self.library.bindings();
        let (width, height) = (view.width as c_int, view.height as c_int);
        let mut pixels = vec![0_u8; view.width * view.height * 4];
        // SAFETY: the document is open, and the page and the bitmap are closed before it. The buffer has four
        // bytes for each pixel, and outlives the bitmap.
        unsafe {
            let page = bindings.FPDF_LoadPage(self.document, page as c_int);
            if page.is_null() {
                return None;
            }
            let buffer = pixels.as_mut_ptr().cast::<c_void>();
            let bitmap = bindings.FPDFBitmap_CreateEx(width, height, BGRA, buffer, width * 4);
            if !bitmap.is_null() {
                bindings.FPDFBitmap_FillRect(bitmap, 0, 0, width, height, WHITE as _);
                let (left, top) = (-view.left, -view.top);
                bindings.FPDF_RenderPageBitmap(
                    bitmap,
                    page,
                    left,
                    top,
                    view.size.0,
                    view.size.1,
                    0,
                    0,
                );
                bindings.FPDFBitmap_Destroy(bitmap);
            }
            bindings.FPDF_ClosePage(page);
            (!bitmap.is_null()).then_some(Pixels(pixels))
        }
    }
}

impl Drop for Document<'_> {
    fn drop(&mut self) {
        // SAFETY: it was opened by us, and nothing uses it any more.
        unsafe { self.library.bindings().FPDF_CloseDocument(self.document) };
    }
}
