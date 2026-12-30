//! Pages with something added to them: all the rest must be the same, to the last pixel, for PDFium
//! and for a program that has nothing to do with it.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::LazyLock;
use std::thread;
use std::time::{Duration, Instant};

use pdfapp_core::{Bitmap, PageSize};
use pdfapp_page::{
    Color, Content, Draw, Fonts, Highlight, Object, ObjectId, PageKey, Placement, Rect, Shape,
    ShapeKind, Stroke, TextBox, draw, drawn_bounds,
};

/// The longest side of the pictures of Poppler, in pixels.
const DRAWN: u32 = 800;

const FILL: Color = Color(200, 30, 60);

/// Something of every kind on a page of this size, in the middle of what may be there: a filled
/// box, which is the first, a text, one in a transparent group and a highlight.
pub fn objects(page: u32, size: PageSize) -> Vec<Object> {
    let (width, height) = (f64::from(size.width), f64::from(size.height));
    let small = width.min(height);
    let thin = Some(Stroke {
        color: Color::BLACK,
        width: small / 200.0,
    });
    let words = |text: &str| {
        Content::Text(TextBox {
            size: small / 30.0,
            ..TextBox::new(text)
        })
    };
    let block = Content::Shape(Shape {
        kind: ShapeKind::Rectangle,
        stroke: thin,
        fill: Some(FILL),
    });
    let ring = Content::Shape(Shape {
        kind: ShapeKind::Ellipse,
        stroke: thin,
        fill: Some(Color::HIGHLIGHT),
    });
    let whole = vec![Rect::new(0.0, 0.0, 1.0, 1.0).into()];
    let over = Content::Highlight(Highlight {
        color: Color::HIGHLIGHT,
        quads: whole,
    });
    let place = [
        (0.60, 0.10, block, 1.0, 0.0),
        (0.10, 0.75, words("Added: Città, Việt, Привет"), 1.0, 0.0),
        (0.60, 0.70, ring, 0.5, 0.0),
        (0.15, 0.30, over, 1.0, 0.0),
        (0.40, 0.50, words("turned x\u{30c}"), 0.5, 30.0),
    ];
    let objects = place.into_iter().zip(1..);
    objects
        .map(|((x, y, content, opacity, angle), id)| {
            let (left, top) = (x * width, y * height);
            let mut placement = Placement::new(Rect::new(
                left,
                top,
                left + width * 0.2,
                top + height * 0.08,
            ));
            placement.angle = angle;
            Object {
                id: ObjectId(u64::from(page) * 10 + id),
                page: PageKey(page),
                placement,
                opacity,
                content,
            }
        })
        .collect()
}

/// What is wrong with a page after these objects were added to it. `is_covered` when a field or an
/// annotation may hide them.
pub fn difference(
    before: &Bitmap,
    after: &Bitmap,
    size: PageSize,
    objects: &[Object],
    is_covered: bool,
) -> Option<String> {
    static FONTS: LazyLock<Fonts> = LazyLock::new(Fonts::new);
    if (before.width, before.height) != (after.width, after.height) {
        return Some("has another size".into());
    }
    let scale_x = f64::from(before.width) / f64::from(size.width);
    let scale_y = f64::from(before.height) / f64::from(size.height);
    // The softened edges are in the pixels around.
    let boxes: Vec<Rect> = objects
        .iter()
        .filter_map(|object| {
            let draws: Vec<Draw> = draw(object, &FONTS);
            let drawn = drawn_bounds(&draws, &FONTS)?;
            let in_pixels = Rect::new(
                drawn.left * scale_x,
                drawn.top * scale_y,
                drawn.right * scale_x,
                drawn.bottom * scale_y,
            );
            Some(in_pixels.grown(2.0))
        })
        .collect();
    let mut changed = 0;
    let mut first = None;
    let pairs = before
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(after.rgba.as_chunks::<4>().0);
    for (index, (old, new)) in pairs.enumerate() {
        if old != new {
            let (x, y) = (index as u32 % before.width, index as u32 / before.width);
            let at = pdfapp_page::Point::new(f64::from(x), f64::from(y));
            if !boxes.iter().any(|rect| rect.contains(at)) {
                changed += 1;
                first.get_or_insert((x, y));
            }
        }
    }
    if let Some((x, y)) = first {
        return Some(format!(
            "changed in {changed} pixels where nothing was added, the first at {x}, {y}"
        ));
    }
    let center = objects[0].placement.center;
    let (x, y) = (center.x * scale_x, center.y * scale_y);
    let index = y as usize * after.width as usize + x as usize;
    let [r, g, b, _] = after.rgba.as_chunks::<4>().0[index];
    let Color(red, green, blue) = FILL;
    // Another program may use a color profile of the page.
    let is_there = [(r, red), (g, green), (b, blue)]
        .iter()
        .all(|(a, b)| a.abs_diff(*b) <= 8);
    (!is_there && !is_covered).then(|| format!("has {r}, {g}, {b} in the middle of the box added"))
}

/// Whether a picture shows the page that we see: programs do not agree on which part of it is
/// shown when its crop box makes no sense.
pub fn is_of(picture: &Bitmap, size: PageSize) -> bool {
    let (width, height) = (picture.width as f32, picture.height as f32);
    let expected = height * size.width / size.height;
    // The other side is rounded to a pixel.
    width.max(height) == DRAWN as f32 && (width - expected).abs() <= 1.0 + expected * 0.02
}

/// Whether the other program is installed: `pdftoppm`, of Poppler.
pub fn has_poppler() -> bool {
    static THERE: LazyLock<bool> = LazyLock::new(|| {
        let mut asked = Command::new("pdftoppm");
        asked.arg("-v").stdout(Stdio::null()).stderr(Stdio::null());
        asked.status().is_ok_and(|status| status.success())
    });
    *THERE
}

/// A page as Poppler draws it, or `None` when it cannot. The passwords of the corpus are public.
pub fn by_poppler(
    file: &Path,
    page: u32,
    password: Option<&str>,
    limit: Duration,
) -> Option<Bitmap> {
    let (number, longest) = ((page + 1).to_string(), DRAWN.to_string());
    let mut command = Command::new("pdftoppm");
    command.args([
        "-cropbox",
        "-scale-to",
        &longest,
        "-f",
        &number,
        "-l",
        &number,
    ]);
    if let Some(password) = password {
        command.args(["-upw", password]);
    }
    let mut child = command
        .arg(file)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let read = |mut from: Box<dyn Read + Send>| {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            from.read_to_end(&mut bytes).map(|_| bytes)
        })
    };
    let picture = read(Box::new(child.stdout.take()?));
    let said = read(Box::new(child.stderr.take()?));
    let start = Instant::now();
    while child.try_wait().ok()?.is_none() {
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        thread::sleep(Duration::from_millis(2));
    }
    let bytes = picture.join().ok()?.ok()?;
    let said = said.join().ok()?.ok()?;
    // It draws the encrypted bytes of a protection it does not know, and reads them right from the
    // result, which has another one.
    if String::from_utf8_lossy(&said).contains("of Standard security handler") {
        return None;
    }
    // "P6", the width, the height and 255, each followed by one white space.
    let mut parts = bytes.splitn(5, |byte| byte.is_ascii_whitespace());
    let mut next = || std::str::from_utf8(parts.next()?).ok();
    let _kind = next()?;
    let (width, height) = (next()?.parse().ok()?, next()?.parse().ok()?);
    next()?;
    let pixels = parts.next()?.as_chunks::<3>().0.iter();
    Some(Bitmap {
        width,
        height,
        rgba: pixels.flat_map(|&[r, g, b]| [r, g, b, 255]).collect(),
    })
}
