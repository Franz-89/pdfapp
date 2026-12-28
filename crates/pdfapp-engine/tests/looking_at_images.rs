//! An image beside the PDFs: the same questions, answered as if it were a document of one page.

mod common;
mod pictures;

use common::Bench;
use pdfapp_core::ErrorCode;
use pdfapp_engine::{Renderer, inspect};
use pdfapp_testkit::numbered;
use pictures::*;

#[test]
fn an_image_is_a_page_of_its_shape_the_right_way_up() {
    let bench = Bench::new();
    let png = Png::new(60, 40, png::ColorType::Rgb, 8)
        .pixels(|x, y| {
            let color = QUARTERS[quarter(x, y, 60, 40)];
            color.map(u16::from).to_vec()
        })
        .build();
    let upright = jpeg_at(60, 40, 96);
    // To be shown turned to the right: what was on the left is above.
    let lying = with_exif(&upright, 6, None);
    let files = [
        (bench.file("a.png", png), (60, 40), QUARTERS),
        (bench.file("b.JPG", upright), (60, 40), QUARTERS),
        (
            bench.file("c.jpeg", lying),
            (40, 60),
            [BLUE, RED, WHITE, GREEN],
        ),
    ];
    let mut renderer = Renderer::new();
    for (file, (width, height), colors) in &files {
        let name = file.path.display();
        let info = inspect(file).unwrap();
        assert_eq!(info.pages.len(), 1, "{name}");
        let shape = info.pages[0].width / info.pages[0].height;
        assert!((shape - *width as f32 / *height as f32).abs() < 0.02);
        assert!(!info.encrypted && !info.damaged && !info.signed);

        let image = renderer.render(file, 0, 120).unwrap();
        assert_eq!((image.width, image.height), (width * 2, height * 2));
        for (place, expected) in colors.iter().enumerate() {
            let x = image.width / 4 * (1 + 2 * (place as u32 % 2));
            let y = image.height / 4 * (1 + 2 * (place as u32 / 2));
            let start = ((y * image.width + x) * 4) as usize;
            for (seen, wanted) in image.rgba[start..start + 3].iter().zip(expected) {
                assert!(seen.abs_diff(*wanted) < 12, "{name} at {x}, {y}");
            }
        }
    }
}

#[test]
fn the_name_decides_what_a_file_is_opened_as() {
    let bench = Bench::new();
    let code = |file| inspect(&file).unwrap_err().code;
    let image = jpeg_at(8, 8, 96);
    assert_eq!(code(bench.file("image.pdf", &image)), ErrorCode::NotAPdf);
    assert!(inspect(&bench.file("document.jpg", numbered(1))).is_err());
    let cut = bench.file("cut.jpg", &image[..image.len() / 3]);
    assert_eq!(code(cut.clone()), ErrorCode::DamagedImage);
    assert!(Renderer::new().render(&cut, 0, 100).is_err());
}

/// Unpacking all the pixels of a large one only to know its size would take seconds.
#[test]
fn the_size_of_a_png_is_known_from_its_start() {
    let bench = Bench::new();
    let row = |x: u32, y: u32| vec![(x * 7 % 251) as u16, (y * 13 % 251) as u16, 9];
    let whole = Png::new(600, 200, png::ColorType::Rgb, 8)
        .pixels(row)
        .build();
    let cut = bench.file("cut.png", &whole[..whole.len() / 2]);
    let size = inspect(&cut).unwrap().pages[0];
    assert_eq!((size.width, size.height), (450.0, 150.0));
    assert!(Renderer::new().render(&cut, 0, 100).is_err());
}
