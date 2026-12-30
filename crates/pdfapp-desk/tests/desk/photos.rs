//! The photos that only the system reads, with a false system.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use pdfapp_core::{Bitmap, ErrorCode, JobEvent, PageSize, PdfError, ToolId};
use pdfapp_desk::{Changes, FileState, PageCommand, PhotoConverter, PreviewRequest, Stage};

use crate::bench::{Bench, FakeService, at, error, failed, outcome, text};

/// Reads any photo but `bad.heic`.
#[derive(Default)]
pub struct FakePhotos {
    pub drawn: AtomicUsize,
    pub converted: Mutex<Vec<PathBuf>>,
}

fn check(photo: &Path) -> Result<(), PdfError> {
    match photo.ends_with("bad.heic") {
        true => Err(PdfError::new(ErrorCode::DamagedImage, "")),
        false => Ok(()),
    }
}

impl PhotoConverter for FakePhotos {
    fn size(&self, photo: &Path) -> Result<PageSize, PdfError> {
        check(photo)?;
        Ok(PageSize {
            width: 3000.0,
            height: 4000.0,
        })
    }

    fn draw(&self, photo: &Path, max_px: u32) -> Result<Bitmap, PdfError> {
        check(photo)?;
        self.drawn.fetch_add(1, Ordering::SeqCst);
        Ok(Bitmap {
            width: 1,
            height: max_px,
            rgba: vec![7; max_px as usize * 4],
        })
    }

    fn convert(&self, photo: &Path, jpeg: &Path) -> Result<(), PdfError> {
        self.converted.lock().unwrap().push(photo.to_owned());
        // "late.heic" is damaged in a place that only converting reads.
        if photo.ends_with("late.heic") {
            return Err(PdfError::new(ErrorCode::DamagedImage, ""));
        }
        fs::write(jpeg, photo_with_a_place()).map_err(|error| PdfError::writing(&error))
    }
}

const PLACE: &[u8] = b"45.4642N 9.1900E";

fn segment(marker: u8, data: &[u8]) -> Vec<u8> {
    let length = u16::try_from(data.len() + 2).unwrap().to_be_bytes();
    [&[0xff, marker], &length[..], data].concat()
}

/// A JPEG lying on its side that says where it was taken in every way it can.
fn photo_with_a_place() -> Vec<u8> {
    let mut exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0".to_vec();
    exif.extend(b"\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0");
    exif.extend(PLACE);
    let xmp = [b"http://ns.adobe.com/xap/1.0/\0", PLACE].concat();
    [
        vec![0xff, 0xd8],
        segment(0xe0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0"),
        segment(0xe1, &exif),
        segment(0xe1, &xmp),
        segment(0xe2, b"ICC_PROFILE\0\x01\x01colors"),
        segment(0xe2, &[b"MPF\0", PLACE].concat()),
        segment(0xed, PLACE),
        segment(0xfe, PLACE),
        segment(0xc0, b"\x08\0\x01\0\x01\x01\x01\x11\0"),
        segment(0xda, b"\x01\x01\0\0\x3f\0"),
        b"\x12\xff\0\x34\xff\xd0\x56\xff\xd9".to_vec(),
        // Another picture after the end, as phones leave.
        PLACE.to_vec(),
    ]
    .concat()
}

fn with_photos() -> FakeService {
    FakeService {
        photos: Some(FakePhotos::default()),
        ..FakeService::default()
    }
}

fn inputs(bench: &Bench) -> Vec<PathBuf> {
    let says = bench.service.says();
    let inputs = says.job.as_ref().unwrap().inputs.iter();
    inputs.map(|input| input.path.clone()).collect()
}

#[test]
fn photos_are_taken_only_when_somebody_can_read_them() {
    let photo = at("photo.HEIC");
    let mut without = Bench::new();
    assert!(!without.desk.can_add(&photo));
    assert!(!without.desk.could_drop(std::slice::from_ref(&photo)));
    without.add(&["photo.HEIC"]);
    assert!(without.names().is_empty());
    assert_eq!(without.skipped(), [text("app.skipped.one", &["1"])]);

    let mut with = Bench::with(with_photos());
    assert!(with.desk.can_add(&photo) && with.desk.could_drop(std::slice::from_ref(&photo)));
    with.add(&["photo.HEIC", "b.heif", "c.png"]);
    assert_eq!(with.names(), ["photo.HEIC", "b.heif", "c.png"]);
    assert!(with.offered().contains(&ToolId::ImagesToPdf));
    assert!(!with.offered().contains(&ToolId::Rotate));
    with.choose(ToolId::ImagesToPdf);
    assert_eq!(with.names().len(), 3, "the tool takes them all");
    with.desk.go_back();
    with.add(&["d.pdf"]);
    with.choose(ToolId::Rotate);
    assert_eq!(with.names(), ["d.pdf"], "only documents turn");
}

#[test]
fn a_photo_is_read_and_drawn_by_the_converter() {
    let mut bench = Bench::with(with_photos());
    bench.add(&["photo.heic", "bad.heic"]);
    assert_eq!(bench.states(), [FileState::Ready, FileState::Failed]);
    let good = bench.id("photo.heic");
    let view = bench.desk.file(good).unwrap();
    assert_eq!(view.size.unwrap().height, 4000.0);
    assert_eq!(view.page_count, Some(1));
    let bad = bench.desk.file(bench.id("bad.heic")).unwrap();
    assert_eq!(bad.caption, error(ErrorCode::DamagedImage));

    bench.desk.take_changes();
    let request = PreviewRequest {
        file: good,
        page: 0,
        pixels: 256,
    };
    bench.desk.want_previews(&[request]);
    bench.settle();
    assert!(bench.desk.take_changes().contains(Changes::PREVIEWS));
    assert_eq!(bench.desk.preview(request).unwrap().height, 256);
    let says = bench.service.says();
    assert!(
        says.inspected == 0 && says.drawn.is_empty(),
        "the engine cannot"
    );
}

#[test]
fn a_job_gets_the_photos_converted_and_is_told_with_their_names() {
    let files = ["one/photo.heic", "a.png", "two/photo.heic"];
    let mut bench = Bench::running(with_photos(), ToolId::ImagesToPdf, &files);
    let given = inputs(&bench);
    assert_eq!(given[1], at("a.png"));
    assert_ne!(given[0], given[2], "two photos may have the same name");
    for place in [0, 2] {
        // The result takes its name from this file.
        assert_eq!(given[place].file_name().unwrap(), "photo.jpg");
        let bytes = fs::read(&given[place]).unwrap();
        assert!(!bytes.windows(PLACE.len()).any(|part| part == PLACE));
        let has = |part: &[u8]| bytes.windows(part.len()).any(|some| some == part);
        assert!(has(b"ICC_PROFILE\0\x01\x01colors") && has(b"JFIF"));
        assert!(bytes.ends_with(b"\x12\xff\0\x34\xff\xd0\x56\xff\xd9"));
        assert!(
            has(b"\x12\x01\x03\0\x01\0\0\0\x06\0\0\0"),
            "still to be turned"
        );
    }
    {
        let says = bench.service.says();
        let dest = says.job.as_ref().unwrap().dest.clone();
        assert_eq!(dest.as_deref(), at("one/photo.heic").parent());
    }

    let mut told = outcome(&given[0], &[]);
    told.inputs = given.clone();
    told.error = Some(PdfError::new(ErrorCode::DamagedImage, "").at_input(2));
    bench.tell(JobEvent::File(told));
    bench.finish(false);
    assert!(
        !given[0].exists() && !given[2].exists(),
        "removed at the end"
    );
    let problem = &bench.desk.summary().unwrap().problems()[0];
    assert_eq!(problem.file, "photo.heic");
    let last = *bench.desk.shown().last().unwrap();
    assert!(bench.desk.file(last).unwrap().has_warning);
}

#[test]
fn a_photo_that_cannot_be_converted_starts_nothing() {
    let files = ["photo.heic", "late.heic"];
    let bench = Bench::on(with_photos(), ToolId::ImagesToPdf, &files);
    let mut bench = bench;
    bench.start();
    assert_eq!(bench.desk.stage(), Stage::Options);
    let said = format!("late.heic: {}", error(ErrorCode::DamagedImage));
    assert_eq!(bench.failure(), Some(said));
    assert!(bench.service.says().job.is_none());
}

#[test]
fn stopping_before_the_photos_are_converted_converts_none() {
    let mut bench = Bench::on(with_photos(), ToolId::ImagesToPdf, &["photo.heic"]);
    bench.desk.start();
    bench.desk.stop();
    bench.settle();
    assert_eq!(bench.desk.stage(), Stage::Options);
    let photos = bench.service.photos.as_ref().unwrap();
    assert!(photos.converted.lock().unwrap().is_empty());
}

#[test]
fn a_photo_goes_among_the_pages() {
    let mut bench = Bench::on(with_photos(), ToolId::Organize, &["a.pdf"]);
    bench.add_at(&["photo.heic", "late.heic"], Some(0));
    assert_eq!(bench.order(), "b1 a1");
    let said = format!("late.heic: {}", error(ErrorCode::DamagedImage));
    assert_eq!(bench.skipped(), [said]);
    let turned = [bench.desk.page_tiles()[0].id].into();
    bench.desk.do_with_pages(PageCommand::RotateRight, &turned);
    bench.start();
    assert_eq!(inputs(&bench)[1].file_name().unwrap(), "photo.pdf");
    bench.tell(JobEvent::File(failed("a.pdf", ErrorCode::DamagedPdf)));
    bench.finish(false);
    assert_eq!(bench.desk.stage(), Stage::Results);
}
