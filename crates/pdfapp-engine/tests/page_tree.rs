//! A document can list the same page more than once, or a whole node of the tree of its pages, and
//! say a wrong number of them. Readers show a page every time it is listed: so must every tool.

mod common;

use std::collections::HashMap;

use common::read::{dict, entry};
use common::{Bench, draw};
use pdfapp_core::{Area, ErrorCode, InputFile, Layer, Notice, Options, PageRef, Secret, ToolId};
use pdfapp_engine::{Renderer, inspect};
use pdfapp_page::*;
use pdfapp_testkit::{Permissions, RawPdf, check, encrypt, labels, open, rotations};
use qpdf::{ObjectStreamMode, QPdf};

/// What a node of the tree lists.
#[derive(Clone)]
enum Kid {
    /// The page with this number: the same object every time.
    Page(u32),
    /// The node with this name: the same object every time.
    Node(&'static str, Vec<Kid>),
    /// A number that is no object.
    Nothing,
}

use Kid::{Node, Nothing, Page};

#[derive(Clone, Copy, PartialEq)]
enum Count {
    Right,
    Plus(i32),
    None,
}

struct Tree {
    raw: RawPdf,
    font: usize,
    known: HashMap<String, usize>,
    /// Entries of the pages, by their number.
    entries: HashMap<u32, &'static str>,
    /// Entries of the nodes, by their name.
    node_entries: HashMap<&'static str, &'static str>,
    /// All the nodes have the same array of kids, an object of its own.
    one_array: bool,
}

impl Tree {
    fn new() -> Tree {
        let mut raw = RawPdf::new();
        let font = raw.add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
        Tree {
            raw,
            font,
            known: HashMap::new(),
            entries: HashMap::new(),
            node_entries: HashMap::new(),
            one_array: false,
        }
    }

    fn page(&mut self, number: u32, parent: usize) -> usize {
        let name = number.to_string();
        if let Some(&object) = self.known.get(&name) {
            return object;
        }
        let text = format!("BT /F1 90 Tf 40 60 Td ({number}) Tj ET");
        let content = self.raw.add_stream("", text.as_bytes());
        let font = self.font;
        let entries = self
            .entries
            .get(&number)
            .unwrap_or(&"/MediaBox [0 0 200 200]");
        let object = self.raw.add(format!(
            "<< /Type /Page /Parent {parent} 0 R /Contents {content} 0 R \
             /Resources << /Font << /F1 {font} 0 R >> >> {entries} >>"
        ));
        self.known.insert(name, object);
        object
    }

    fn node(
        &mut self,
        object: usize,
        parent: Option<usize>,
        kids: &[Kid],
        count: Count,
        own: &str,
    ) {
        let mut list = String::new();
        for kid in kids {
            let number = match kid {
                Page(number) => self.page(*number, object),
                Node(name, kids) => match self.known.get(*name) {
                    Some(&known) => known,
                    None => {
                        let new = self.raw.reserve();
                        self.known.insert((*name).to_owned(), new);
                        let own = self.node_entries.get(name).copied().unwrap_or_default();
                        self.node(new, Some(object), kids, Count::Right, own);
                        new
                    }
                },
                Nothing => 9999,
            };
            list.push_str(&format!("{number} 0 R "));
        }
        let mut list = format!("[{list}]");
        if self.one_array && parent.is_some() {
            let array = match self.known.get("array") {
                Some(&array) => array,
                None => self.raw.add(list),
            };
            self.known.insert("array".into(), array);
            list = format!("{array} 0 R");
        }
        let parent = parent.map_or(String::new(), |parent| format!("/Parent {parent} 0 R"));
        let count = match count {
            Count::Right => format!("/Count {}", listed(kids).len()),
            Count::Plus(more) => format!("/Count {}", listed(kids).len() as i32 + more),
            Count::None => String::new(),
        };
        let body = format!("<< /Type /Pages {parent} /Kids {list} {count} {own} >>");
        self.raw.set(object, body);
    }

    fn build(mut self, kids: &[Kid], count: Count) -> Vec<u8> {
        let root = self.raw.reserve();
        self.node(root, None, kids, count, "");
        let catalog = self
            .raw
            .add(format!("<< /Type /Catalog /Pages {root} 0 R >>"));
        self.raw.finish(catalog)
    }
}

/// The pages in the order in which readers show them.
fn listed(kids: &[Kid]) -> Vec<String> {
    let mut all = Vec::new();
    for kid in kids {
        match kid {
            Page(number) => all.push(number.to_string()),
            Node(_, kids) => all.extend(listed(kids)),
            Nothing => {}
        }
    }
    all
}

/// The table of the objects is not where the file says: every reader makes a new one.
fn without_table(mut pdf: Vec<u8>) -> Vec<u8> {
    let at = pdf.windows(9).rposition(|text| text == b"startxref");
    pdf.truncate(at.unwrap());
    pdf.extend(b"startxref\n7\n%%EOF\n");
    pdf
}

fn trees() -> Vec<(&'static str, Vec<Kid>)> {
    let one_two = || Node("a", vec![Page(1), Page(2)]);
    vec![
        ("beside", vec![Page(1), Page(2), Page(2), Page(3)]),
        ("apart", vec![Page(1), Page(2), Page(3), Page(2), Page(4)]),
        ("thrice", vec![Page(1), Page(2), Page(2), Page(3), Page(2)]),
        (
            "in two nodes",
            vec![one_two(), Node("b", vec![Page(2), Page(3)])],
        ),
        ("a node twice", vec![one_two(), Page(3), one_two()]),
        (
            "a node thrice",
            vec![one_two(), one_two(), Page(3), one_two()],
        ),
        (
            "a node with a node",
            vec![
                Node("b", vec![one_two(), Page(3)]),
                Page(4),
                Node("b", vec![one_two(), Page(3)]),
                one_two(),
            ],
        ),
        ("nothing twice", (1..=5).map(Page).collect()),
    ]
}

/// Every tree, with a good table and with none, and with every count.
fn documents() -> Vec<(String, Vec<u8>, Vec<String>)> {
    let mut all = Vec::new();
    for (name, kids) in trees() {
        for (said, count) in [
            ("right", Count::Right),
            ("low", Count::Plus(-1)),
            ("high", Count::Plus(2)),
            ("no", Count::None),
        ] {
            let pdf = Tree::new().build(&kids, count);
            let broken = without_table(pdf.clone());
            all.push((format!("{name}, {said} count"), pdf, listed(&kids)));
            all.push((
                format!("{name}, {said} count, no table"),
                broken,
                listed(&kids),
            ));
        }
    }
    all
}

/// The numbers on the pages, as PDFium shows them, in the small pictures and in the editor.
fn shown(file: &InputFile) -> Vec<String> {
    let count = Renderer::new().page_count(file).unwrap();
    let small = named(file, count, draw);
    assert_eq!(named(file, count, draw_in_editor), small, "in the editor");
    small
}

fn named(file: &InputFile, count: u32, draw: fn(&InputFile, u32) -> Vec<u8>) -> Vec<String> {
    let reference = tempfile::tempdir().unwrap();
    let path = reference.path().join("reference.pdf");
    let kids: Vec<Kid> = (1..=5).map(Page).collect();
    std::fs::write(&path, Tree::new().build(&kids, Count::Right)).unwrap();
    let reference = InputFile::new(path);
    let known: Vec<Vec<u8>> = (0..5).map(|page| draw(&reference, page)).collect();
    (0..count)
        .map(|page| {
            let drawn = draw(file, page);
            let found = known.iter().position(|known| *known == drawn);
            found.map_or("?".into(), |index| (index + 1).to_string())
        })
        .collect()
}

fn draw_in_editor(file: &InputFile, page: u32) -> Vec<u8> {
    let area = Area {
        page,
        scale: 1.0,
        x: 0,
        y: 0,
        width: 200,
        height: 200,
        layer: Layer::Page,
    };
    Renderer::new().render_area(file, area).unwrap().rgba
}

fn text(page: u32) -> Options {
    let object = Object {
        id: ObjectId(1),
        page: PageKey(page),
        placement: Placement::new(Rect::new(20.0, 5.0, 180.0, 35.0)),
        opacity: 1.0,
        content: Content::Text(TextBox::new("NEW")),
    };
    Options::new().with("edits", EditList::new(vec![object]))
}

#[test]
fn the_apps_show_every_page() {
    let bench = Bench::new();
    for (name, pdf, pages) in documents() {
        let input = bench.file("a.pdf", pdf);
        assert_eq!(inspect(&input).unwrap().pages.len(), pages.len(), "{name}");
        assert_eq!(shown(&input), pages, "{name}");
    }
}

#[test]
fn every_tool_keeps_every_page_in_order() {
    let bench = Bench::new();
    let every = |options: Options| options.with("mode", "every").with("every", 2);
    for (name, pdf, pages) in documents() {
        let input = bench.file("a.pdf", pdf);
        let reversed: Vec<PageRef> = (0..pages.len() as u32)
            .rev()
            .map(|page| PageRef {
                source: 0,
                page,
                rotate: 0,
            })
            .collect();
        let backwards: Vec<String> = pages.iter().rev().cloned().collect();
        let last = pages.len().to_string();
        for (tool, options, expected) in [
            (ToolId::Rotate, Options::new(), pages.clone()),
            (ToolId::Repair, Options::new(), pages.clone()),
            (ToolId::Protect, secret(), pages.clone()),
            (ToolId::Split, every(Options::new()), pages.clone()),
            (
                ToolId::Extract,
                Options::new().with("pages", last),
                pages[pages.len() - 1..].to_vec(),
            ),
            (
                ToolId::Organize,
                Options::new().with("pages", reversed),
                backwards,
            ),
            (ToolId::Edit, text(0), pages.clone()),
        ] {
            let ran = bench
                .run(tool, std::slice::from_ref(&input), options)
                .unwrap_or_else(|error| panic!("{name}, {tool:?}: {error}"));
            let password = (tool == ToolId::Protect).then_some("pw");
            let mut found = Vec::new();
            for (_, path) in &ran.files {
                check(path, password);
                let labels: Vec<String> = labels(path, password)
                    .iter()
                    .map(|label| label.replace("NEW", ""))
                    .collect();
                if password.is_none() && tool != ToolId::Rotate && tool != ToolId::Edit {
                    assert_eq!(shown(&InputFile::new(path)), labels, "{name}, {tool:?}");
                }
                let mut result = InputFile::new(path);
                if let Some(password) = password {
                    result = result.with_password(password);
                }
                let drawn = Renderer::new().page_count(&result).unwrap();
                assert_eq!(drawn as usize, labels.len(), "{name}, {tool:?}");
                found.extend(labels);
            }
            assert_eq!(found, expected, "{name}, {tool:?}");
        }

        let twice = [input.clone(), input];
        let ran = bench.run(ToolId::Merge, &twice, Options::new()).unwrap();
        assert_eq!(
            labels(ran.only(), None),
            [pages.clone(), pages.clone()].concat(),
            "{name}, merge"
        );
        let images = bench
            .run(ToolId::PdfToImages, &twice[..1], Options::new())
            .unwrap();
        assert_eq!(images.files.len(), pages.len(), "{name}, images");
    }
}

#[test]
fn a_change_stays_on_its_page() {
    let bench = Bench::new();
    for (name, pdf, pages) in documents() {
        let input = bench.file("a.pdf", pdf);
        let before: Vec<_> = (0..pages.len() as u32).map(|p| draw(&input, p)).collect();
        for page in 0..pages.len() as u32 {
            let turn = Options::new()
                .with("angle", "90")
                .with("pages", (page + 1).to_string());
            for (tool, options) in [(ToolId::Edit, text(page)), (ToolId::Rotate, turn)] {
                let ran = bench.run(tool, std::slice::from_ref(&input), options);
                let result = InputFile::new(ran.unwrap().only());
                for (other, before) in (0..).zip(&before) {
                    let same = draw(&result, other) == *before;
                    let at = format!("{name}, {tool:?} on {page}, page {other}");
                    assert_eq!(same, other != page, "{at}");
                }
            }
        }
    }
}

#[test]
fn a_page_listed_by_another_node_looks_the_same() {
    let bench = Bench::new();
    let mut tree = Tree::new();
    // Readers take what a page does not say from its parent, not from who else lists it.
    tree.entries.insert(1, "");
    tree.entries.insert(2, "");
    tree.node_entries
        .insert("a", "/MediaBox [0 0 200 200] /Rotate 90");
    tree.node_entries.insert(
        "b",
        "/MediaBox [0 0 300 200] /Rotate 180 /CropBox [10 10 50 50]",
    );
    tree.node_entries.insert("c", "/MediaBox [0 0 200 300]");
    let kids = [
        Node("a", vec![Page(1)]),
        Node("b", vec![Page(1), Page(2)]),
        Node("c", vec![Page(2), Node("a", vec![])]),
    ];
    let pdf = tree.build(&kids, Count::Plus(1));
    for pdf in [pdf.clone(), without_table(pdf)] {
        let input = bench.file("a.pdf", pdf);
        assert_eq!(inspect(&input).unwrap().pages.len(), 5);
        let turn = Options::new().with("pages", "3");
        let ran = bench.run(ToolId::Rotate, std::slice::from_ref(&input), turn);
        let ran = ran.unwrap();
        check(ran.only(), None);
        assert_eq!(rotations(ran.only(), None), [90, 90, 270, 180, 90]);
        assert_eq!(labels(ran.only(), None), ["1", "1", "2", "2", "1"]);
        let result = InputFile::new(ran.only());
        let one = draw(&input, 0);
        for page in [1, 4] {
            assert_eq!(draw(&input, page), one);
            assert_eq!(draw(&result, page), one);
        }
        assert_eq!(draw(&input, 3), draw(&input, 2));
        assert_eq!(draw(&result, 3), draw(&input, 2));
        let sizes = inspect(&input).unwrap().pages;
        assert_eq!((sizes[2], sizes[1]), (sizes[3], sizes[4]));
    }
}

#[test]
fn nodes_can_have_the_same_list() {
    let bench = Bench::new();
    let mut tree = Tree::new();
    tree.one_array = true;
    let both = || vec![Page(1), Page(2)];
    let pdf = tree.build(
        &[Node("a", both()), Page(3), Node("b", both())],
        Count::Right,
    );
    for pdf in [pdf.clone(), without_table(pdf)] {
        let input = bench.file("a.pdf", pdf);
        for tool in [ToolId::Rotate, ToolId::Repair] {
            let ran = bench.run(tool, std::slice::from_ref(&input), Options::new());
            assert_eq!(labels(ran.unwrap().only(), None), ["1", "2", "3", "1", "2"]);
        }
    }
}

#[test]
fn a_protected_document_keeps_its_pages_too() {
    let bench = Bench::new();
    for (name, kids) in trees() {
        let pdf = Tree::new().build(&kids, Count::Right);
        let pdf = encrypt(&pdf, "user", "owner", Permissions::None);
        let input = bench.file("a.pdf", pdf).with_password("user");
        for (tool, password) in [(ToolId::Unlock, None), (ToolId::Rotate, Some("user"))] {
            let ran = bench.run(tool, std::slice::from_ref(&input), Options::new());
            let ran = ran.unwrap();
            assert_eq!(labels(ran.only(), password), listed(&kids), "{name}");
        }
    }
}

/// The tree is inside a compressed stream, with or without a password.
#[test]
fn a_packed_document_without_table_keeps_its_pages_too() {
    let bench = Bench::new();
    let options = || Options::new().with("angle", "90").with("pages", "2");
    for (name, kids) in trees() {
        let plain = Tree::new().build(&kids, Count::Right);
        let mut writer = QPdf::read_from_memory(&plain).unwrap().writer();
        writer.object_stream_mode(ObjectStreamMode::Generate);
        let packed = writer.write_to_memory().unwrap();
        let secret = |pdf: &[u8]| encrypt(pdf, "user", "owner", Permissions::None);
        for (kind, pdf, password) in [
            ("packed", packed.clone(), None),
            ("protected", secret(&plain), Some("user")),
            ("packed and protected", secret(&packed), Some("user")),
        ] {
            let mut input = bench.file("a.pdf", without_table(pdf));
            if let Some(password) = password {
                input = input.with_password(password);
            }
            let name = format!("{name}, {kind}");
            // qpdf does not find the packed objects of a protected file.
            let tools = match kind {
                "packed and protected" => &[ToolId::Repair][..],
                _ => &[ToolId::Rotate, ToolId::Repair],
            };
            for &tool in tools {
                let chosen = match tool {
                    ToolId::Rotate => options(),
                    _ => Options::new(),
                };
                let ran = bench.run(tool, std::slice::from_ref(&input), chosen);
                let ran = ran.unwrap_or_else(|error| panic!("{name}, {tool:?}: {error}"));
                assert_eq!(labels(ran.only(), password), listed(&kids), "{name}");
                if tool == ToolId::Rotate {
                    let turned = rotations(ran.only(), password);
                    let expected = (0..turned.len()).map(|page| if page == 1 { 90 } else { 0 });
                    assert!(turned.iter().copied().eq(expected), "{name}: {turned:?}");
                }
            }
        }
    }
}

/// The document is whole, and nobody has to be told anything.
#[test]
fn a_repeated_page_is_no_damage() {
    let bench = Bench::new();
    for (name, kids) in trees() {
        let input = bench.file("a.pdf", Tree::new().build(&kids, Count::Right));
        assert!(!inspect(&input).unwrap().damaged, "{name}");
        for tool in [ToolId::Rotate, ToolId::Repair] {
            let ran = bench.run(tool, std::slice::from_ref(&input), Options::new());
            assert_eq!(ran.unwrap().notices, [], "{name}, {tool:?}");
        }
    }
}

#[test]
fn a_page_that_is_not_there_is_told_also_after_a_repeated_node() {
    let bench = Bench::new();
    let node = || Node("a", vec![Page(1), Page(2)]);
    let kids = [node(), node(), Nothing, Page(3)];
    let input = bench.file("a.pdf", Tree::new().build(&kids, Count::Plus(1)));
    assert!(inspect(&input).unwrap().damaged);
    assert_eq!(shown(&input), ["1", "2", "1", "2", "3"]);
    let ran = bench.run(ToolId::Rotate, &[input], Options::new()).unwrap();
    assert_eq!(ran.notices, [Notice::OriginalDamaged]);
    assert_eq!(labels(ran.only(), None), ["1", "2", "1", "2", "3"]);
}

/// qpdf leaves out a page with three oddities when it had to look for the objects by itself.
#[test]
fn an_odd_page_of_a_document_without_table_is_kept() {
    let bench = Bench::new();
    let mut tree = Tree::new();
    let odd = "/MediaBox [0 0 200 200] /Type /Leaf /Annots [1 0 R 1 0 R 1 0 R 1 0 R]";
    tree.entries.insert(2, odd);
    tree.entries.insert(4, "/Type /Leaf /Annots 7");
    let kids: Vec<Kid> = (1..=5).map(Page).collect();
    let input = bench.file("a.pdf", without_table(tree.build(&kids, Count::Right)));
    for tool in [ToolId::Rotate, ToolId::Repair] {
        let ran = bench.run(tool, std::slice::from_ref(&input), Options::new());
        assert_eq!(labels(ran.unwrap().only(), None), ["1", "2", "3", "4", "5"]);
    }
}

#[test]
fn repairing_gives_a_size_to_every_copy_of_a_page() {
    let bench = Bench::new();
    let mut tree = Tree::new();
    tree.entries.insert(2, "");
    let kids = [Page(1), Page(2), Page(3), Page(2)];
    let input = bench.file("a.pdf", without_table(tree.build(&kids, Count::Right)));
    let ran = bench.run(ToolId::Repair, &[input], Options::new()).unwrap();
    let sizes = inspect(&InputFile::new(ran.only())).unwrap().pages;
    assert_eq!(sizes, [sizes[0]; 4]);
}

#[test]
fn a_tree_without_end_is_refused() {
    let bench = Bench::new();
    let mut raw = RawPdf::new();
    raw.add("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>");
    raw.add("<< /Type /Pages /Parent 3 0 R /Kids [1 0 R 3 0 R] /Count 2 >>");
    raw.add("<< /Type /Pages /Kids [2 0 R 1 0 R] /Count 3 >>");
    let catalog = raw.add("<< /Type /Catalog /Pages 3 0 R >>");
    let circle = raw.finish(catalog);

    // Each node lists the next one twice: more pages, or empty nodes, than atoms.
    let endless = |last: &str| {
        let mut raw = RawPdf::new();
        raw.add(last);
        for next in 1..=90 {
            raw.add(format!(
                "<< /Type /Pages /Kids [{next} 0 R {next} 0 R] /Count 2 >>"
            ));
        }
        // Something to see: Repair does not count a blank page.
        raw.add_stream("", b"0 0 90 90 re f");
        let catalog = raw.add("<< /Type /Catalog /Pages 91 0 R >>");
        raw.finish(catalog)
    };
    let pages = endless("<< /Type /Page /MediaBox [0 0 200 200] /Contents 92 0 R >>");
    let nodes = endless("<< /Type /Pages /Kids [] /Count 0 >>");
    let mut repaired = 0;
    for pdf in [circle, pages.clone(), without_table(pages), nodes] {
        let input = bench.file("a.pdf", pdf);
        let run = |tool| bench.run(tool, std::slice::from_ref(&input), Options::new());
        assert_eq!(inspect(&input).unwrap_err().code, ErrorCode::DamagedPdf);
        assert_eq!(run(ToolId::Rotate).unwrap_err().code, ErrorCode::DamagedPdf);
        match run(ToolId::Repair) {
            Ok(ran) => {
                assert!(ran.notices.contains(&Notice::OriginalDamaged));
                // Each page once, or as the circle lists it.
                assert!(labels(ran.only(), None).len() <= 2);
                repaired += 1;
            }
            Err(error) => assert_eq!(error.code, ErrorCode::NothingToRecover),
        }
    }
    assert_eq!(repaired, 2);
}

/// Pages 1 and 2, then nodes one inside the other, with page 3 in the last one. Only the root says
/// how large the pages are, how they are turned and what their font is.
fn deep(nodes: usize) -> Vec<u8> {
    let mut raw = RawPdf::new();
    let font = raw.add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
    let root = raw.reserve();
    let page = |raw: &mut RawPdf, number: u32, parent: usize| {
        let text = format!("BT /F1 90 Tf 40 60 Td ({number}) Tj ET");
        let content = raw.add_stream("", text.as_bytes());
        raw.add(format!(
            "<< /Type /Page /Parent {parent} 0 R /Contents {content} 0 R >>"
        ))
    };
    let (one, two) = (page(&mut raw, 1, root), page(&mut raw, 2, root));
    let first = raw.reserve();
    let (mut node, mut parent) = (first, root);
    for depth in 1..=nodes {
        let kid = if depth == nodes {
            page(&mut raw, 3, node)
        } else {
            raw.reserve()
        };
        raw.set(
            node,
            format!("<< /Type /Pages /Parent {parent} 0 R /Kids [{kid} 0 R] /Count 1 >>"),
        );
        (node, parent) = (kid, node);
    }
    raw.set(
        root,
        format!(
            "<< /Type /Pages /Kids [{one} 0 R {two} 0 R {first} 0 R] /Count 3 /Rotate 90 \
             /MediaBox [0 0 200 200] /Resources << /Font << /F1 {font} 0 R >> >> >>"
        ),
    );
    let catalog = raw.add(format!("<< /Type /Catalog /Pages {root} 0 R >>"));
    raw.finish(catalog)
}

/// The tools want at most 100 nodes. Repair has no limit.
#[test]
fn a_page_deep_in_the_tree_is_kept() {
    let bench = Bench::new();
    let shallow = bench.file("shallow.pdf", deep(1));
    let expected: Vec<_> = (0..3).map(|page| draw(&shallow, page)).collect();
    for nodes in [1, 99, 100, 101, 150, 5000] {
        for pdf in [deep(nodes), without_table(deep(nodes))] {
            let input = bench.file("a.pdf", pdf);
            let run = |tool, pages: &str| {
                let options = match tool {
                    ToolId::Repair => Options::new(),
                    _ => Options::new().with("pages", pages),
                };
                bench.run(tool, std::slice::from_ref(&input), options)
            };
            let extracted = run(ToolId::Extract, "1-");
            if nodes <= 99 {
                let result = InputFile::new(extracted.unwrap().only());
                let drawn: Vec<_> = (0..3).map(|page| draw(&result, page)).collect();
                assert!(drawn == expected, "{nodes}");
            } else {
                assert_eq!(extracted.unwrap_err().code, ErrorCode::DamagedPdf);
            }
            let ran = run(ToolId::Repair, "").unwrap();
            assert_eq!(labels(ran.only(), None), ["1", "2", "3"], "{nodes}");
            assert_eq!(rotations(ran.only(), None), [90; 3], "{nodes}");
            let result = InputFile::new(ran.only());
            let drawn: Vec<_> = (0..3).map(|page| draw(&result, page)).collect();
            assert!(drawn == expected, "{nodes}");
        }
    }
}

/// What a page takes from the node that it says is its parent, when another node lists it too.
#[test]
fn a_copy_has_the_font_and_the_direction_of_its_parent() {
    let bench = Bench::new();
    for (of_a, of_b) in [("", "/Rotate 90"), ("/Rotate 270", "")] {
        let mut raw = RawPdf::new();
        let content = raw.add_stream("", b"BT /F2 90 Tf 40 60 Td (1) Tj ET");
        let (root, a, b) = (raw.reserve(), raw.reserve(), raw.reserve());
        let page = raw.add(format!(
            "<< /Type /Page /Parent {a} 0 R /Contents {content} 0 R >>"
        ));
        let node = |entries: &str, font: &str| {
            format!(
                "<< /Type /Pages /Parent {root} 0 R /Kids [{page} 0 R] /Count 1 {entries} \
                 /MediaBox [0 0 200 200] /Resources << /Font << /F2 << /Type /Font \
                 /Subtype /Type1 /BaseFont /{font} >> >> >> >>"
            )
        };
        raw.set(a, node(of_a, "Courier-Bold"));
        raw.set(b, node(of_b, "Times-Roman"));
        let kids = format!("<< /Type /Pages /Kids [{a} 0 R {b} 0 R] /Count 2 >>");
        raw.set(root, kids);
        let catalog = raw.add(format!("<< /Type /Catalog /Pages {root} 0 R >>"));
        let pdf = raw.finish(catalog);
        for pdf in [pdf.clone(), without_table(pdf)] {
            let input = bench.file("a.pdf", pdf);
            let ran = bench.run(ToolId::Protect, std::slice::from_ref(&input), secret());
            let result = InputFile::new(ran.unwrap().only()).with_password("pw");
            let one = draw(&input, 0);
            for (file, page) in [(&input, 1), (&result, 0), (&result, 1)] {
                assert!(draw(file, page) == one, "{of_a} {of_b} {page}");
            }
        }
    }
}

fn secret() -> Options {
    Options::new().with("new-password", Secret::new("pw"))
}

/// In some files the catalog does not lead to the root of the pages.
#[test]
fn the_page_that_is_seen_is_the_one_that_changes_whatever_the_catalog_says() {
    let bench = Bench::new();
    let build = |to: &str| {
        let kids = [
            Node("a", vec![Page(1), Page(2)]),
            Node("b", vec![Page(3), Page(4)]),
        ];
        let mut tree = Tree::new();
        let root = tree.raw.reserve();
        tree.node(root, None, &kids, Count::Right, "");
        let to = tree.known[to];
        let catalog = tree
            .raw
            .add(format!("<< /Type /Catalog /Pages {to} 0 R >>"));
        tree.raw.finish(catalog)
    };
    for to in ["1", "a", "b"] {
        for pdf in [build(to), without_table(build(to))] {
            let input = bench.file("a.pdf", pdf);
            assert_eq!(shown(&input), ["1", "2", "3", "4"], "{to}");
            let ran = bench.run(ToolId::Edit, std::slice::from_ref(&input), text(2));
            let result = InputFile::new(ran.unwrap().only());
            assert_eq!(shown(&result), ["1", "2", "?", "4"], "{to}");
        }
    }
}

#[test]
fn a_root_that_is_its_own_parent_is_corrected() {
    let bench = Bench::new();
    let mut raw = RawPdf::new();
    raw.add("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>");
    raw.add("<< /Type /Pages /Parent 2 0 R /Kids [1 0 R] /Count 1 >>");
    let catalog = raw.add("<< /Type /Catalog /Pages 2 0 R >>");
    let input = bench.file("a.pdf", raw.finish(catalog));
    let ran = bench.run(ToolId::Rotate, &[input], Options::new());
    let ran = ran.unwrap();
    check(ran.only(), None);
    let result = open(ran.only(), None);
    let root = entry(&result, "/Pages").and_then(dict).unwrap();
    assert!(!root.has("/Parent"));
}

/// The root of a file whose table is made again is put aside and back.
#[test]
fn what_the_root_says_of_the_pages_is_kept() {
    let bench = Bench::new();
    let mut raw = RawPdf::new();
    let content = raw.add_stream("", b"BT /F2 90 Tf 40 60 Td (1) Tj ET");
    let root = raw.reserve();
    let page = raw.add(format!(
        "<< /Type /Page /Parent {root} 0 R /Contents {content} 0 R >>"
    ));
    let font = "<< /Type /Font /Subtype /Type1 /BaseFont /Courier-Bold >>";
    let tree = format!(
        "<< /Type /Pages /Kids [{page} 0 R {page} 0 R] /Count 2 /Rotate 90 \
         /MediaBox [0 0 200 100] /Resources << /Font << /F2 {font} >> >> >>"
    );
    raw.set(root, tree);
    let catalog = raw.add(format!("<< /Type /Catalog /Pages {root} 0 R >>"));
    let good = bench.file("good.pdf", raw.finish(catalog));
    let broken = bench.file("broken.pdf", without_table(raw.finish(catalog)));
    let turn = Options::new().with("pages", "2");
    let ran = bench.run(ToolId::Rotate, std::slice::from_ref(&broken), turn);
    let ran = ran.unwrap();
    assert_eq!(rotations(ran.only(), None), [90, 180]);
    let one = draw(&good, 0);
    for (file, page) in [(&broken, 0), (&broken, 1), (&InputFile::new(ran.only()), 0)] {
        assert!(draw(file, page) == one, "{page}");
    }
}

/// Without anything repeated: the list has something else in it, or a page says that it is not one.
#[test]
fn odd_lists_are_shown_as_they_are_changed() {
    let bench = Bench::new();
    for (name, kids, odd, count) in [
        (
            "missing",
            vec![Page(1), Nothing, Page(2)],
            "",
            Count::Plus(1),
        ),
        (
            "missing, no count",
            vec![Page(1), Nothing, Page(2)],
            "",
            Count::None,
        ),
        ("type", vec![Page(1), Page(2)], "/Type /Foo", Count::Right),
        (
            "node type",
            vec![Page(1), Page(2)],
            "/Type /Pages",
            Count::Right,
        ),
    ] {
        let mut tree = Tree::new();
        let entries = format!("/MediaBox [0 0 200 200] {odd}");
        tree.entries.insert(2, entries.leak());
        let pdf = tree.build(&kids, count);
        for pdf in [pdf.clone(), without_table(pdf)] {
            let input = bench.file("a.pdf", pdf);
            assert_eq!(shown(&input), ["1", "2"], "{name}");
            assert_eq!(inspect(&input).unwrap().pages.len(), 2, "{name}");
            let ran = bench.run(ToolId::Edit, std::slice::from_ref(&input), text(1));
            let result = InputFile::new(ran.unwrap().only());
            assert_eq!(shown(&result), ["1", "?"], "{name}");
        }
    }
}

/// The number is hidden from PDFium in the file, or, where it is compressed, a copy is drawn.
#[test]
fn a_wrong_count_hides_no_page() {
    let bench = Bench::new();
    for more in [-2, 3, -100] {
        let kids = [Page(1), Node("a", vec![Page(2), Page(3)]), Page(4)];
        let plain = Tree::new().build(&kids, Count::Plus(more));
        let mut writer = QPdf::read_from_memory(&plain).unwrap().writer();
        writer.object_stream_mode(ObjectStreamMode::Generate);
        for pdf in [plain.clone(), writer.write_to_memory().unwrap()] {
            let input = bench.file("a.pdf", pdf);
            assert_eq!(shown(&input), ["1", "2", "3", "4"], "{more}");
        }
    }
}

#[test]
fn a_page_can_be_repeated_thousands_of_times() {
    let bench = Bench::new();
    let mut kids = vec![Page(1)];
    kids.resize(5000, Page(2));
    let pdf = Tree::new().build(&kids, Count::Right);
    for pdf in [pdf.clone(), without_table(pdf)] {
        let input = bench.file("a.pdf", pdf);
        let ran = bench.run(ToolId::Rotate, std::slice::from_ref(&input), Options::new());
        let result = InputFile::new(ran.unwrap().only());
        assert_eq!(inspect(&result).unwrap().pages.len(), 5000);
    }
}

/// qpdf writes the number of the objects only if the original has it.
#[test]
fn a_file_without_the_number_of_its_objects_is_changed() {
    let bench = Bench::new();
    let kids: Vec<Kid> = (1..=5).map(Page).collect();
    let mut tree = Tree::new();
    let blank = " ".repeat(20_000);
    tree.raw.add_stream("", blank.as_bytes());
    let pdf = tree.build(&kids, Count::Right);
    let at = pdf.windows(7).rposition(|text| text == b"trailer").unwrap();
    let trailer = String::from_utf8(pdf[at..].to_vec()).unwrap();
    // A name that means nothing.
    let trailer = trailer.replace("/Size", "/Sise");
    let no_size = [&pdf[..at], trailer.as_bytes()].concat();
    for pdf in [no_size, pdf[..at].to_vec()] {
        let input = bench.file("a.pdf", pdf);
        for tool in [
            ToolId::Compress,
            ToolId::Rotate,
            ToolId::Repair,
            ToolId::Edit,
        ] {
            let options = match tool {
                ToolId::Edit => text(0),
                _ => Options::new(),
            };
            let ran = bench.run(tool, std::slice::from_ref(&input), options);
            let ran = ran.unwrap_or_else(|error| panic!("{tool:?}: {error}"));
            check(ran.only(), None);
            assert_eq!(labels(ran.only(), None).len(), 5, "{tool:?}");
        }
    }
}

#[test]
fn a_file_that_ends_with_a_page_keeps_it() {
    let bench = Bench::new();
    let mut raw = RawPdf::new();
    raw.add("<< /Type /Catalog /Pages 2 0 R >>");
    raw.add("<< /Type /Pages /Kids [4 0 R 5 0 R] /Count 2 >>");
    raw.add_stream("", b"0 0 90 90 re f % (1)");
    for _ in 0..2 {
        raw.add("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 3 0 R >>");
    }
    let pdf = raw.finish(1);
    let end = pdf.windows(6).rposition(|text| text == b"endobj").unwrap() + 6;
    for end in [end, end + 1] {
        let input = bench.file("a.pdf", &pdf[..end]);
        let info = inspect(&input).unwrap();
        assert!(info.damaged);
        assert_eq!(info.pages.len(), 2);
        assert_eq!(Renderer::new().page_count(&input).unwrap(), 2);
        for tool in [ToolId::Rotate, ToolId::Repair] {
            let ran = bench.run(tool, std::slice::from_ref(&input), Options::new());
            let ran = ran.unwrap();
            assert_eq!(labels(ran.only(), None), ["1", "1"], "{tool:?}");
            assert!(ran.notices.contains(&Notice::OriginalDamaged));
        }
    }
}

/// What qpdf says of a file has the name of the file in it.
#[test]
fn the_name_of_a_file_is_no_damage() {
    let bench = Bench::new();
    let mut tree = Tree::new();
    tree.entries.insert(2, "/MediaBox [0 0 200 200] /Type /Foo");
    let pdf = tree.build(&[Page(1), Page(2)], Count::Right);
    let name = "ignoring page, error reading object.pdf";
    let input = bench.file(name, pdf);
    assert!(!inspect(&input).unwrap().damaged);
}

/// qpdf does not believe a number that is too high for the size of the file.
#[test]
fn an_object_with_an_absurd_number_loses_no_page() {
    let bench = Bench::new();
    for number in ["8388607", "4294967295"] {
        let kids = [Page(1), Page(2), Page(3), Page(2)];
        let mut pdf = without_table(Tree::new().build(&kids, Count::Right));
        let absurd = format!("\n{number} 0 obj\n<< /A 1 >>\nendobj\nstartxref\n7\n%%EOF\n");
        pdf.extend(absurd.as_bytes());
        let input = bench.file("a.pdf", pdf);
        for tool in [ToolId::Rotate, ToolId::Repair] {
            let ran = bench.run(tool, std::slice::from_ref(&input), Options::new());
            assert_eq!(labels(ran.unwrap().only(), None), ["1", "2", "3", "2"]);
        }
    }
}

/// One page without the brackets of a list.
#[test]
fn a_page_in_place_of_the_list_is_seen() {
    let bench = Bench::new();
    let pdf = Tree::new().build(&[Page(1)], Count::Right);
    let start = pdf.windows(7).position(|text| text == b"/Kids [").unwrap() + 6;
    let end = start + pdf[start..].iter().position(|&b| b == b']').unwrap();
    let mut pdf = pdf;
    (pdf[start], pdf[end]) = (b' ', b' ');
    let input = bench.file("a.pdf", pdf);
    assert_eq!(shown(&input), ["1"]);
    let ran = bench.run(ToolId::Rotate, &[input], Options::new());
    assert_eq!(labels(ran.unwrap().only(), None), ["1"]);
}
