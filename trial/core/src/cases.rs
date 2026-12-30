//! The same texts for the three systems.
use pdfapp_page::{Fonts, TextBox, TextLayout};
use serde_json::{Value, json};

pub const PARAGRAPH: &str = "Il/La sottoscritto/a Mario Rossi, nato a Forlì (FC) il 12-03-1984, dichiara che l'appartamento di via Trent'Anni 15/B è stato ricevuto in ottimo stato - salvo quanto scritto nell'allegato A/2 - e s'impegna a restituirlo entro il 31/12/2027. Well-known e-mail: mario.rossi@example.com; costo: € 1.250,00 (IVA 22% inclusa). ¿Mañana? «Sì», così è perché… AVATAR, To We Yo.";

/// Name, text, size in points, width in points (0: as wide as the text).
pub const CASES: &[(&str, &str, f64, f64)] = &[
    ("kerning", "AVATAR To We Yo. LTAV P. Te fa", 12.0, 0.0),
    ("name fits", "Mario Rossi", 12.0, 0.0),
    ("name fits 11", "Avv. Tommaso D'Avanzo", 11.0, 0.0),
    ("ligature", "ufficio fine afflitto", 12.0, 0.0),
    ("accents", "Perché è così: à ñ ẽ ç ü Ș", 12.0, 0.0),
    (
        "combining",
        "Perche\u{301} cosi\u{300} n\u{303} e\u{303} x\u{303}",
        12.0,
        0.0,
    ),
    ("spaces", "Uno  due   tre      quattro cinque  ", 12.0, 60.0),
    (
        "long word",
        "Donaudampfschifffahrtsgesellschaftskapitän ok",
        12.0,
        80.0,
    ),
    ("tab", "a\tb\tcd\te", 12.0, 0.0),
    ("empty lines", "uno\n\ntre\n", 12.0, 100.0),
    ("paragraph", PARAGRAPH, 11.0, 220.0),
];

pub const ZOOMS: [f64; 5] = [0.5, 1.0, 1.33, 2.0, 4.0];

pub fn lay(fonts: &Fonts, text: &str, size: f64, width: f64) -> TextLayout {
    let text: TextBox =
        serde_json::from_value(json!({"text": text, "size": size})).expect("a text box");
    let width = if width == 0.0 { f64::INFINITY } else { width };
    fonts.layout(&text, width)
}

/// Lines with, for each glyph, the UTF-16 index of its text and its place in points.
pub fn json(text: &str, layout: &TextLayout) -> Value {
    let u = |at: usize| text[..at].encode_utf16().count();
    json!({
        "width": layout.width, "height": layout.height,
        "missing": layout.missing.iter().collect::<String>(),
        "lines": layout.lines.iter().map(|l| json!({
            "start": u(l.text.start), "end": u(l.text.end),
            "top": l.top, "baseline": l.baseline, "bottom": l.bottom, "left": l.left, "width": l.width,
            "glyphs": l.glyphs.iter().map(|g| json!([g.glyph, u(g.text.start), g.at.x, g.at.y])).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

/// The start of every line, in UTF-16.
pub fn starts(text: &str, layout: &TextLayout) -> Vec<usize> {
    layout
        .lines
        .iter()
        .map(|l| text[..l.text.start].encode_utf16().count())
        .collect()
}

pub fn all() -> Value {
    let fonts = Fonts::new();
    let cases: Vec<Value> = CASES
        .iter()
        .map(|&(name, text, size, width)| {
            let layout = lay(&fonts, text, size, width);
            let width = if width == 0.0 { layout.width } else { width };
            json!({"name": name, "text": text, "size": size, "width": width, "layout": json(text, &layout)})
        })
        .collect();
    let sweep: Vec<Value> = (60..400)
        .map(|width| {
            let width = f64::from(width);
            json!([
                width,
                starts(PARAGRAPH, &lay(&fonts, PARAGRAPH, 11.0, width))
            ])
        })
        .collect();
    json!({"cases": cases, "zooms": ZOOMS, "sweep": {"text": PARAGRAPH, "size": 11.0, "widths": sweep}})
}
