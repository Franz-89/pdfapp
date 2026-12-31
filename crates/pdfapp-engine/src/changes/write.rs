//! Writes a page with all its changes. What does not change keeps its bytes.

use std::collections::HashSet;
use std::ops::Range;

use pdfapp_core::PdfError;
use pdfapp_page::Matrix;
use qpdf::{QPdf, QPdfArray, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfStream};

use super::out::{Out, RunOut};
use super::uses::Uses;
use crate::assemble::object::Id;
use crate::assemble::resources::add_names;
use crate::content::{Operands, PageContent, Stream};
use crate::document::dict;
use crate::edits::{Resources, add_content, ending, not_editable, own};

type Splice = (Range<usize>, Vec<u8>);

struct Writer<'a> {
    pdf: &'a QPdf,
    content: &'a PageContent,
    uses: &'a mut Uses,
}

/// The forms that something else uses too, and so were not changed where they are.
#[derive(Default)]
pub struct Copied {
    pub runs: HashSet<u32>,
    pub originals: Vec<Id>,
}

pub fn page(
    pdf: &QPdf,
    page: &QPdfDictionary,
    content: &PageContent,
    mut out: Out,
    uses: &mut Uses,
) -> Result<Copied, PdfError> {
    let mut writer = Writer { pdf, content, uses };
    let mut copied = Copied::default();
    // The inner ones first, which always have the higher numbers: a copy has a name of its own in
    // what draws it, which changes too.
    while let Some(run) = out.runs.last_key_value().map(|(run, _)| *run)
        && run != 0
    {
        let asked = out.runs.remove(&run).unwrap_or_default();
        let Some(copy) = writer.form(run, asked)? else {
            continue;
        };
        copied.runs.insert(run);
        copied.originals.extend(content.stream_of(run).object);
        if let Some(at) = content.runs[run as usize].drawn_by {
            let name = out.add(at.run, "/XObject", &copy);
            let place = content.operation(at).range();
            out.splice(at.run, place, format!("{name} Do"));
        }
    }
    if let Some(asked) = out.runs.remove(&0) {
        let stream = &content.streams[0];
        let splices = writer.in_order(stream, &asked)?;
        if !splices.is_empty() {
            page.set("/Contents", writer.contents(stream, &splices));
        }
        let bytes = with(stream, 0..stream.bytes.len(), &splices);
        if let Some(resources) = writer.resources(0, &asked, &bytes)? {
            page.set("/Resources", resources);
        }
    }
    // They show the page as it was: a small picture of it, and what the program that drew it kept.
    page.remove("/Thumb");
    page.remove("/PieceInfo");
    // It can have such a picture too.
    page.remove("/Metadata");
    if !out.after.is_empty() {
        let before = pdf.new_stream(b"q\n");
        add_content(pdf, page, &before, Matrix::IDENTITY, &out.after)
            .map_err(|why| not_editable(content.index, &why))?;
    }
    Ok(copied)
}

/// Whether something else in the document can draw a form of a page, or this page again: then it is
/// changed only in a copy.
pub fn is_shared(
    pdf: &QPdf,
    content: &PageContent,
    run: u32,
    uses: &mut Uses,
) -> Result<bool, PdfError> {
    let mut writer = Writer { pdf, content, uses };
    Ok(run != 0 && !writer.is_only_use(run)?)
}

impl Writer<'_> {
    /// Changes a form where it is, or gives a copy with the changes when something else uses it.
    fn form(&mut self, run: u32, asked: RunOut) -> Result<Option<QPdfObject>, PdfError> {
        let stream = self.content.stream_of(run);
        let original = self.object_of(run);
        let original = original.ok_or_else(|| PdfError::internal("a form that is no object"))?;
        let splices = self.in_order(stream, &asked)?;
        let bytes = with(stream, 0..stream.bytes.len(), &splices);
        let resources = self.resources(run, &asked, &bytes)?;
        let entries = QPdfStream::from(original.clone()).get_dictionary();
        let is_only = self.is_only_use(run)?;
        let (form, written) = if is_only {
            let null = self.pdf.new_null();
            QPdfStream::from(original.clone()).replace_data(bytes, &null, &null);
            (original, entries)
        } else {
            let copy = self.pdf.new_stream(&bytes);
            let written = copy.get_dictionary();
            // The place in the accessibility tags is of the original.
            let is_own = |key: &str| {
                let own = [
                    "/Length",
                    "/Filter",
                    "/DecodeParms",
                    "/StructParent",
                    "/StructParents",
                    "/PieceInfo",
                ];
                own.contains(&key)
            };
            for key in entries.keys().iter().filter(|key| !is_own(key)) {
                if let Some(value) = entries.get(key) {
                    written.set(key, value);
                }
            }
            (copy.as_object().clone(), written)
        };
        written.remove("/PieceInfo");
        if let Some(resources) = resources {
            written.set("/Resources", resources);
        }
        if let Some(sides) = asked.sides {
            let around = self.pdf.new_array();
            for side in [sides.left, sides.top, sides.right, sides.bottom] {
                around.push(self.pdf.new_real(side, 4));
            }
            written.set("/BBox", around);
        }
        Ok((!is_only).then_some(form))
    }

    fn object_of(&self, run: u32) -> Option<QPdfObject> {
        let (number, generation) = self.content.stream_of(run).object?;
        self.pdf.get_object_by_id(number, generation)
    }

    /// Whether changing a form where it is changes only this drawing of it: everything on the way
    /// from the page to it must be used once.
    fn is_only_use(&mut self, mut run: u32) -> Result<bool, PdfError> {
        // Other pages can inherit the same ones, and what was not read can draw it again.
        if self.content.inherits_resources || !self.content.is_complete {
            return Ok(false);
        }
        while let Some(at) = self.content.runs[run as usize].drawn_by {
            let stream = self.content.runs[run as usize].stream;
            let Some(form) = self.object_of(run) else {
                return Ok(false);
            };
            let operation = self.content.operation(at);
            let operands = Operands::read(self.content.stream(at).operands(operation));
            let name = operands
                .name(0)
                .and_then(|name| std::str::from_utf8(name).ok());
            let Some(name) = name.map(|name| format!("/{name}")) else {
                return Ok(false);
            };
            if self.uses.may_borrow(self.pdf, "/XObject", &name)? {
                return Ok(false);
            }
            let mut on_the_way = vec![form];
            for around in [at.run, 0] {
                let Some(resources) = self.content.resources_of(around) else {
                    continue;
                };
                let drawings = dict(resources.clone()).and_then(|all| all.get("/XObject"));
                on_the_way.push(resources.clone());
                on_the_way.extend(drawings);
            }
            let is_only = |object: &QPdfObject| self.uses.is_only(self.pdf, object);
            if self.content.times_drawn(stream) != 1 || !on_the_way.iter().all(is_only) {
                return Ok(false);
            }
            run = at.run;
        }
        Ok(true)
    }

    /// Those of a run, when they are not as they were. `bytes` is its new content.
    fn resources(
        &mut self,
        run: u32,
        asked: &RunOut,
        bytes: &[u8],
    ) -> Result<Option<QPdfObject>, PdfError> {
        if asked.resources.is_none() && asked.dropped.is_empty() {
            return Ok(None);
        }
        // They are a copy, for this content alone and for what looks in it for what it lacks.
        let copy;
        let resources = match &asked.resources {
            Some(resources) => resources.dictionary(),
            None => {
                let around = self.content.resources_of(run).cloned();
                copy = Resources::copy_of(self.pdf, around.and_then(dict));
                copy.dictionary()
            }
        };
        let mut names = HashSet::new();
        if !asked.dropped.is_empty() {
            add_names(bytes, &mut names);
        }
        for (part, name) in &asked.dropped {
            let is_used = !self.content.is_complete
                || names.contains(name)
                || self.uses.may_borrow(self.pdf, part, name)?;
            let known = resources.get(part).and_then(dict);
            if let Some(known) = known.filter(|_| !is_used) {
                let copy = own(&known);
                copy.remove(name);
                resources.set(part, copy);
            }
        }
        Ok(Some(resources.as_object().clone()))
    }

    /// What is asked for a content, from its start, with what closing it needs.
    fn in_order(&self, stream: &Stream, asked: &RunOut) -> Result<Vec<Splice>, PdfError> {
        let mut splices = asked.splices.clone();
        if asked.is_closed {
            let ending = ending::of(&stream.bytes);
            if ending.takes_what_follows {
                let why = "an image inside it has too few bytes";
                return Err(not_editable(self.content.index, why));
            }
            // Around those that are already at its ends.
            splices.insert(0, (0..0, b"q\n".to_vec()));
            for &unmatched in stream.blocks().unmatched() {
                let range = stream.operations[unmatched as usize].range();
                splices.push((range, Vec::new()));
            }
            let end = stream.bytes.len();
            let closing = [b"\n", &ending.closing[..], b"\nQ\n"].concat();
            splices.push((end..end, closing));
        }
        // One that only adds goes before one that takes the place of what follows.
        splices.sort_by_key(|(range, _)| (range.start, range.end));
        let is_apart = |pair: &[Splice]| pair[0].0.end <= pair[1].0.start;
        let is_inside = |(range, _): &Splice| range.end <= stream.bytes.len();
        if !splices.windows(2).all(is_apart) || !splices.iter().all(is_inside) {
            return Err(PdfError::internal("two changes of the same bytes"));
        }
        Ok(splices)
    }

    /// The objects of the content of a page. Those without changes are the ones that were there,
    /// which other pages may use too.
    fn contents(&self, stream: &Stream, splices: &[Splice]) -> QPdfArray {
        let contents = self.pdf.new_array();
        if stream.parts.is_empty() {
            contents.push(self.pdf.new_stream(with(stream, 0..0, splices)));
        }
        let mut parts = stream.parts.iter().peekable();
        let mut left = splices;
        while let Some(part) = parts.next() {
            let mut range = part.range.clone();
            let here = loop {
                let here = left.partition_point(|(place, _)| place.start <= range.end);
                let reached = left[..here].last().map_or(0, |(place, _)| place.end);
                // What changes can start in one and end in another: they become one.
                match parts.next_if(|_| reached > range.end) {
                    Some(next) => range.end = next.range.end,
                    None => break here,
                }
            };
            let (here, after) = left.split_at(here);
            left = after;
            let same = part.object.filter(|_| here.is_empty());
            let same = same.and_then(|(id, generation)| self.pdf.get_object_by_id(id, generation));
            match same {
                Some(object) => contents.push(object),
                None => contents.push(self.pdf.new_stream(with(stream, range, here))),
            }
        }
        contents
    }
}

/// A part of a content with some changes, which are in it and in order.
fn with(stream: &Stream, range: Range<usize>, splices: &[Splice]) -> Vec<u8> {
    let splices = splices
        .iter()
        .map(|(place, bytes)| (place.clone(), &bytes[..]));
    stream.spliced(range, splices)
}
