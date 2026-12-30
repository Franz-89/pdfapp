//! What an editor asks of a page, checked on the files of the corpus: the layers put together
//! look like the whole page, the tiles of a page have the pixels of the whole of it, and the
//! lines of text have a box for each character.

use pdfapp_core::{Area, Bitmap, Engine, InputFile, Layer, PageSize, PdfError, TextLine};

/// Longest side of the page put together and cut into tiles: over several cells, whose seams
/// show against the whole page drawn at once.
const TILED: u32 = 1400;

/// Not a fraction of any side the engine draws by.
const TILE: (u32, u32) = (333, 257);

/// How far a shade of the layers may be from the whole page: each drawing rounds, and
/// splitting the annotations into layers rounds again.
const SHADE: u8 = 8;

/// The part of the pixels that may be further than that: edges of half transparent shapes.
const STRAY: f64 = 0.001;

pub fn check(engine: &Engine, input: &InputFile, page: u32, size: PageSize) -> Result<(), String> {
    let fail = |what: &str, error: PdfError| {
        format!(
            "page {}: {what}: {}: {}",
            page + 1,
            error.code.as_str(),
            error.detail
        )
    };
    let longer = f64::from(size.width.max(size.height));
    let area = |side: u32, layer| {
        let scale = f64::from(side) / longer;
        let pixels = |points: f32| (f64::from(points) * scale).round().max(1.0) as u32;
        Area {
            page,
            scale,
            x: 0,
            y: 0,
            width: pixels(size.width),
            height: pixels(size.height),
            layer,
        }
    };
    let draw = |area| {
        engine
            .render_area(input, area)
            .map_err(|error| fail("an area", error))
    };

    let whole = engine
        .render(input, page, TILED)
        .map_err(|error| fail("the whole page", error))?;
    let layers = engine
        .page_layers(input, page)
        .map_err(|error| fail("the layers", error))?;
    let under = draw(area(TILED, Layer::Page))?;
    let multiply = draw(area(TILED, Layer::Multiply))?;
    let above = draw(area(TILED, Layer::Above))?;
    // What a page says of its layers is what they show.
    if !layers.multiply
        && multiply
            .rgba
            .chunks(4)
            .any(|p| p[3] != 0 && p[..3] != [255; 3])
    {
        return Err(format!("page {}: says that nothing multiplies", page + 1));
    }
    if !layers.above && above.rgba.iter().any(|&byte| byte != 0) {
        return Err(format!("page {}: says that nothing is above", page + 1));
    }
    // The two may round the shorter side differently by one pixel.
    if layers.exact && (under.width, under.height) == (whole.width, whole.height) {
        let apart = apart(&under, &multiply, &above, &whole);
        if apart > STRAY {
            return Err(format!(
                "page {}: the layers differ from the whole page in {:.2}% of the pixels",
                page + 1,
                apart * 100.0
            ));
        }
    }

    for layer in [Layer::Page, Layer::Multiply, Layer::Above] {
        let all = area(TILED, layer);
        let whole = draw(all)?;
        for y in (0..all.height).step_by(TILE.1 as usize) {
            for x in (0..all.width).step_by(TILE.0 as usize) {
                let tile = draw(Area {
                    x,
                    y,
                    width: TILE.0.min(all.width - x),
                    height: TILE.1.min(all.height - y),
                    ..all
                })?;
                if !cut_from(&tile, &whole, x, y) {
                    return Err(format!(
                        "page {}: the tile at {x}, {y} of {layer:?} differs from the whole",
                        page + 1
                    ));
                }
            }
        }
    }

    let lines = engine
        .text_lines(input, page)
        .map_err(|error| fail("the lines of text", error))?
        .lines;
    let glued = lines.iter().filter(|line| two_rows(line)).count();
    // Formulas have some: a few in a page, not one line in twenty.
    if glued > 3 && glued * 20 > lines.len() {
        return Err(format!("page {}: {glued} lines hold two rows", page + 1));
    }
    if let Some(line) = lines
        .iter()
        .find(|line| line.chars.len() != line.text.chars().count())
    {
        return Err(format!(
            "page {}: a line has {} boxes for its characters",
            page + 1,
            line.chars.len()
        ));
    }
    Ok(())
}

/// The part of the pixels where the layers put together are not what `whole` shows.
fn apart(under: &Bitmap, multiply: &Bitmap, above: &Bitmap, whole: &Bitmap) -> f64 {
    let pixels = under
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(multiply.rgba.as_chunks::<4>().0)
        .zip(above.rgba.as_chunks::<4>().0)
        .zip(whole.rgba.as_chunks::<4>().0);
    let far = pixels
        .filter(|(((under, factor), above), whole)| {
            let alpha = u32::from(above[3]);
            (0..3).any(|c| {
                let tinted = (u32::from(under[c]) * u32::from(factor[c]) + 127) / 255;
                let shade = (u32::from(above[c]) * alpha + tinted * (255 - alpha) + 127) / 255;
                (shade as u8).abs_diff(whole[c]) > SHADE
            })
        })
        .count();
    far as f64 / (f64::from(whole.width) * f64::from(whole.height))
}

/// Whether a level line has a character that starts below the bottom of its first one.
fn two_rows(line: &TextLine) -> bool {
    let [left, right, ..] = line.quad.0;
    let level = (right.y - left.y).abs() < 0.01 * (right.x - left.x);
    let Some(first) = line.chars.first() else {
        return false;
    };
    level && line.chars.iter().any(|quad| quad.0[0].y > first.0[3].y)
}

fn cut_from(tile: &Bitmap, whole: &Bitmap, x: u32, y: u32) -> bool {
    let wide = tile.width as usize * 4;
    tile.rgba
        .chunks_exact(wide)
        .enumerate()
        .all(|(row, pixels)| {
            let at = ((y as usize + row) * whole.width as usize + x as usize) * 4;
            whole.rgba[at..at + wide] == *pixels
        })
}
