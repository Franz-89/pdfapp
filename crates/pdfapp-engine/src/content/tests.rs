//! Small documents, whose letters must also be where PDFium says.

use std::time::{Duration, Instant};

use pdfapp_core::{ErrorCode, InputFile};
use pdfapp_page::Point;
use pdfapp_testkit::RawPdf;
use pdfium_render::prelude::PdfDocument;
use qpdf::QPdf;

use super::*;
use crate::{open, render};

pub const HELVETICA: &str = "/F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>";

/// A page of 400 by 600 with this content. `fonts` are the entries of `/Font`, `others` those of
/// the resources. More objects can be added to `raw` before.
pub fn document(mut raw: RawPdf, fonts: &str, others: &str, content: &[u8]) -> Vec<u8> {
    let content = raw.add_stream("", content);
    let tree = raw.reserve();
    let page = raw.add(format!(
        "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 400 600] /Contents {content} 0 R \
         /Resources << /Font << {fonts} >> {others} >> >>"
    ));
    raw.set(
        tree,
        format!("<< /Type /Pages /Count 1 /Kids [{page} 0 R] >>"),
    );
    let layers = "/OCProperties << /OCGs [1 0 R] /D << /OFF [1 0 R] >> >>";
    let root = raw.add(format!("<< /Type /Catalog /Pages {tree} 0 R {layers} >>"));
    raw.finish(root)
}

pub fn read(pdf: &[u8]) -> PageContent {
    let pdf = QPdf::read_from_memory(pdf).unwrap();
    ContentReader::new(&pdf).unwrap().page(0).unwrap()
}

/// A page with only Helvetica.
pub fn plain(content: &str) -> PageContent {
    read(&document(RawPdf::new(), HELVETICA, "", content.as_bytes()))
}

fn text(page: &PageContent) -> String {
    let characters = page.letters.iter().map(|one| one.characters.as_deref());
    characters.map(|one| one.unwrap_or("?")).collect()
}

fn starts(page: &PageContent) -> Vec<(f64, f64)> {
    let round = |x: f64| (x * 100.0).round() / 100.0;
    let letters = page.letters.iter();
    letters
        .map(|one| (round(one.start.x), round(one.start.y)))
        .collect()
}

/// The letters as PDFium finds them, without spaces.
fn by_pdfium(pdf: &[u8]) -> Vec<(char, Point)> {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.pdf");
    std::fs::write(&path, pdf).unwrap();
    let library = render::library().unwrap();
    let document: PdfDocument = open::pdfium(library, &InputFile::new(path)).unwrap();
    let page = document.pages().get(0).unwrap();
    let text = page.text().unwrap();
    let chars = text.chars();
    let real = chars.iter().filter(|one| !one.is_generated().unwrap());
    let letters = real.map(|one| {
        let (x, y) = one.origin().unwrap();
        let c = one.unicode_char().unwrap_or('?');
        (c, Point::new(x.value.into(), y.value.into()))
    });
    letters.filter(|(c, _)| !c.is_whitespace()).collect()
}

/// Every letter that PDFium finds is among ours, and the other way round.
fn agree(pdf: &[u8]) -> PageContent {
    let page = read(pdf);
    let mut ours: Vec<(char, Point)> = Vec::new();
    for letter in &page.letters {
        let characters = letter.characters.as_deref().unwrap_or("?").chars();
        let characters = characters.filter(|c| !c.is_whitespace());
        ours.extend(characters.map(|c| (c, letter.start)));
    }
    for (c, place) in by_pdfium(pdf) {
        let near = |(mine, start): &(char, Point)| {
            *mine == c && (start.x - place.x).hypot(start.y - place.y) < 0.02
        };
        let index = ours.iter().position(near);
        ours.remove(index.unwrap_or_else(|| panic!("{c} at {place:?} is not in {ours:?}")));
    }
    assert_eq!(ours, [], "PDFium does not have them");
    page
}

#[test]
fn letters_are_where_the_operators_put_them() {
    let content = "q .5 0 0 .5 10 20 cm BT /F1 20 Tf 100 200 Td (AB) Tj 14 TL T* (C) Tj \
                   0 -30 TD (D) Tj (E) ' 3 1 (F G) \" ET Q \
                   BT /F1 10 Tf 0 Tw 0 Tc 1 0 .2 1 50 60 Tm [(H) -500 (I) 1e2 200 (J)] TJ ET \
                   BT 2 Tc 50 Tz 4 Ts 100 300 Td (KL) Tj [-1000] TJ (M) Tj ET \
                   BT 0 1 -1 0 300 300 Tm 100 Tz 0 Ts 0 Tc (NO) Tj ET";
    let pdf = document(RawPdf::new(), HELVETICA, "", content.as_bytes());
    let page = agree(&pdf);
    assert_eq!(text(&page), "ABCDEF GHIJKLMNO");
    let place = starts(&page);
    // Helvetica: A 667, B 667, H 722, I 278, K 667.
    assert_eq!(place[0], (60.0, 120.0));
    assert_eq!(place[1], (60.0 + 0.667 * 10.0, 120.0));
    assert_eq!(place[2], (60.0, 113.0));
    assert_eq!(place[3], (60.0, 98.0));
    assert_eq!(place[4], (60.0, 83.0));
    let (f, space, g) = (place[5], place[6], place[7]);
    assert_eq!(f, (60.0, 68.0));
    // With the space of each letter, and of the words after a space.
    assert_eq!(space.0, 60.0 + (0.611 * 20.0 + 1.0) / 2.0);
    assert!((g.0 - space.0 - (0.278 * 20.0 + 1.0 + 3.0) / 2.0).abs() < 0.011);
    assert_eq!(place[8], (50.0, 60.0));
    assert_eq!(place[9], (50.0 + 7.22 + 5.0, 60.0));
    // What is not a number for PDFium changes nothing.
    assert_eq!(place[10], (50.0 + 7.22 + 5.0 + 2.78 - 2.0, 60.0));
    assert_eq!(place[11], (100.0, 304.0));
    assert_eq!(place[12].0, 104.34);
    assert_eq!(place[14], (300.0, 300.0));
    assert_eq!(place[15], (300.0, 307.22));

    let show = &page.shows[page.letters[10].show as usize];
    assert_eq!(page.letters[10].element, 5);
    assert_eq!(
        page.stream(show.at).operator(page.operation(show.at)),
        b"TJ"
    );
    assert_eq!((page.shows[0].size(), show.size().round()), (10.0, 10.0));
}

#[test]
fn a_saved_state_comes_back() {
    // Nothing was saved: nothing comes back.
    assert_eq!(plain("BT /F1 9 Tf Q (a) Tj ET").shows[0].state.size, 9.0);
    let page = plain(
        " q 1 0 0 rg 0 0 10 10 re W n BT /F1 9 Tf (a) Tj ET q 0 1 0 RG 5 5 90 90 re W n \
         BT (b) Tj ET Q BT (c) Tj ET Q Q BT /F1 5 Tf (d) Tj ET",
    );
    let states: Vec<&State> = page.shows.iter().map(|show| &show.state).collect();
    let sides = |state: &State| state.clip.map(|r| [r.left, r.top, r.right, r.bottom]);
    assert_eq!(sides(states[0]), Some([0.0, 0.0, 10.0, 10.0]));
    assert_eq!(sides(states[1]), Some([5.0, 5.0, 10.0, 10.0]));
    assert_eq!(sides(states[2]), Some([0.0, 0.0, 10.0, 10.0]));
    assert_eq!(sides(states[3]), None);
    let red = Some(Color::Rgb([1.0, 0.0, 0.0]));
    assert_eq!((states[1].fill.color, states[2].size), (red, 9.0));
    let green = Some(Color::Rgb([0.0, 1.0, 0.0]));
    assert_eq!(states[1].stroke.color, green);
    assert_eq!(states[2].stroke.color, Some(Color::Gray(0.0)));
    assert_eq!(states[3].fill, Paint::default());
}

#[test]
fn colors_are_as_they_are_written() {
    let mut raw = RawPdf::new();
    raw.add("null");
    let profile = raw.add_stream("/N 3", b"");
    let others = format!(
        "/ColorSpace << /P [/ICCBased {profile} 0 R] /S [/Separation /X /DeviceCMYK 9 0 R] >> \
         /ExtGState << /A << /ca .5 /BM [/Multiply] /SMask << /S /Alpha >> /Font [<< /Type /Font /Subtype /Type1 /BaseFont /Courier >> 7] \
         >> >>"
    );
    let content =
        b"BT /F1 9 Tf .1 .2 .3 .4 k (a) Tj /P cs (b) Tj .5 .6 .7 sc (c) Tj /S cs 1 scn (d) Tj \
                    .5 g /A gs (e) Tj ET";
    let page = read(&document(raw, HELVETICA, &others, content));
    let colors: Vec<_> = page.shows.iter().map(|one| one.state.fill.color).collect();
    let expected = [
        Some(Color::Cmyk([0.1, 0.2, 0.3, 0.4])),
        Some(Color::Rgb([0.0; 3])),
        Some(Color::Rgb([0.5, 0.6, 0.7])),
        None,
        Some(Color::Gray(0.5)),
    ];
    assert_eq!(colors, expected);
    let (at, space) = page.shows[2].state.fill.space.unwrap();
    assert_eq!(page.stream(at).operator(page.operation(at)), b"cs");
    assert_eq!(space, Space::Rgb);
    let last = &page.shows[4];
    assert_eq!((last.state.fill_alpha, last.state.size), (0.5, 7.0));
    assert!(last.state.is_blended && last.state.is_masked);
    assert!(!page.shows[3].state.is_blended && !page.shows[3].state.is_masked);
    assert_eq!(page.letters[4].width, 0.6);
}

#[test]
fn forms_are_read_each_time_they_are_drawn() {
    let mut raw = RawPdf::new();
    raw.add("null");
    // The inner one has no resources: it uses those around it.
    let inner = raw.add_stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 50 50]",
        b"BT /F1 10 Tf 5 5 Td (in) Tj ET",
    );
    let outer = raw.add_stream(
        &format!(
            "/Type /XObject /Subtype /Form /BBox [0 0 100 100] /Matrix [2 0 0 2 0 0] \
             /Resources << /XObject << /X {inner} 0 R >> /Font << {HELVETICA} >> >>"
        ),
        b"q 1 0 0 1 10 0 cm /X Do Q /X Do EMC",
    );
    let others = format!("/XObject << /X {outer} 0 R >>");
    let content = b"/A BMC /X Do 1 0 0 1 0 300 cm /X Do BT /F1 8 Tf (out) Tj ET EMC";
    let page = agree(&document(raw, HELVETICA, &others, content));
    assert_eq!(text(&page), "ininininout");
    let place = starts(&page);
    assert_eq!((place[0], place[2]), ((30.0, 10.0), (10.0, 10.0)));
    assert_eq!(place[4], (30.0, 310.0));
    assert_eq!((page.streams.len(), page.runs.len()), (3, 7));
    assert_eq!((page.times_drawn(1), page.times_drawn(2)), (2, 4));
    assert_eq!(page.streams[2].object, Some((inner as u32, 0)));
    let run = |show: usize| page.runs[page.shows[show].at.run as usize];
    assert_eq!(run(0).stream, run(3).stream);
    let by = run(3).drawn_by.unwrap();
    assert_eq!(page.runs[by.run as usize].stream, 1);
    // What the form closes too much is still open around it.
    assert_eq!(page.shows[4].mark, Some(0));
    let clip = page.shows[0].state.clip.unwrap();
    assert_eq!([clip.left, clip.right, clip.bottom], [20.0, 120.0, 100.0]);
}

#[test]
fn a_form_uses_what_is_around_it() {
    let mut raw = RawPdf::new();
    raw.add("null");
    // Its resources do not have the font: PDFium takes that of the page.
    let form = raw.add_stream(
        "/Subtype /Form /BBox [0 0 99 99] /Resources << /Font << >> >>",
        b"EMC BT /F1 10 Tf (a) Tj ET /B BMC EMC EMC BT (b) Tj ET",
    );
    let others = format!("/XObject << /X {form} 0 R >>");
    let content = b"/A BMC /X Do EMC BT /F1 9 Tf (c) Tj ET";
    let page = read(&document(raw, HELVETICA, &others, content));
    assert_eq!(page.fonts.len(), 1);
    let marks: Vec<Option<u32>> = page.shows.iter().map(|show| show.mark).collect();
    assert_eq!(marks, [Some(0), Some(0), None]);
}

#[test]
fn images_and_texts_are_in_the_order_of_painting() {
    let mut raw = RawPdf::new();
    raw.add("null");
    let image = raw.add_stream(
        "/Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 \
         /ColorSpace /DeviceGray",
        b"x",
    );
    let others = format!("/XObject << /I {image} 0 R >>");
    let content = b"BT /F1 8 Tf (a) Tj ET q 100 0 0 50 20 30 cm /I Do Q /No Do \
                    q 0 10 -10 0 50 50 cm BI /Width 2 /H 1 /IM true ID ( EI Q BT (b) Tj ET";
    let page = read(&document(raw, HELVETICA, &others, content));
    let expected = [
        Painted::Show(0),
        Painted::Image(0),
        Painted::Image(1),
        Painted::Show(1),
    ];
    assert_eq!(page.painted, expected);
    let [first, second] = &page.images[..] else {
        panic!("{:?}", page.images)
    };
    assert_eq!(
        (first.object, second.object),
        (Some((image as u32, 0)), None)
    );
    // As it is seen, from the top.
    let corners = |image: &Image| image.quad(page.to_view).0.map(|p| (p.x, p.y));
    let expected = [(20.0, 520.0), (120.0, 520.0), (120.0, 570.0), (20.0, 570.0)];
    assert_eq!(corners(first), expected);
    assert_eq!(corners(second)[0], (40.0, 550.0));
    assert_eq!((first.pixels, second.pixels), ((1, 1), (2, 1)));
    assert_eq!((first.is_stencil, second.is_stencil), (false, true));
    let inline = &page.streams[0].bytes[page.operation(second.at).range()];
    assert!(inline.starts_with(b"BI /W") && inline.ends_with(b"( EI"));
}

#[test]
fn blending_and_masks_can_end() {
    let others = "/ExtGState << /A << /BM /Darken /SMask << /S /Alpha >> >> \
                  /B << /BM /Normal /SMask /None >> >>";
    let content = b"BT /F1 9 Tf /A gs (a) Tj /B gs (b) Tj ET";
    let page = read(&document(RawPdf::new(), HELVETICA, others, content));
    let states = page.shows.iter().map(|show| &show.state);
    let mixed: Vec<_> = states.map(|one| (one.is_blended, one.is_masked)).collect();
    assert_eq!(mixed, [(true, true), (false, false)]);
}

#[test]
fn an_image_can_be_partly_seen() {
    let mut raw = RawPdf::new();
    raw.add("null");
    let image = raw.add_stream("/Subtype /Image /Width 9 /Height 9", b"x");
    let others = format!("/XObject << /I {image} 0 R >>");
    let content =
        b"q 100 0 0 100 -50 0 cm /I Do Q q 0 0 30 40 re W n 0 100 -100 0 100 0 cm /I Do Q \
                    q 99 0 0 99 900 0 cm /I Do Q 400 0 0 600 0 0 cm /I Do";
    let page = read(&document(raw, HELVETICA, &others, content));
    let seen = |index: usize| {
        let seen = page.images[index].seen(&page)?;
        Some([seen.left, seen.top, seen.right, seen.bottom])
    };
    assert_eq!(seen(0), Some([0.0, 500.0, 50.0, 600.0]));
    assert_eq!(seen(1), Some([0.0, 560.0, 30.0, 600.0]));
    assert_eq!(seen(2), None);
    assert_eq!(page.images[3].share_of_page(&page), 1.0);
    assert_eq!(page.images[1].share_of_page(&page), 0.005);
    let block = |index: usize| {
        let at = page.images[index].at;
        page.stream(at).blocks().around(at.operation)
    };
    assert_eq!(
        (block(0), block(1), block(3)),
        (Some(0..=3), Some(4..=10), None)
    );
}

/// Its length is computed, or the page would go on inside its bytes.
#[test]
fn the_bytes_of_an_image_can_look_like_its_end() {
    let content = "q BI /W 9 /H 1 /BPC 8 /CS /G ID a EI Q q EI Q BT /F1 9 Tf (a) Tj ET";
    let page = plain(content);
    let operators: Vec<&[u8]> = page.streams[0]
        .operations
        .iter()
        .map(|&one| page.streams[0].operator(one))
        .collect();
    assert_eq!(
        operators,
        [b"q".as_slice(), b"BI", b"Q", b"BT", b"Tf", b"Tj", b"ET"]
    );
}

#[test]
fn letters_with_their_own_colors_are_told() {
    let has = |drawing: &[u8]| {
        let mut raw = RawPdf::new();
        raw.add("null");
        let drawing = raw.add_stream("", drawing);
        let fonts = format!(
            "/F3 << /Type /Font /Subtype /Type3 /FontBBox [0 0 1 1] /FontMatrix [1 0 0 1 0 0] \
             /FirstChar 97 /LastChar 97 /Widths [1] /CharProcs << /a {drawing} 0 R >> \
             /Encoding << /Differences [97 /a] >> >>"
        );
        let page = read(&document(raw, &fonts, "", b"BT /F3 9 Tf (a) Tj ET"));
        page.fonts[0].has_own_colors
    };
    assert!(has(b"1 0 d0 1 0 0 rg 0 0 1 1 re f"));
    assert!(!has(b"1 0 d0 0 0 1 1 re f"));
    assert!(!has(b"1 0 0 0 1 1 d1 1 0 0 rg 0 0 1 1 re f"));
}

#[test]
fn marks_say_what_is_hidden_and_what_letters_mean() {
    let mut raw = RawPdf::new();
    let layer = raw.add("<< /Type /OCG /Name (Hidden) >>");
    let others = format!(
        "/Properties << /L {layer} 0 R /M << /Type /OCMD /OCGs [{layer} 0 R] /P /AllOff >> \
         /T << /ActualText <FEFF00E9> >> >>"
    );
    let content =
        b"BT /F1 9 Tf /OC /L BDC (a) Tj /S <</ActualText(x\\351)/MCID 1>> BDC (b) Tj EMC EMC \
                    (c) Tj /OC /M BDC (d) Tj EMC /Span /T BDC (e) Tj EMC EMC /X /L BDC (f) Tj ET";
    let page = read(&document(raw, HELVETICA, &others, content));
    let hidden: Vec<bool> = page.shows.iter().map(|show| show.is_hidden).collect();
    assert_eq!(hidden, [true, true, false, false, false, false]);
    let said = |show: usize| {
        let mark = page.shows[show].mark?;
        page.marks[mark as usize].actual_text.as_deref()
    };
    assert_eq!((said(0), said(1), said(4)), (None, Some("xé"), Some("é")));
    assert_eq!(page.shows[2].mark, None);
    assert_eq!(page.marks[1].parent, Some(0));
}

/// The entries of a font with codes of two bytes.
pub fn composite(raw: &mut RawPdf, encoding: &str, inner: &str, map: &str) -> String {
    let map = raw.add_stream("", map.as_bytes());
    format!(
        "/F2 << /Type /Font /Subtype /Type0 /BaseFont /X /Encoding {encoding} /ToUnicode {map} 0 R \
         /DescendantFonts [<< /Type /Font /Subtype /CIDFontType2 /BaseFont /X \
         /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> {inner} >>] >>"
    )
}

#[test]
fn simple_fonts_say_widths_and_characters() {
    let mut raw = RawPdf::new();
    let map = raw.add_stream(
        "",
        b"1 begincodespacerange <00> <ff> endcodespacerange \
          2 beginbfchar <43> <00660069> <44> <0000> endbfchar",
    );
    let fonts = format!(
        "/F1 << /Type /Font /Subtype /Type1 /BaseFont /Whatever /FirstChar 65 /LastChar 69 \
         /Widths [500 600.5 700 800 900] /ToUnicode {map} 0 R /FontDescriptor << /Type \
         /FontDescriptor /FontName /Whatever /Flags 32 /MissingWidth 250 >> \
         /Encoding << /Differences [66 /eacute /x 69 /uni0416 /.notdef /a12 /fl /f_i] >> >> \
         /F2 << /Type /Font /Subtype /Type1 /BaseFont /Symbol >> \
         /F3 << /Type /Font /Subtype /Type3 /FontBBox [0 0 10 10] /FontMatrix [.1 0 0 .1 0 0] \
         /FirstChar 97 /LastChar 97 /Widths [7] /CharProcs << >> /Encoding << /Differences \
         [97 /A] >> >>"
    );
    let content =
        b"BT /F1 10 Tf (ABCDEFGHI) Tj /F2 10 Tf (a) Tj /F3 10 Tf (ab) Tj /F9 10 Tf (z) Tj ET";
    let page = read(&document(raw, &fonts, "", content));
    let expected = [
        (Some("A"), 0.5),
        (Some("é"), 0.6005),
        (Some("fi"), 0.7),
        // The map says nothing, the encoding was not changed.
        (Some("D"), 0.8),
        (Some("Ж"), 0.9),
        (None, 0.25),
        (None, 0.25),
        (Some("fl"), 0.25),
        (Some("fi"), 0.25),
        (Some("α"), 0.631),
        (Some("A"), 0.7),
        (None, 0.0),
        (Some("z"), 0.5),
    ];
    let found = page.letters.iter();
    let found: Vec<_> = found
        .map(|one| (one.characters.as_deref(), (one.width * 1e6).round() / 1e6))
        .collect();
    assert_eq!(found, expected);
    let known: Vec<bool> = page.fonts.iter().map(|font| font.is_known).collect();
    assert_eq!(known, [true, true, true, false]);
    assert_eq!(page.fonts[2].kind, font::Kind::Drawn);
}

#[test]
fn composite_fonts_have_codes_of_any_length() {
    let mut raw = RawPdf::new();
    let two = "1 begincodespacerange <0000> <ffff> endcodespacerange";
    let fonts = composite(
        &mut raw,
        "/Identity-H",
        "/DW 900 /W [1 [500 600] 5 7 700]",
        &format!("{two} 1 beginbfrange <0001> <0009> <0041> endbfrange"),
    );
    let content = b"BT /F2 10 Tf 2 Tw <00010002000700200009000a> Tj ET";
    let pdf = document(raw, &fonts, "", content);
    let page = read(&pdf);
    assert_eq!(text(&page), "ABG?I?");
    let x: Vec<f64> = starts(&page).iter().map(|place| place.0).collect();
    // The space between words is only for codes of one byte.
    assert_eq!(x, [0.0, 5.0, 11.0, 18.0, 27.0, 36.0]);

    let mut raw = RawPdf::new();
    let codes = raw.add_stream(
        "/Type /CMap /CMapName /Own",
        b"2 begincodespacerange <00> <7f> <8000> <ffff> endcodespacerange \
          1 begincidrange <41> <42> 3 endcidrange 1 begincidchar <8001> 9 endcidchar",
    );
    let fonts = composite(
        &mut raw,
        &format!("{codes} 0 R"),
        "/W [3 [300 400] 9 [990]]",
        "1 beginbfchar <8001> <4e00> endbfchar",
    );
    let page = read(&document(
        raw,
        &fonts,
        "",
        b"BT /F2 10 Tf 1 Tw (A\x80\x01B ) Tj ET",
    ));
    let codes: Vec<(u32, u8)> = page
        .letters
        .iter()
        .map(|one| (one.code.value, one.code.length))
        .collect();
    assert_eq!(codes, [(0x41, 1), (0x8001, 2), (0x42, 1), (0x20, 1)]);
    let offsets: Vec<u32> = page.letters.iter().map(|one| one.offset).collect();
    assert_eq!(offsets, [0, 1, 3, 4]);
    assert_eq!(starts(&page)[2], (12.9, 0.0));
    assert_eq!(page.letters[3].advance, 11.0);
    assert_eq!(page.letters[1].characters.as_deref(), Some("一"));
}

#[test]
fn vertical_writing_goes_down() {
    let mut raw = RawPdf::new();
    let two = "1 begincodespacerange <0000> <ffff> endcodespacerange";
    let fonts = composite(
        &mut raw,
        "/Identity-V",
        "/DW2 [800 -900] /W2 [2 [-500 250 700]]",
        &format!("{two} 1 beginbfrange <0001> <0009> <4e00> endbfrange"),
    );
    let content = b"BT /F2 10 Tf 1 Tc 100 500 Td [<0001> 100 <0002>] TJ <0003> Tj ET";
    let page = read(&document(raw, &fonts, "", content));
    assert!(page.fonts[0].is_vertical && page.fonts[0].is_known);
    let y: Vec<f64> = page.letters.iter().map(|one| one.start.y).collect();
    // Down by 9 less the space of a letter and by a tenth, then by 5 less the space.
    assert_eq!(y, [500.0, 491.0, 487.0]);
    assert_eq!(page.letters[0].start.x, 100.0);
}

#[test]
fn codes_that_are_not_read_are_told() {
    let mut raw = RawPdf::new();
    let fonts = composite(&mut raw, "/90ms-RKSJ-V", "", "");
    let page = read(&document(raw, &fonts, "", b"BT /F2 10 Tf (abcd) Tj ET"));
    let font = &page.fonts[0];
    assert!(!font.is_known && font.is_vertical && !font.is_embedded);
    assert_eq!(page.letters.len(), 2);
}

/// Reads it in a time that a person would not notice, however hostile.
fn soon(pdf: &[u8]) -> Result<PageContent, ErrorCode> {
    let start = Instant::now();
    let pdf = QPdf::read_from_memory(pdf).unwrap();
    let page = ContentReader::new(&pdf).unwrap().page(0);
    let limit = Duration::from_secs(if cfg!(debug_assertions) { 40 } else { 4 });
    assert!(start.elapsed() < limit, "{:?}", start.elapsed());
    page.map_err(|error| error.code)
}

#[test]
fn a_form_that_draws_itself_ends() {
    let mut raw = RawPdf::new();
    let (a, b) = (raw.reserve(), raw.reserve());
    let form = |other: usize| {
        let entries = format!(
            "/Subtype /Form /BBox [0 0 9 9] /Resources << /XObject << /X {other} 0 R >> >>"
        );
        let content = "/X Do /X Do";
        let length = content.len();
        format!("<< /Length {length} {entries} >>\nstream\n{content}\nendstream")
    };
    raw.set(a, form(b));
    raw.set(b, form(a));
    let others = format!("/XObject << /X {a} 0 R >>");
    let page = soon(&document(raw, HELVETICA, &others, b"/X Do")).unwrap();
    assert!(page.is_complete);
    assert_eq!(page.runs.len(), 4);
}

#[test]
fn forms_that_multiply_are_given_up() {
    let mut raw = RawPdf::new();
    let mut last = raw.add_stream("/Subtype /Form", b"0 0 m");
    for _ in 0..10 {
        last = raw.add_stream(
            &format!("/Subtype /Form /Resources << /XObject << /X {last} 0 R >> >>"),
            &b"/X Do ".repeat(50),
        );
    }
    let others = format!("/XObject << /X {last} 0 R >>");
    let page = soon(&document(
        raw,
        HELVETICA,
        &others,
        b"BT /F1 9 Tf (a) Tj ET /X Do",
    ))
    .unwrap();
    assert!(!page.is_complete);
    assert_eq!(text(&page), "a");
}

#[test]
fn what_is_too_much_is_given_up() {
    let endless = [
        b"q ".repeat(3_000_000),
        b"/A BMC ".repeat(1_000_000),
        [
            b"BT /F1 1 Tf (".to_vec(),
            b"a".repeat(1_000_000),
            b") Tj".to_vec(),
        ]
        .concat(),
        b"BI /W 1 /H 1 /BPC 8 /CS /G ID x EI ".repeat(100_000),
    ];
    for (index, content) in endless.iter().enumerate() {
        let page = soon(&document(RawPdf::new(), HELVETICA, "", content)).unwrap();
        assert!(!page.is_complete, "{index}");
    }
    let long = b"[<< /A (x) ".repeat(500_000);
    assert!(soon(&document(RawPdf::new(), HELVETICA, "", &long)).is_ok());
}

#[test]
fn a_content_that_grows_without_end_is_refused() {
    use std::io::Write;
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    for _ in 0..300 {
        packed.write_all(&[b' '; 1 << 20]).unwrap();
    }
    let packed = packed.finish().unwrap();
    let mut raw = RawPdf::new();
    let content = raw.add_stream("/Filter /FlateDecode", &packed);
    let page = raw.add(format!(
        "<< /Type /Page /Parent 3 0 R /MediaBox [0 0 9 9] /Contents {content} 0 R >>"
    ));
    let tree = raw.add(format!("<< /Type /Pages /Count 1 /Kids [{page} 0 R] >>"));
    let root = raw.add(format!("<< /Type /Catalog /Pages {tree} 0 R >>"));
    let refused = soon(&raw.finish(root)).err();
    assert_eq!(refused, Some(ErrorCode::PageNotEditable));
}

#[test]
fn numbers_out_of_every_page_do_no_harm() {
    let huge = "9".repeat(400);
    let page = plain(&format!(
        "BT /F1 {huge} Tf (ab) Tj ET BT /F1 9 Tf {huge} -{huge} Td (c) Tj ET \
         q {huge} {huge} {huge} {huge} 0 0 cm {huge} 0 0 1 0 0 cm BT (d) Tj ET BI /W 1 ID x EI Q \
         BT 0 0 0 0 0 0 Tm (e) Tj ET BT (f) Tj ET {huge} 0 {huge} {huge} re W n BT (g) Tj ET"
    ));
    assert!(page.is_complete);
    assert!(text(&page).ends_with("efg"), "{}", text(&page));
    assert!(page.letters.iter().all(|one| one.end.is_finite()));
}

/// Numbers that look random and are always the same.
struct Dice(u64);

impl Dice {
    fn next(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }
}

/// A page with something of everything.
fn everything() -> Vec<u8> {
    let mut raw = RawPdf::new();
    let layer = raw.add("<< /Type /OCG /Name (Hidden) >>");
    let two = "1 begincodespacerange <0000> <ffff> endcodespacerange";
    let fonts = composite(
        &mut raw,
        "/Identity-V",
        "/DW 900 /W [1 [500 600] 5 7 700] /W2 [2 [-500 250 700]]",
        &format!("{two} 1 beginbfrange <0001> <0009> <0041> endbfrange"),
    );
    let form = raw.add_stream(
        &format!("/Subtype /Form /BBox [0 0 9 9] /Resources << /Font << {HELVETICA} >> >>"),
        b"BT /F1 3 Tf (form) ' ET",
    );
    let others = format!(
        "/XObject << /X {form} 0 R >> /Properties << /L {layer} 0 R >> \
         /ExtGState << /A << /ca .5 >> >> /ColorSpace << /P [/ICCBased {form} 0 R] >>"
    );
    let content =
        b"q 1 0 0 1 9 9 cm BT /F1 12 Tf 3 Tc 14 TL (a\\(b) Tj T* [(cd) -20 <4142>] TJ ET Q \
                    /OC /L BDC /X Do EMC q 0 0 50 50 re W n /A gs /P cs 1 0 1 sc \
                    BI /W 2 /H 2 /BPC 8 /CS /G ID abcd EI Q BT /F2 9 Tf <00010002> Tj 2 Tr \
                    /S <</ActualText (z)>> BDC <0003> Tj EMC ET";
    document(raw, &format!("{HELVETICA} {fonts}"), &others, content)
}

#[test]
fn damage_is_never_a_crash() {
    let whole = everything();
    assert_eq!(read(&whole).letters.len(), 14);
    let mut dice = Dice(0x5eed);
    let pieces: [&[u8]; 12] = [
        b"(",
        b")",
        b"[",
        b"<<",
        b">>",
        b"<",
        b"-9999999999",
        b" Q ",
        b" q ",
        b" BI ",
        b"%",
        b"\\",
    ];
    let mut read_pages = 0;
    for _ in 0..3000 {
        let mut pdf = whole.clone();
        for _ in 0..=dice.next(6) {
            let at = dice.next(pdf.len());
            match dice.next(4) {
                0 => pdf[at] = dice.next(256) as u8,
                1 => {
                    let end = (at + dice.next(20)).min(pdf.len());
                    pdf.drain(at..end);
                }
                2 => {
                    let piece = pieces[dice.next(pieces.len())];
                    pdf.splice(at..at, piece.iter().copied());
                }
                _ => {
                    let end = (at + dice.next(60)).min(pdf.len());
                    let piece = pdf[at..end].to_vec();
                    let to = dice.next(pdf.len());
                    pdf.splice(to..to, piece);
                }
            }
        }
        let Ok(pdf) = QPdf::read_from_memory(&pdf) else {
            continue;
        };
        let Ok(mut reader) = ContentReader::new(&pdf) else {
            continue;
        };
        let Ok(page) = reader.page(0) else { continue };
        read_pages += 1;
        for stream in &page.streams {
            let same = stream.operations.iter();
            let same = same.map(|&one| (one, &stream.bytes[one.range()]));
            assert_eq!(stream.rewritten(same), stream.bytes);
        }
        for show in &page.shows {
            assert!(!page.letters(show).is_empty());
            page.font(show);
            page.operation(show.at);
        }
        for line in page.lines() {
            for one in &line.letters {
                let text = one.text.start as usize..one.text.end as usize;
                assert!(line.text.get(text).is_some());
            }
            assert!(line.quad.0.iter().all(|corner| corner.is_finite()));
        }
    }
    assert!(read_pages > 1000, "{read_pages}");
}
