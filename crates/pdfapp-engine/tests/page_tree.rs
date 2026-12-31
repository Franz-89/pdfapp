//! A document can list the same page more than once, or a whole node of the tree of its pages, and
//! say a wrong number of them. Readers show a page every time it is listed: so must every tool.

mod common;

use std::collections::HashMap;

use common::{Bench, draw};
use pdfapp_core::{ErrorCode, InputFile, Notice, Options, PageRef, Secret, ToolId};
use pdfapp_engine::{Renderer, inspect};
use pdfapp_page::*;
use pdfapp_testkit::{Permissions, RawPdf, check, encrypt, labels, rotations};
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

/// The numbers on the pages, as PDFium shows them.
fn shown(file: &InputFile) -> Vec<String> {
    let reference = tempfile::tempdir().unwrap();
    let path = reference.path().join("reference.pdf");
    let kids: Vec<Kid> = (1..=5).map(Page).collect();
    std::fs::write(&path, Tree::new().build(&kids, Count::Right)).unwrap();
    let reference = InputFile::new(path);
    let known: Vec<Vec<u8>> = (0..5).map(|page| draw(&reference, page)).collect();
    let count = Renderer::new().page_count(file).unwrap();
    (0..count)
        .map(|page| {
            let drawn = draw(file, page);
            let found = known.iter().position(|known| *known == drawn);
            found.map_or("?".into(), |index| (index + 1).to_string())
        })
        .collect()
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
    let secret = || Options::new().with("new-password", Secret::new("pw"));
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
        let catalog = raw.add("<< /Type /Catalog /Pages 91 0 R >>");
        raw.finish(catalog)
    };
    let pages = endless("<< /Type /Page /MediaBox [0 0 200 200] >>");
    let nodes = endless("<< /Type /Pages /Kids [] /Count 0 >>");
    for pdf in [circle, pages.clone(), without_table(pages), nodes] {
        let input = bench.file("a.pdf", pdf);
        let run = |tool| bench.run(tool, std::slice::from_ref(&input), Options::new());
        assert_eq!(inspect(&input).unwrap_err().code, ErrorCode::DamagedPdf);
        assert_eq!(run(ToolId::Rotate).unwrap_err().code, ErrorCode::DamagedPdf);
        match run(ToolId::Repair) {
            Ok(ran) => assert!(ran.notices.contains(&Notice::OriginalDamaged)),
            Err(error) => assert_eq!(error.code, ErrorCode::NothingToRecover),
        }
    }
}
