//! Builds a document with chosen pages of one or more others: what merging, splitting,
//! extracting and organizing have in common.
//!
//! Copying a page is the easy part. What people notice is around it: bookmarks, links, form
//! fields, layers, page numbers. Those that lead to a page that was left out are removed, and
//! the others are connected to the new pages.

mod destinations;
mod form;
mod labels;
mod layers;
pub(crate) mod object;
mod outline;
pub(crate) mod resources;
mod source;
mod wiring;
mod xmp;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::marker::PhantomData;
use std::path::Path;

use pdfapp_core::{ErrorCode, InputFile, Notice, PageRef, PdfError, pages};
use qpdf::{
    ObjectStreamMode, QPdf, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream,
    QPdfWriter, StreamDecodeLevel,
};

pub use source::{Source, check_real_pages, needs_adobe};

use crate::document::{self, dict, inherited};
use crate::{open, save};
use destinations::{Name, read_name_tree, write_name_tree};
use form::{Adapted, Common, Fields};
use object::{bring, free_name, name, new_indirect};
use wiring::Wiring;

/// A new document, not written yet.
pub struct Assembled<'a> {
    pub pdf: QPdf,
    /// What happened to the form. For the links see [`Losses`].
    pub notices: Vec<Notice>,
    /// Links that were removed because their page is not in the document.
    lost_links: u32,
    /// The bookmarks that were left out: source and position.
    lost_bookmarks: BTreeSet<(usize, u32)>,
    /// The next document may be built in the same place: this one must be gone by then.
    sources: PhantomData<&'a mut [Source]>,
    /// The newest version of the format among the sources.
    version: String,
}

impl Assembled<'_> {
    pub fn save(
        &self,
        path: &Path,
        configure: impl FnOnce(&mut QPdfWriter),
    ) -> Result<(), PdfError> {
        save::save_with(&self.pdf, path, |writer| {
            writer.minimum_pdf_version(&self.version);
            // Smaller, and the originals are often written like this too.
            writer.object_stream_mode(ObjectStreamMode::Generate);
            configure(writer);
        })
    }
}

/// Counts the links and bookmarks that were lost, over all the results of one document.
#[derive(Default)]
pub struct Losses {
    links: u32,
    bookmarks: Option<BTreeSet<(usize, u32)>>,
}

impl Losses {
    pub fn add(&mut self, result: &Assembled) {
        self.links += result.lost_links;
        // Dividing a document sends each bookmark to one of the parts: it is lost only when it
        // is in none.
        self.bookmarks = Some(match self.bookmarks.take() {
            Some(before) => &before & &result.lost_bookmarks,
            None => result.lost_bookmarks.clone(),
        });
    }

    pub fn notice(&self) -> Option<Notice> {
        let count = self.links + self.bookmarks.as_ref().map_or(0, |lost| lost.len() as u32);
        (count > 0).then_some(Notice::LinksRemoved(count))
    }
}

/// What keeps a document from being read or used freely.
#[derive(Clone, Copy, Default)]
pub struct Protection {
    /// It cannot be opened without a password.
    pub password: bool,
    /// What is forbidden, as in [`document::forbidden`].
    pub forbidden: i64,
}

impl Protection {
    pub fn of(input: &InputFile, pdf: &QPdf) -> Protection {
        if !pdf.is_encrypted() {
            return Protection::default();
        }
        // The password that was given may be the one that only lifts the restrictions.
        let opens_freely =
            input.password.is_none() || open::pdf(&InputFile::new(&input.path)).is_ok();
        Protection {
            password: !opens_freely,
            forbidden: document::forbidden(pdf),
        }
    }

    /// What to say when pages with this protection go in a document with another one. A
    /// different password is still a password.
    pub fn lost_in(self, result: Protection) -> Option<Notice> {
        if self.password && !result.password {
            Some(Notice::PasswordRemoved)
        } else {
            (self.forbidden & !result.forbidden != 0).then_some(Notice::RestrictionsRemoved)
        }
    }
}

/// Some pages of a source, each at most once. A page that is asked for twice is in two
/// instances, as if the same file had been given twice: so each copy has its own fields.
struct Instance {
    source: usize,
    /// From the page in the source to the position in the result.
    pages: BTreeMap<u32, usize>,
}

/// Everything that is decided before creating anything.
struct Plan<'a> {
    sources: &'a [Source],
    instances: Vec<Instance>,
    /// Which instance and page of the source is at each position.
    places: Vec<(usize, u32)>,
    /// Where a page of a source is for the first time.
    first: HashMap<(usize, u32), usize>,
    /// The sources with every page in the result.
    whole: HashSet<usize>,
    /// The pages of the result, prepared each in its source.
    new_pages: Vec<QPdfDictionary>,
    /// The fields of each instance.
    fields: Vec<Fields>,
    /// By source.
    adapted: Vec<Adapted>,
    /// By source: the named destinations with a new name.
    renamed: Vec<HashMap<Name, Name>>,
}

impl Plan<'_> {
    /// Where the links of an instance find a page: among its own if possible.
    fn locate(&self, instance: usize, page: u32) -> Option<usize> {
        let instance = &self.instances[instance];
        let own = instance.pages.get(&page).copied();
        own.or_else(|| self.first(instance.source, page))
    }

    fn first(&self, source: usize, page: u32) -> Option<usize> {
        self.first.get(&(source, page)).copied()
    }

    /// The sources with at least one page in the result, in order, with their first instance.
    fn used(&self) -> BTreeMap<usize, usize> {
        let mut used = BTreeMap::new();
        for (index, instance) in self.instances.iter().enumerate() {
            used.entry(instance.source).or_insert(index);
        }
        used
    }
}

/// Builds a document with these pages, in this order. The sources can be used again as soon as
/// the document is written and dropped.
pub fn assemble<'a>(
    sources: &'a mut [Source],
    pages: &[PageRef],
) -> Result<Assembled<'a>, PdfError> {
    let sources: &[Source] = sources;
    let mut plan = arrange(sources, pages)?;
    let used = plan.used();
    let first_source = &sources[*used.keys().next().expect("there is at least a page")];

    let (common, renamed_fields) = plan_forms(&mut plan);
    let named = plan_destinations(&mut plan, &used);
    let plan = plan;

    let mut wirings: Vec<Wiring> = (0..plan.instances.len())
        .map(|instance| Wiring::connect(&plan, instance))
        .collect();

    // To know which layers the pages use, no earlier result can be in the same document.
    let has_layers = used.keys().any(|&source| sources[source].has_layers);
    let target = first_source.new_document(has_layers)?;
    let mut copied = Vec::with_capacity(pages.len());
    for (position, reference) in pages.iter().enumerate() {
        let (instance, page) = plan.places[position];
        fill_page(&plan, &mut wirings[instance], page, position);
        let new = &plan.new_pages[position];
        if reference.rotate != 0 {
            document::rotate(&new.owner(), new, reference.rotate);
        }
        let page = bring(&target, new.as_object().clone());
        let page = dict(page)
            .ok_or_else(|| PdfError::new(ErrorCode::DamagedPdf, "a page cannot be copied"))?;
        target
            .add_page(&page, false)
            .map_err(|error| open::qpdf_error(&error))?;
        copied.push(page);
    }
    // Everything the pages use has a smaller number than this.
    let after_pages = target.new_null().into_indirect();

    let root = target
        .get_root()
        .ok_or_else(|| PdfError::internal("the new document has no catalog"))?;
    write_first(&target, &root, first_source);
    let first_instance = *used.values().next().expect("there is at least a page");
    if let Some(start) = opening(first_source, &mut wirings[first_instance]) {
        root.set("/OpenAction", bring(&target, start));
    }

    if let Some(form) = write_form(&target, &plan, &wirings, &common) {
        root.set("/AcroForm", form);
    }

    let lost_bookmarks = {
        let mut writer = outline::Writer {
            target: &target,
            plan: &plan,
            pages: &copied,
            lost: BTreeSet::new(),
        };
        let firsts: HashSet<usize> = used.values().copied().collect();
        let mut firsts: Vec<_> = wirings
            .iter_mut()
            .enumerate()
            .filter(|(index, _)| firsts.contains(index))
            .map(|(index, wiring)| (plan.instances[index].source, wiring))
            .collect();
        firsts.sort_by_key(|&(source, _)| source);
        if let Some(outline) = writer.write(&mut firsts) {
            root.set("/Outlines", outline);
        }
        writer.lost
    };

    write_names(&target, &root, &plan, &used, &named, &copied);
    if let Some(layers) = layers::write(
        &target,
        used.keys()
            .map(|&source| (&sources[source], plan.whole.contains(&source))),
        &after_pages,
    ) {
        root.set("/OCProperties", layers);
    }
    let labels = plan.places.iter().map(|&(instance, page)| {
        let source = &sources[plan.instances[instance].source];
        (page, source.labels.as_ref())
    });
    if let Some(labels) = labels::write(&target, labels) {
        root.set("/PageLabels", labels);
    }

    let mut notices = Vec::new();
    if used.keys().any(|&source| sources[source].has_xfa) {
        notices.push(Notice::XfaRemoved);
    }
    if renamed_fields > 0 {
        notices.push(Notice::FieldsRenamed(renamed_fields));
    }
    let not_calculated: usize = wirings.iter().map(|w| w.not_calculated.len()).sum();
    if not_calculated > 0 {
        notices.push(Notice::CalculationsRemoved(not_calculated as u32));
    }
    let written = document::page_count(&target)?;
    if written as usize != pages.len() {
        let detail = format!("{written} pages instead of {}", pages.len());
        return Err(PdfError::new(ErrorCode::Internal, detail));
    }
    Ok(Assembled {
        notices,
        lost_links: wirings.iter().map(|wiring| wiring.lost).sum(),
        lost_bookmarks,
        version: newest_version(used.keys().map(|&source| &sources[source])),
        sources: PhantomData,
        pdf: target,
    })
}

/// Checks the pages and divides them into instances.
fn arrange<'a>(sources: &'a [Source], pages: &[PageRef]) -> Result<Plan<'a>, PdfError> {
    if pages.is_empty() {
        return Err(PdfError::new(ErrorCode::EmptyPdf, "no page was chosen"));
    }
    let mut plan = Plan {
        sources,
        instances: Vec::new(),
        places: Vec::with_capacity(pages.len()),
        first: HashMap::new(),
        whole: HashSet::new(),
        new_pages: Vec::with_capacity(pages.len()),
        fields: Vec::new(),
        adapted: Vec::new(),
        renamed: vec![HashMap::new(); sources.len()],
    };
    // The fields that each instance already has.
    let mut taken: Vec<HashSet<usize>> = Vec::new();
    let mut of_source: Vec<Vec<usize>> = vec![Vec::new(); sources.len()];
    for (position, reference) in pages.iter().enumerate() {
        let index = reference.source as usize;
        let source = sources.get(index).ok_or_else(|| {
            PdfError::new(
                ErrorCode::InvalidOption,
                format!("file {} of {}", index + 1, sources.len()),
            )
            .arg("pages")
        })?;
        if reference.page >= source.page_count() {
            return Err(
                pages::out_of_range(reference.page.saturating_add(1), source.page_count())
                    .at_input(index),
            );
        }
        let widgets = source
            .form
            .as_ref()
            .map_or(&[][..], |form| form.widgets_of(reference.page));
        // Two pages of the original can show the same object, too.
        let free = of_source[index].iter().copied().find(|&instance| {
            !plan.instances[instance].pages.contains_key(&reference.page)
                && !widgets.iter().any(|node| taken[instance].contains(node))
        });
        let instance = free.unwrap_or_else(|| {
            plan.instances.push(Instance {
                source: index,
                pages: BTreeMap::new(),
            });
            taken.push(HashSet::new());
            of_source[index].push(plan.instances.len() - 1);
            plan.instances.len() - 1
        });
        plan.instances[instance]
            .pages
            .insert(reference.page, position);
        taken[instance].extend(widgets);
        plan.places.push((instance, reference.page));
        plan.first
            .entry((index, reference.page))
            .or_insert(position);
        let page = new_indirect(&source.pdf);
        // Copying stops at objects with this type.
        page.set("/Type", source.pdf.new_name("/Page"));
        plan.new_pages.push(page);
    }
    for (index, source) in sources.iter().enumerate() {
        if (0..source.page_count()).all(|page| plan.first(index, page).is_some()) {
            plan.whole.insert(index);
        }
    }
    Ok(plan)
}

/// Chooses the fields, and gives new names to fields and fonts that would clash. Returns how
/// many fields have a new name.
fn plan_forms(plan: &mut Plan) -> (Common, u32) {
    let mut common = Common::default();
    let mut taken = HashSet::new();
    let mut count = 0;
    let mut chosen = Vec::new();
    let mut seen = HashSet::new();
    // In the order of the files, not of their pages: the first file keeps its names.
    let mut order: Vec<usize> = (0..plan.instances.len()).collect();
    order.sort_by_key(|&instance| plan.instances[instance].source);
    plan.adapted = plan.sources.iter().map(|_| Adapted::default()).collect();
    for index in order {
        let instance = &plan.instances[index];
        let fields = match &plan.sources[instance.source].form {
            Some(form) => {
                let first = seen.insert(instance.source);
                let mut fields = form.choose(
                    &instance.pages,
                    first,
                    plan.whole.contains(&instance.source),
                );
                count += fields.rename(form, &mut taken);
                if first {
                    plan.adapted[instance.source] = common.add(form);
                }
                fields
            }
            None => Fields::default(),
        };
        chosen.push((index, fields));
    }
    chosen.sort_by_key(|&(index, _)| index);
    plan.fields = chosen.into_iter().map(|(_, fields)| fields).collect();
    (common, count)
}

/// The names of places that are in the result: source, old name and position of the page.
type Named = BTreeMap<Name, (usize, Name)>;

/// Gives a new name to the places that have the same name in two files.
fn plan_destinations(plan: &mut Plan, used: &BTreeMap<usize, usize>) -> Named {
    let mut named = Named::new();
    let mut taken = HashSet::new();
    for &source in used.keys() {
        let present: Vec<&Name> = plan.sources[source]
            .destinations
            .0
            .iter()
            .filter(|(name, place)| name.is_exact() && plan.first(source, place.page).is_some())
            .map(|(name, _)| name)
            .collect();
        let own: HashSet<&Name> = present.iter().copied().collect();
        for name in present {
            let mut new = name.clone();
            if taken.contains(name) {
                new = name.renamed(|new| taken.contains(new) || own.contains(new));
                plan.renamed[source].insert(name.clone(), new.clone());
            }
            taken.insert(new.clone());
            named.insert(new, (source, name.clone()));
        }
    }
    named
}

/// Writes in a new page what was in the old one. The annotations are already there.
fn fill_page(plan: &Plan, wiring: &mut Wiring, page: u32, position: usize) {
    let source_index = plan.instances[plan.places[position].0].source;
    let source = &plan.sources[source_index];
    let old = &source.pages.list[page as usize];
    let new = &plan.new_pages[position];
    for key in old.keys() {
        match key.as_str() {
            "/Type" | "/Parent" | "/Annots" => {}
            // Written below, because they can come from a parent.
            "/Resources" | "/MediaBox" | "/CropBox" | "/Rotate" => {}
            // Parts of structures that go across the whole document: articles, accessibility
            // tags, color separations, variable documents, slides.
            "/B"
            | "/StructParents"
            | "/SeparationInfo"
            | "/DPart"
            | "/TemplateInstantiated"
            | "/PresSteps" => {}
            "/AA" => {
                if let Some(value) = old.get(&key).and_then(|v| wiring.rewire_or_drop(v)) {
                    new.set(&key, value);
                }
            }
            _ => {
                if let Some(value) = old.get(&key) {
                    new.set(&key, value);
                }
            }
        }
    }
    for key in ["/MediaBox", "/CropBox", "/Rotate"] {
        if let Some(value) = inherited(old, key) {
            new.set(key, value);
        }
    }
    let resources = resources::of(old).unwrap_or_else(|| source.pdf.new_dictionary());
    if plan.whole.contains(&source_index) {
        // With every page in the result there is nothing to leave out.
        new.set("/Resources", resources);
    } else {
        resources::trim(old, new, resources, &source.drawings);
    }
}

/// What only one document can decide: title and author, how to open it, its language.
fn write_first(target: &QPdf, root: &QPdfDictionary, source: &Source) {
    for key in [
        "/Lang",
        "/ViewerPreferences",
        "/PageLayout",
        "/PageMode",
        "/URI",
    ] {
        if let Some(value) = source.root.get(key) {
            root.set(key, bring(target, value));
        }
    }
    if let Some(info) = source
        .pdf
        .get_trailer()
        .and_then(|trailer| trailer.get("/Info"))
        && let Some(trailer) = target.get_trailer()
    {
        trailer.set("/Info", bring(target, info));
    }
    if let Some(metadata) = source.root.get("/Metadata")
        && metadata.get_type() == QPdfObjectType::Stream
    {
        let stream = QPdfStream::from(metadata.clone());
        if !document::traits(&source.pdf).pdfa {
            root.set("/Metadata", bring(target, metadata));
        } else if let Some(xmp) = stream
            .get_data(StreamDecodeLevel::Generalized)
            .ok()
            .and_then(|xmp| xmp::without_pdfa(&xmp))
        {
            let entries = [
                ("/Type", target.new_name("/Metadata")),
                ("/Subtype", target.new_name("/XML")),
            ];
            let stream = target.new_stream_with_dictionary(entries, xmp);
            root.set("/Metadata", stream.into_indirect());
        }
    }
}

/// What happens when the document is opened: usually, going to a page.
fn opening(source: &Source, wiring: &mut Wiring) -> Option<QPdfObject> {
    let start = source.root.get("/OpenAction")?;
    if start.get_type() == QPdfObjectType::Array {
        return wiring.destination(&start).ok();
    }
    // Nobody misses it: it does not count as a lost link.
    let lost = wiring.lost;
    let start = wiring.rewire_or_drop(start);
    wiring.lost = lost;
    start
}

fn write_form(
    target: &QPdf,
    plan: &Plan,
    wirings: &[Wiring],
    common: &Common,
) -> Option<QPdfDictionary> {
    let mut fields = Vec::new();
    let mut order = Vec::new();
    for (instance, wiring) in wirings.iter().enumerate() {
        let source = &plan.sources[plan.instances[instance].source];
        let Some(form) = &source.form else { continue };
        let copies = |nodes: &[usize]| -> Vec<QPdfObject> {
            let new = nodes.iter().filter_map(|&node| wiring.field(node));
            new.map(|field| bring(target, field.clone())).collect()
        };
        fields.extend(copies(form.roots()));
        let calculated: Vec<usize> = form
            .calculation_order()
            .into_iter()
            .filter(|node| {
                !wiring.not_calculated.contains(node)
                    && !plan.fields[instance].is_renamed(form, *node)
            })
            .collect();
        order.extend(copies(&calculated));
    }
    (!fields.is_empty()).then(|| common.write(target, fields, order))
}

/// Named destinations, attached files, and the scripts that forms use.
fn write_names(
    target: &QPdf,
    root: &QPdfDictionary,
    plan: &Plan,
    used: &BTreeMap<usize, usize>,
    named: &Named,
    pages: &[QPdfDictionary],
) {
    let names = target.new_dictionary();

    let mut strings = BTreeMap::new();
    let old = target.new_dictionary();
    for (new, (source, name)) in named {
        let place = &plan.sources[*source].destinations.0[name];
        let position = plan
            .first(*source, place.page)
            .expect("only places in the result have a name");
        let value = place.to_array(&pages[position]);
        match new {
            Name::String(bytes) => {
                strings.insert(bytes.clone(), value);
            }
            Name::Old(name) => old.set(name, value),
        }
    }
    if !old.keys().is_empty() {
        root.set("/Dests", old);
    }
    if let Some(tree) = write_name_tree(target, &strings) {
        names.set("/Dests", tree);
    }

    for tree in ["/EmbeddedFiles", "/JavaScript"] {
        let mut entries: BTreeMap<Vec<u8>, QPdfObject> = BTreeMap::new();
        for (&source, &instance) in used {
            let own = if tree == "/EmbeddedFiles" {
                plan.sources[source].attachments.clone()
            } else if plan.whole.contains(&source) || !plan.fields[instance].is_empty() {
                read_name_tree(&plan.sources[source].root, tree)
            } else {
                Vec::new()
            };
            for (key, value) in own {
                let key = if entries.contains_key(&key) {
                    let text = String::from_utf8_lossy(&key);
                    free_name(&text, |new| entries.contains_key(new.as_bytes())).into_bytes()
                } else {
                    key
                };
                entries.insert(key, bring(target, value));
            }
        }
        if let Some(entries) = write_name_tree(target, &entries) {
            names.set(tree, entries);
        }
    }
    if !names.keys().is_empty() {
        root.set("/Names", names);
    }
}

fn newest_version<'a>(sources: impl Iterator<Item = &'a Source>) -> String {
    let parse = |text: &str| -> Option<(u32, u32)> {
        let (major, minor) = text.trim_start_matches('/').split_once('.')?;
        Some((major.parse().ok()?, minor.parse().ok()?))
    };
    let (major, minor) = sources
        .flat_map(|source| {
            let in_catalog = source.root.get("/Version").and_then(|v| name(&v));
            [Some(source.pdf.get_pdf_version()), in_catalog]
        })
        .flatten()
        .filter_map(|version| parse(&version))
        // Nonsense in a damaged header must not stop readers.
        .filter(|&(major, minor)| (major == 1 && minor < 8) || (major, minor) == (2, 0))
        .max()
        .unwrap_or_default()
        // What the results are written with, and images with transparency, need this.
        .max((1, 5));
    format!("{major}.{minor}")
}
