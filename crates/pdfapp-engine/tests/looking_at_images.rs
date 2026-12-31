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

/// What an editor shows of a picture that a person adds: it must be the one that will be saved.
#[test]
fn a_picture_by_itself_is_upright_transparent_and_not_larger_than_it_is() {
    let bench = Bench::new();
    let mut renderer = Renderer::new();
    let png = Png::new(60, 40, png::ColorType::Rgba, 8)
        .pixels(|x, _| match x / 20 {
            0 => vec![90, 80, 70, 0],
            1 => vec![200, 100, 50, 128],
            _ => vec![10, 20, 30, 255],
        })
        .build();
    let clear = bench.file("clear.png", png);
    let picture = renderer.picture(&clear, 2048).unwrap();
    assert_eq!((picture.width, picture.height), (60, 40));
    let at = |x: u32| {
        let start = ((20 * 60 + x) * 4) as usize;
        picture.rgba[start..start + 4].to_vec()
    };
    // Not even the color of what is not seen: the picture can go to other programs.
    assert_eq!(at(10), [0; 4]);
    for (seen, wanted) in at(30).iter().zip([200u8, 100, 50, 128]) {
        assert!(seen.abs_diff(wanted) <= 3, "{:?}", at(30));
    }
    assert_eq!(at(50), [10, 20, 30, 255]);

    // To be shown turned to the right.
    let lying = bench.file("lying.jpg", with_exif(&jpeg_at(60, 40, 96), 6, None));
    let picture = renderer.picture(&lying, 30).unwrap();
    assert_eq!((picture.width, picture.height), (20, 30));
    assert!(renderer.picture(&bench.file("a.png", "no"), 30).is_err());
}

/// The same pixels as each kind of PNG writes them, in stripes 100 pixels wide.
#[test]
fn a_large_png_of_any_kind_becomes_a_small_picture() {
    let bench = Bench::new();
    let mut renderer = Renderer::new();
    let (width, height) = (600, 400);
    let png = |color, depth, pixel: &dyn Fn(u32) -> Vec<u16>| {
        Png::new(width, height, color, depth).pixels(|x, _| pixel(x / 100))
    };
    let mut palette = png(png::ColorType::Indexed, 2, &|stripe| {
        vec![stripe as u16 % 3]
    });
    palette.palette = Some([RED, GREEN, BLUE].concat());
    palette.transparency = Some(vec![255, 0]);
    let color = |stripe: u32| [RED, GREEN, BLUE][stripe as usize % 3].map(u16::from);
    let mut key = png(png::ColorType::Rgb, 8, &|stripe| color(stripe).to_vec());
    key.transparency = Some(GREEN.iter().flat_map(|&v| [0, v]).collect());
    let mut wide = png(png::ColorType::Rgb, 16, &|stripe| {
        color(stripe).map(|v| v * 257).to_vec()
    });
    wide.transparency = Some(GREEN.iter().flat_map(|&v| [v, v]).collect());
    let rgba = png(png::ColorType::Rgba, 8, &|stripe| {
        let clear = if stripe % 3 == 1 { 0 } else { 255 };
        [color(stripe).as_slice(), &[clear]].concat()
    });
    for (name, png) in [
        ("palette", palette),
        ("key", key),
        ("wide", wide),
        ("rgba", rgba),
    ] {
        let file = bench.file(&format!("{name}.png"), png.build());
        for longest in [6, 60, 150, 599, 5000] {
            let picture = renderer.picture(&file, longest).unwrap();
            let side = longest.min(width);
            assert_eq!(picture.width, side, "{name}");
            assert_eq!(picture.height, (f64::from(side) / 1.5).round() as u32);
            for stripe in 0..6 {
                let x = (side * (2 * stripe + 1) / 12) as usize;
                let at = (picture.height as usize / 2 * side as usize + x) * 4;
                let seen = &picture.rgba[at..at + 4];
                let is_clear = stripe % 3 == 1;
                assert_eq!(seen[3] == 0, is_clear, "{name} {longest} {stripe} {seen:?}");
                if !is_clear {
                    let wanted = color(stripe).map(|v| v as u8);
                    assert_close(&seen[..3], wanted);
                    assert_eq!(seen[3], 255, "{name} {longest} {stripe}");
                }
            }
        }
    }

    let gray = png(png::ColorType::Grayscale, 1, &|stripe| {
        vec![stripe as u16 % 2]
    });
    let picture = renderer
        .picture(&bench.file("gray.png", gray.build()), 60)
        .unwrap();
    assert_eq!(picture.rgba[5 * 4..5 * 4 + 4], [0, 0, 0, 255]);
    assert_eq!(picture.rgba[15 * 4..15 * 4 + 4], [255; 4]);
    let file = bench.file("interlaced.png", interlaced(width, height));
    let picture = renderer.picture(&file, 60).unwrap();
    for (place, expected) in QUARTERS.iter().enumerate() {
        let (x, y) = (15 + 30 * (place % 2), 10 + 20 * (place / 2));
        assert_close(&picture.rgba[(y * 60 + x) * 4..][..3], *expected);
    }
}

/// Each pixel counts the same, and nothing moves: a thin line in the middle stays in the middle.
#[test]
fn a_smaller_picture_is_the_average_of_its_pixels() {
    let bench = Bench::new();
    let checks = Png::new(1001, 701, png::ColorType::Rgba, 8)
        .pixels(|x, y| {
            let level = (x + y) as u16 % 2 * 200;
            vec![level, level, level, 255 - level]
        })
        .build();
    let picture = Renderer::new()
        .picture(&bench.file("checks.png", checks), 50)
        .unwrap();
    for pixel in picture.rgba.as_chunks::<4>().0 {
        for (seen, wanted) in pixel.iter().zip([100, 100, 100, 155_u8]) {
            assert!(seen.abs_diff(wanted) <= 4, "{pixel:?}");
        }
    }
    let line = Png::new(1001, 11, png::ColorType::Grayscale, 8)
        .pixels(|x, _| vec![if x.abs_diff(500) < 10 { 0 } else { 255 }])
        .build();
    let picture = Renderer::new()
        .picture(&bench.file("line.png", line), 101)
        .unwrap();
    let row = picture.rgba.as_chunks::<4>().0.iter().take(101);
    let dark: Vec<usize> = row
        .enumerate()
        .filter(|(_, pixel)| pixel[0] < 128)
        .map(|(x, _)| x)
        .collect();
    assert!(dark.contains(&50) && dark.len() <= 3, "{dark:?}");
    assert!(dark.iter().all(|x| x.abs_diff(50) <= 1), "{dark:?}");
}

#[test]
fn a_png_cut_short_makes_no_picture() {
    let bench = Bench::new();
    for color in [png::ColorType::Rgb, png::ColorType::Rgba] {
        let whole = Png::new(300, 300, color, 8)
            .pixels(|x, y| vec![(x * y % 251) as u16; color.samples()])
            .build();
        let cut = bench.file("cut.png", &whole[..whole.len() / 2]);
        let error = Renderer::new().picture(&cut, 40).unwrap_err();
        assert_eq!(error.code, ErrorCode::DamagedImage);
    }
}

/// A color that stands for "nothing" is not a color of the picture: mixed with those beside it, it
/// would be a fringe that the saved document does not have.
#[test]
fn a_transparent_color_leaves_no_fringe() {
    let bench = Bench::new();
    let (width, height) = (1300, 950);
    let is_shape = |x: u32, y: u32| ((x + y / 3) / 40).is_multiple_of(2);
    let mut color = Png::new(width, height, png::ColorType::Rgb, 8).pixels(|x, y| {
        if is_shape(x, y) {
            vec![0, 160, 0]
        } else {
            vec![255, 0, 255]
        }
    });
    color.transparency = Some(vec![0, 255, 0, 0, 0, 255]);
    let mut gray = Png::new(width, height, png::ColorType::Grayscale, 8)
        .pixels(|x, y| vec![if is_shape(x, y) { 0 } else { 255 }]);
    gray.transparency = Some(vec![0, 255]);
    for (name, png) in [("color.png", color), ("gray.png", gray)] {
        let file = bench.file(name, png.build());
        for longest in [64, 256, 512, 1300] {
            let picture = Renderer::new().picture(&file, longest).unwrap();
            let pixels = picture.rgba.as_chunks::<4>().0;
            let seen = pixels.iter().filter(|pixel| pixel[3] > 0);
            let worst = seen.map(|pixel| pixel[0].max(pixel[2])).max();
            assert!(worst.unwrap() <= 2, "{name} {longest}: {worst:?}");
            // Half of it is there.
            let there: f64 = pixels.iter().map(|pixel| f64::from(pixel[3]) / 255.0).sum();
            let part = there / pixels.len() as f64;
            assert!((0.45..0.55).contains(&part), "{name} {longest}: {part}");
        }
    }
}
