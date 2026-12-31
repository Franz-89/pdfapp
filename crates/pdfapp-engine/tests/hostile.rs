//! Small files made to take minutes or gigabytes, a line of the table for each way of making one.
//! Each is read in a process of its own, which is measured.

use std::io::Write;
use std::process::Command;
use std::time::Instant;

use pdfapp_core::protocol::RunRequest;
use pdfapp_core::{InputFile, Options, ToolId};
use pdfapp_engine::content::ContentReader;
use pdfapp_testkit::RawPdf;
use qpdf::QPdf;

/// What each may take. Without optimization it is about ten times slower.
const SECONDS: f64 = if cfg!(debug_assertions) { 40.0 } else { 4.0 };
const MEGABYTES: u64 = 900;

/// The number of the file, for the process that reads it.
const FILE: &str = "PDFAPP_HOSTILE_FILE";

fn packed(some: &[u8], bytes: usize) -> Vec<u8> {
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    let some = some.repeat((1 << 20) / some.len());
    for _ in 0..bytes.div_ceil(some.len()) {
        packed.write_all(&some).unwrap();
    }
    packed.finish().unwrap()
}

const FLATE: &str = "/Filter /FlateDecode";

/// A file while it is made: objects first, then the page.
#[derive(Default)]
struct Made {
    raw: RawPdf,
    fonts: String,
    others: String,
    content: Vec<u8>,
    /// In place of the content.
    contents: Option<String>,
}

impl Made {
    fn packed(&mut self, entries: &str, some: &[u8], bytes: usize) -> usize {
        let entries = format!("{FLATE} {entries}");
        self.raw.add_stream(&entries, &packed(some, bytes))
    }

    fn finish(mut self) -> Vec<u8> {
        let contents = self.contents.take().unwrap_or_else(|| {
            let content = packed_once(&self.content);
            format!("{} 0 R", self.raw.add_stream(FLATE, &content))
        });
        let tree = self.raw.reserve();
        let page = self.raw.add(format!(
            "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 612 792] /Contents {contents} \
             /Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> {} \
             >> {} >> >>",
            self.fonts, self.others
        ));
        let kids = format!("<< /Type /Pages /Count 1 /Kids [{page} 0 R] >>");
        self.raw.set(tree, kids);
        let root = self
            .raw
            .add(format!("<< /Type /Catalog /Pages {tree} 0 R >>"));
        self.raw.finish(root)
    }
}

fn packed_once(bytes: &[u8]) -> Vec<u8> {
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    packed.write_all(bytes).unwrap();
    packed.finish().unwrap()
}

fn two_byte_font(entries: &str, inner: &str) -> String {
    format!(
        "<< /Type /Font /Subtype /Type0 /BaseFont /X /Encoding /Identity-H {entries} \
         /DescendantFonts [<< /Type /Font /Subtype /CIDFontType2 /BaseFont /X {inner} >>] >>"
    )
}

type Make = fn(&mut Made);

/// Its name, how it is made, and whether it is read whole all the same.
const FILES: [(&str, Make, bool); 24] = [
    (
        "a content that grows",
        |m| {
            let blank = m.packed("", b" ", 300 << 20);
            m.contents = Some(format!("{blank} 0 R"));
        },
        false,
    ),
    (
        "one content many times",
        |m| {
            let blank = m.packed("", b"0 0 m ", 40 << 20);
            m.contents = Some(format!("[{}]", format!("{blank} 0 R ").repeat(1000)));
        },
        false,
    ),
    (
        "a content that grows between two filters",
        |m| {
            let bytes = packed(b" ", 60 << 20);
            let blank = m
                .raw
                .add_stream("/Filter [/FlateDecode /ASCIIHexDecode]", &bytes);
            m.contents = Some(format!("[{}]", format!("{blank} 0 R ").repeat(1000)));
        },
        false,
    ),
    (
        "contents that are none",
        |m| {
            m.contents = Some(format!("[{}]", "7 ".repeat(3_000_000)));
        },
        true,
    ),
    (
        "operations without end",
        |m| m.content = b"n ".repeat(30 << 20),
        false,
    ),
    (
        "saved states",
        |m| m.content = b"q ".repeat(20 << 20),
        false,
    ),
    (
        "images in the content",
        |m| {
            m.content = b"BI/F/Fl ID EI \x01 ".repeat(2_000_000);
        },
        false,
    ),
    (
        "images that grow in the content",
        |m| {
            let one = [b"BI/F/Fl ID ".as_slice(), &packed(b"\0", 1 << 20), b" EI\n"].concat();
            m.content = one.repeat(20_000);
        },
        true,
    ),
    (
        "a form in a form in a form",
        |m| {
            let mut last = m.raw.add_stream("/Subtype /Form", b"0 0 m");
            for _ in 0..12 {
                let entries =
                    format!("/Subtype /Form /Resources << /XObject << /X {last} 0 R >> >>");
                last = m.raw.add_stream(&entries, &b"/X Do ".repeat(60));
            }
            m.others = format!("/XObject << /X {last} 0 R >>");
            m.content = b"/X Do".to_vec();
        },
        false,
    ),
    (
        "a long form many times",
        |m| {
            let form = m.packed("/Subtype /Form", b"(a) BMC EMC ", 4 << 20);
            m.others = format!("/XObject << /X {form} 0 R >>");
            m.content = b"/X Do ".repeat(100_000);
        },
        false,
    ),
    (
        "many forms",
        |m| {
            let bytes = packed(b"[<<(a)>>] m ", 30 << 20);
            for index in 0..20 {
                let form = m.raw.add_stream(&format!("/Subtype /Form {FLATE}"), &bytes);
                m.others += &format!("/X{index} {form} 0 R ");
                m.content.extend(format!("/X{index} Do ").into_bytes());
            }
            m.others = format!("/XObject << {} >>", m.others);
        },
        false,
    ),
    (
        "fonts with one long map of glyphs",
        |m| {
            let zeros = m.packed("", b"\0", 60 << 20);
            for index in 0..45 {
                let font = two_byte_font("", &format!("/CIDToGIDMap {zeros} 0 R"));
                m.fonts += &format!("/C{index} {font} ");
                m.content
                    .extend(format!("BT /C{index} 9 Tf <0001> Tj ET ").into_bytes());
            }
        },
        false,
    ),
    (
        "fonts with one long list of widths",
        |m| {
            let list = m.raw.add(format!("[{}]", "0 65535 700 ".repeat(30_000)));
            let long = m.raw.add(format!("[{}]", "500 ".repeat(60_000)));
            for index in 0..300 {
                let font = two_byte_font("", &format!("/W {list} 0 R"));
                m.fonts += &format!(
                    "/C{index} {font} /T{index} << /Type /Font /Subtype /Type3 /Widths {long} 0 R \
                 /FontMatrix [1 0 0 1 0 0] /Encoding << /Differences {long} 0 R >> >> "
                );
                let text = format!("BT /C{index} 9 Tf <0001> Tj /T{index} 9 Tf (a) Tj ET ");
                m.content.extend(text.into_bytes());
            }
        },
        false,
    ),
    (
        "fonts with a large map of characters",
        |m| {
            let map = m.packed("", b"1 beginbfchar <0001> <0041> endbfchar\n", 7 << 20);
            for index in 0..100 {
                let font = two_byte_font(&format!("/ToUnicode {map} 0 R"), "");
                m.fonts += &format!("/C{index} {font} ");
                m.content
                    .extend(format!("BT /C{index} 9 Tf <0001> Tj ET ").into_bytes());
            }
        },
        false,
    ),
    (
        "a font with one letter drawn by a long content",
        |m| {
            let letter = m.packed("", b"n ", 60 << 20);
            let letters: String = (0..3000).map(|n| format!("/a{n} {letter} 0 R ")).collect();
            m.fonts = format!(
                "/T << /Type /Font /Subtype /Type3 /Widths [1] /CharProcs << {letters} >> >>"
            );
            m.content = b"BT /T 9 Tf (a) Tj ET".to_vec();
        },
        true,
    ),
    (
        "a letter that says a book",
        |m| {
            let book = "0042".repeat(200_000);
            let map = format!("1 beginbfchar <41> <{book}> endbfchar");
            let map = m.raw.add_stream(FLATE, &packed_once(map.as_bytes()));
            m.fonts = format!(
                "/T << /Type /Font /Subtype /Type1 /BaseFont /Helvetica /ToUnicode {map} 0 R >>"
            );
            m.content = [
                b"BT /T .01 Tf (".to_vec(),
                b"A".repeat(50_000),
                b") Tj ET".to_vec(),
            ]
            .concat();
        },
        true,
    ),
    (
        "a mark that says a book",
        |m| {
            let book = "b".repeat(40_000);
            m.others = format!("/Properties << /M << /ActualText ({book}) >> >>");
            m.content = b"/P /M BDC ".repeat(150_000);
        },
        true,
    ),
    (
        "letters that say a book each",
        |m| {
            let book = "b".repeat(40_000);
            m.others = format!("/Properties << /M << /ActualText ({book}) >> >>");
            m.fonts = format!("/C {}", two_byte_font("", ""));
            let one = b"/P /M BDC <0001> Tj EMC ".repeat(50_000);
            m.content = [b"BT /C .01 Tf ".to_vec(), one, b"ET".to_vec()].concat();
        },
        true,
    ),
    (
        "a mark that says a book, in a form",
        |m| {
            let text = format!("/P << /ActualText ({}) >> BDC ", "b".repeat(100_000));
            let form = m.raw.add_stream("/Subtype /Form", text.as_bytes());
            m.others = format!("/XObject << /X {form} 0 R >>");
            m.content = b"/X Do ".repeat(100_000);
        },
        false,
    ),
    (
        "marks in marks, and letters without a meaning",
        |m| {
            m.fonts = format!("/C {}", two_byte_font("", ""));
            let letters = b"0041".repeat(150_000);
            let show = [b"BT /C .01 Tf <".to_vec(), letters, b"> Tj ET".to_vec()].concat();
            m.content = [b"/P BMC ".repeat(150_000), show].concat();
        },
        true,
    ),
    (
        "groups with one long list of layers",
        |m| {
            let layers = m
                .raw
                .add(format!("[{}]", "<< /Type /OCG >> ".repeat(30_000)));
            for index in 0..5000 {
                m.others += &format!("/G{index} << /Type /OCMD /OCGs {layers} 0 R >> ");
                m.content
                    .extend(format!("/OC /G{index} BDC EMC ").into_bytes());
            }
            m.others = format!("/Properties << {} >>", m.others);
        },
        false,
    ),
    (
        "a path that cuts, in many operations",
        |m| {
            m.content = [b"0 0 m ".repeat(1_000_000), b"W n ".repeat(1_000_000)].concat();
        },
        true,
    ),
    (
        "letters everywhere",
        |m| {
            m.content = b"BT /F1 9 Tf 1 0 0 1 9 9 Tm (a) Tj 3 7 Td (b) Tj ET ".repeat(90_000);
        },
        true,
    ),
    (
        "more letters than a page has",
        |m| {
            m.content = [
                b"BT /F1 9 Tf (".to_vec(),
                b"a".repeat(30 << 20),
                b") Tj ET".to_vec(),
            ]
            .concat();
        },
        false,
    ),
];

/// Nodes one inside the other, each listing the next one twice.
fn doubled(levels: usize, last: &str) -> Vec<u8> {
    let mut raw = RawPdf::new();
    let mut next = raw.add(last);
    for _ in 0..levels {
        let kids = format!("<< /Type /Pages /Kids [{next} 0 R {next} 0 R] /Count 2 >>");
        next = raw.add(kids);
    }
    let root = raw.add(format!("<< /Type /Catalog /Pages {next} 0 R >>"));
    raw.finish(root)
}

fn page(more: &str) -> String {
    format!("<< /Type /Page /MediaBox [0 0 200 200] {more} >>")
}

type MakeFile = fn() -> Vec<u8>;

/// Page trees that ask for more than they are. They are opened, drawn, turned and repaired.
const TREES: [(&str, MakeFile); 6] = [
    ("too many pages", || doubled(40, &page(""))),
    ("many pages with a large dictionary", || {
        let entries: String = (0..9000).map(|key| format!("/K{key} 0 ")).collect();
        doubled(15, &page(&format!("/X << {entries} >>")))
    }),
    ("many pages with a long list", || {
        doubled(15, &page(&format!("/X [{}]", "0 ".repeat(45_000))))
    }),
    ("many nodes with nothing", || {
        let nulls = "null ".repeat(18_000);
        doubled(15, &format!("<< /Type /Pages /Kids [{nulls}] /Count 0 >>"))
    }),
    ("many pages in all", || doubled(15, &page(""))),
    ("a page many times under a tall tree", || {
        let mut raw = RawPdf::new();
        let root = raw.reserve();
        let mut parent = root;
        for _ in 0..2000 {
            parent = raw.add(format!("<< /Type /Pages /Parent {parent} 0 R >>"));
        }
        let page = raw.add(format!("<< /Type /Page /Parent {parent} 0 R >>"));
        let kids = format!("{page} 0 R ").repeat(30_000);
        raw.set(
            root,
            format!("<< /Type /Pages /Kids [{kids}] /Count 1 /MediaBox [0 0 200 200] >>"),
        );
        let catalog = raw.add(format!("<< /Type /Catalog /Pages {root} 0 R >>"));
        raw.finish(catalog)
    }),
];

/// Everything that a person can do with a document.
fn use_tree(index: usize) {
    let folder = tempfile::tempdir().unwrap();
    let input = InputFile::new(folder.path().join("a.pdf"));
    std::fs::write(&input.path, TREES[index].1()).unwrap();
    let mut slowest: f64 = 0.0;
    let mut time = |name: &str, does: &mut dyn FnMut() -> bool| {
        let start = Instant::now();
        let is_done = does();
        let seconds = start.elapsed().as_secs_f64();
        eprintln!("  {name}: {seconds:.2} s, {is_done}");
        slowest = slowest.max(seconds);
    };
    time("open", &mut || pdfapp_engine::inspect(&input).is_ok());
    let mut renderer = pdfapp_engine::Renderer::new();
    time("draw", &mut || renderer.render(&input, 0, 300).is_ok());
    for tool in [ToolId::Rotate, ToolId::Repair] {
        let request = RunRequest {
            tool,
            inputs: vec![input.clone()],
            options: Options::new().validated(tool.spec()).unwrap(),
            pages: None,
            temp_dir: folder.path().to_owned(),
            temp_prefix: tool.as_str().into(),
        };
        time(tool.as_str(), &mut || {
            pdfapp_engine::run(&request, &mut |_, _| {}).is_ok()
        });
    }
    println!("read {slowest} true");
}

fn make(index: usize) -> Vec<u8> {
    let mut made = Made::default();
    FILES[index].1(&mut made);
    made.finish()
}

/// What the other process does.
#[test]
fn read_one() {
    let Some(index) = std::env::var_os(FILE) else {
        return;
    };
    let index: usize = index.to_str().unwrap().parse().unwrap();
    if let Some(tree) = index.checked_sub(FILES.len()) {
        return use_tree(tree);
    }
    let pdf = QPdf::read_from_memory(make(index)).unwrap();
    let start = Instant::now();
    let page = ContentReader::new(&pdf).unwrap().page(0);
    let is_whole = page.is_ok_and(|page| {
        // The lines are found also in a part of a page.
        assert!(page.lines().len() <= page.letters.len());
        page.is_complete
    });
    println!("read {} {is_whole}", start.elapsed().as_secs_f64());
}

/// The most memory that a process of ours has taken, in megabytes. They run one after the other.
#[cfg(unix)]
fn most_memory() -> u64 {
    // SAFETY: the structure is only numbers, and lives until the end.
    let usage = unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_CHILDREN, &mut usage);
        usage
    };
    let unit = if cfg!(target_os = "macos") { 1 } else { 1024 };
    usage.ru_maxrss as u64 * unit / 1_000_000
}

#[cfg(not(unix))]
fn most_memory() -> u64 {
    0
}

#[test]
fn small_files_take_neither_minutes_nor_gigabytes() {
    if std::env::var_os(FILE).is_some() {
        return;
    }
    let mut wrong = Vec::new();
    let contents = (0..)
        .zip(FILES)
        .map(|(index, (name, _, is_whole))| (name, make(index).len(), is_whole));
    let trees = TREES.iter().map(|(name, make)| (*name, make().len(), true));
    for (index, (name, size, is_whole)) in contents.chain(trees).enumerate() {
        let size = size / 1000;
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "read_one", "--nocapture"])
            .env(FILE, index.to_string())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stdout).into_owned();
        let read = said.lines().find_map(|line| line.split("read ").nth(1));
        let mut read = read.unwrap_or("nothing").split(' ');
        let seconds: f64 = read.next().unwrap().parse().unwrap_or(f64::INFINITY);
        let was_whole = read.next() == Some("true");
        // It only grows: the first that is too much is the one.
        let memory = most_memory();
        println!("{name}: {size} kB, {seconds:.2} s, {memory} MB at most so far, {was_whole}");
        if seconds > SECONDS || memory > MEGABYTES || was_whole != is_whole {
            wrong.push(name);
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}
