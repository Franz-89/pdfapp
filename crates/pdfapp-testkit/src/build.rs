/// The objects of a PDF, written by hand. For documents that [`PdfBuilder`] cannot describe.
#[derive(Clone, Debug, Default)]
pub struct RawPdf {
    objects: Vec<Vec<u8>>,
    trailer: String,
}

impl RawPdf {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an object and returns its number: refer to it with `{number} 0 R`.
    pub fn add(&mut self, body: impl Into<Vec<u8>>) -> usize {
        self.objects.push(body.into());
        self.objects.len()
    }

    /// Takes a number for an object that will be [`set`](Self::set) later, for references in
    /// both directions.
    pub fn reserve(&mut self) -> usize {
        self.add("null")
    }

    pub fn set(&mut self, number: usize, body: impl Into<Vec<u8>>) {
        while self.objects.len() < number {
            self.reserve();
        }
        self.objects[number - 1] = body.into();
    }

    /// Adds a stream. `entries` are those of its dictionary, except `/Length`.
    pub fn add_stream(&mut self, entries: &str, data: &[u8]) -> usize {
        self.add(stream(entries, data))
    }

    /// Adds entries to the trailer, such as `/Info 5 0 R`.
    pub fn trailer(&mut self, entries: &str) {
        self.trailer.push(' ');
        self.trailer.push_str(entries);
    }

    /// The whole file. `root` is the number of the catalog.
    pub fn finish(&self, root: usize) -> Vec<u8> {
        // The second line has bytes over 127, so that programs see it is not a text.
        let mut out = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in self.objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n", index + 1).into_bytes());
            out.extend(body);
            out.extend(b"\nendobj\n");
        }
        let xref = out.len();
        let size = self.objects.len() + 1;
        out.extend(format!("xref\n0 {size}\n0000000000 65535 f \n").into_bytes());
        for offset in offsets {
            out.extend(format!("{offset:010} 00000 n \n").into_bytes());
        }
        let trailer = &self.trailer;
        out.extend(
            format!(
                "trailer\n<< /Size {size} /Root {root} 0 R{trailer} >>\nstartxref\n{xref}\n%%EOF\n"
            )
            .into_bytes(),
        );
        out
    }
}

fn stream(entries: &str, data: &[u8]) -> Vec<u8> {
    let mut body = format!("<< /Length {} {entries} >>\nstream\n", data.len()).into_bytes();
    body.extend(data);
    body.extend(b"\nendstream");
    body
}

/// A page with a text on it, which [`labels`](crate::labels) reads back.
#[derive(Clone, Debug)]
pub struct Page {
    label: String,
    size: Option<(u32, u32)>,
    entries: String,
    content: String,
}

impl Page {
    /// An A4 page. The label must be plain ASCII without parentheses.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            size: Some((595, 842)),
            entries: String::new(),
            content: String::new(),
        }
    }

    /// In points.
    pub fn size(mut self, width: u32, height: u32) -> Self {
        self.size = Some((width, height));
        self
    }

    /// Without its own size: it must come from [`PdfBuilder::inherited`].
    pub fn no_size(mut self) -> Self {
        self.size = None;
        self
    }

    pub fn rotate(self, degrees: i32) -> Self {
        self.entry(&format!("/Rotate {degrees}"))
    }

    /// Adds entries to the page dictionary. An entry `/Resources` is added to the font.
    pub fn entry(mut self, entries: &str) -> Self {
        self.entries.push(' ');
        self.entries.push_str(entries);
        self
    }

    /// Adds operators to the content, after the label.
    pub fn draw(mut self, operators: &str) -> Self {
        self.content.push_str(operators);
        self.content.push('\n');
        self
    }
}

/// A PDF described page by page.
///
/// Object numbers are fixed, for the entries that need references: the catalog is 1, the page
/// tree 2, the font 3. Page `n`, from 0, is [`PdfBuilder::page_number`]; objects added with
/// [`PdfBuilder::object`] tell their number.
#[derive(Clone, Debug)]
pub struct PdfBuilder {
    pages: Vec<Page>,
    catalog: String,
    inherited: String,
    trailer: String,
    /// After the pages, in the order in which they were added.
    extra: Vec<Vec<u8>>,
}

impl Default for PdfBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl PdfBuilder {
    pub fn new() -> Self {
        Self {
            pages: Vec::new(),
            catalog: String::new(),
            inherited: String::new(),
            trailer: String::new(),
            extra: Vec::new(),
        }
    }

    pub fn page(mut self, page: Page) -> Self {
        self.pages.push(page);
        self
    }

    /// Adds pages labelled "1", "2" and so on.
    pub fn numbered(mut self, count: u32) -> Self {
        self.pages
            .extend((1..=count).map(|n| Page::new(n.to_string())));
        self
    }

    /// Adds entries to the catalog, such as `/Outlines 4 0 R`.
    pub fn catalog(mut self, entries: &str) -> Self {
        self.catalog.push(' ');
        self.catalog.push_str(entries);
        self
    }

    /// Adds entries to the root of the page tree: the pages inherit them.
    pub fn inherited(mut self, entries: &str) -> Self {
        self.inherited.push(' ');
        self.inherited.push_str(entries);
        self
    }

    /// Adds entries to the trailer.
    pub fn trailer(mut self, entries: &str) -> Self {
        self.trailer.push(' ');
        self.trailer.push_str(entries);
        self
    }

    /// Adds an object and returns its number.
    pub fn object(&mut self, body: impl Into<Vec<u8>>) -> usize {
        self.extra.push(body.into());
        Self::extra_number(self.extra.len() - 1)
    }

    /// Adds a stream and returns its number. `entries` do not include `/Length`.
    pub fn stream(&mut self, entries: &str, data: &[u8]) -> usize {
        self.object(stream(entries, data))
    }

    /// The object number of a page, from 0. The page may not exist yet.
    pub fn page_number(index: usize) -> usize {
        // Pages and their contents take the odd numbers, the other objects the even ones: so
        // each number is known before knowing how many there will be.
        5 + index * 4
    }

    fn extra_number(index: usize) -> usize {
        4 + index * 2
    }

    pub fn build(self) -> Vec<u8> {
        let mut raw = RawPdf::new();
        let kids: Vec<String> = (0..self.pages.len())
            .map(|index| format!("{} 0 R", Self::page_number(index)))
            .collect();
        raw.add(format!("<< /Type /Catalog /Pages 2 0 R{} >>", self.catalog));
        raw.add(format!(
            "<< /Type /Pages /Count {} /Kids [{}]{} >>",
            kids.len(),
            kids.join(" "),
            self.inherited
        ));
        raw.add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
        for (index, body) in self.extra.into_iter().enumerate() {
            raw.set(Self::extra_number(index), body);
        }
        for (index, page) in self.pages.into_iter().enumerate() {
            let number = Self::page_number(index);
            let content = format!(
                "BT /F1 48 Tf 40 40 Td ({}) Tj ET\n{}",
                page.label, page.content
            );
            raw.set(number + 2, stream("", content.as_bytes()));
            let size = page
                .size
                .map(|(width, height)| format!(" /MediaBox [0 0 {width} {height}]"))
                .unwrap_or_default();
            let font = "/Font << /F1 3 0 R >>";
            let entries = if page.entries.contains("/Resources <<") {
                page.entries
                    .replace("/Resources <<", &format!("/Resources << {font}"))
            } else {
                format!("{} /Resources << {font} >>", page.entries)
            };
            raw.set(
                number,
                format!(
                    "<< /Type /Page /Parent 2 0 R /Contents {} 0 R{size}{entries} >>",
                    number + 2
                ),
            );
        }
        raw.trailer(&self.trailer);
        raw.finish(1)
    }
}

/// A PDF with this many A4 pages, labelled "1", "2" and so on.
pub fn numbered(pages: u32) -> Vec<u8> {
    PdfBuilder::new().numbered(pages).build()
}

/// So many empty pages; drawing the second never ends, because its pattern repeats a million times a
/// million times. What a page is like can be mended when a file is opened, but not this.
pub fn with_endless_page(count: usize) -> Vec<u8> {
    let mut pdf = RawPdf::new();
    let catalog = pdf.reserve();
    let pages = pdf.reserve();
    let size = "[0 0 1200 1200]";
    let pattern = pdf.add_stream(
        &format!(
            "/PatternType 1 /PaintType 1 /TilingType 1 /BBox {size} \
             /XStep 0.001 /YStep 0.001 /Resources << >>"
        ),
        b"q 1100 1100 100 100 re f Q",
    );
    let empty = pdf.add_stream("", b"");
    let tiled = pdf.add_stream("", b"q /Pattern cs /P1 scn 0 0 1200 1200 re f Q");
    let mut kids = String::new();
    for place in 1..=count {
        let content = if place == 2 { tiled } else { empty };
        let page = pdf.add(format!(
            "<< /Type /Page /Parent {pages} 0 R /MediaBox {size} /Contents {content} 0 R \
             /Resources << /Pattern << /P1 {pattern} 0 R >> >> >>"
        ));
        kids += &format!("{page} 0 R ");
    }
    pdf.set(
        pages,
        format!("<< /Type /Pages /Kids [{kids}] /Count {count} >>"),
    );
    pdf.set(catalog, format!("<< /Type /Catalog /Pages {pages} 0 R >>"));
    pdf.finish(catalog)
}
