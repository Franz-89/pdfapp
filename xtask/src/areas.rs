//! What an editor asks of a page, checked on the files of the corpus: the two layers put together
//! look like the whole page, the tiles of a page have the pixels of the whole of it, and the
//! lines of text have a box for each character.

use pdfapp_core::{Area, Bitmap, Engine, InputFile, Layer, PageSize, PdfError};

/// Longest side of the layers put together: within one cell, so drawn exactly as a whole page is.
const LAYERED: u32 = 512;

/// Longest side of the page cut into tiles.
const TILED: u32 = 1400;

/// Not a fraction of any side the engine draws by.
const TILE: (u32, u32) = (333, 257);

/// How far a shade of the two layers may be from the whole page: each drawing rounds, and
/// taking the alpha out of the layer above rounds again.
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
        .render(input, page, LAYERED)
        .map_err(|error| fail("the whole page", error))?;
    let under = draw(area(LAYERED, Layer::Page))?;
    let above = draw(area(LAYERED, Layer::Above))?;
    // The two may round the shorter side differently by one pixel.
    if (under.width, under.height) == (whole.width, whole.height) {
        let apart = apart(&under, &above, &whole);
        if apart > STRAY {
            return Err(format!(
                "page {}: the two layers differ from the whole page in {:.2}% of the pixels",
                page + 1,
                apart * 100.0
            ));
        }
    }

    for layer in [Layer::Page, Layer::Above] {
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
        .map_err(|error| fail("the lines of text", error))?;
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

/// The part of the pixels where `above` over `under` is not what `whole` shows.
fn apart(under: &Bitmap, above: &Bitmap, whole: &Bitmap) -> f64 {
    let pixels = under
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(above.rgba.as_chunks::<4>().0)
        .zip(whole.rgba.as_chunks::<4>().0);
    let far = pixels
        .filter(|((under, above), whole)| {
            let alpha = u32::from(above[3]);
            (0..3).any(|c| {
                let shade =
                    (u32::from(above[c]) * alpha + u32::from(under[c]) * (255 - alpha) + 127) / 255;
                (shade as u8).abs_diff(whole[c]) > SHADE
            })
        })
        .count();
    far as f64 / (f64::from(whole.width) * f64::from(whole.height))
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
