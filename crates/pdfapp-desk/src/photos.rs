//! The photos that the engine does not read and the system of a computer may, such as those of
//! an iPhone. They become JPEG just before a job.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;

use pdfapp_core::{
    Bitmap, DocInfo, ErrorCode, FileOutcome, InputFile, JobEvent, PageSize, PdfError,
};

use crate::item::{display_name, guarded};
use crate::private::PrivateFolder;
use crate::service::Service;

/// Reads HEIC and HEIF photos with the system of the computer. An app that can do it gives one with
/// [`EngineService::with_photos`](crate::EngineService::with_photos): then these photos go
/// wherever an image does. Without it they are files of a kind nobody knows.
///
/// Every method blocks, and is called from the threads of [`Background`](crate::Background),
/// also from several at once.
pub trait PhotoConverter: Send + Sync + 'static {
    /// How large the photo is as displayed. Only its shape matters.
    fn size(&self, photo: &Path) -> Result<PageSize, PdfError>;

    /// Draws the photo as displayed, with the longest side of `max_px` pixels.
    fn draw(&self, photo: &Path, max_px: u32) -> Result<Bitmap, PdfError>;

    /// Writes the photo in a new file, as JPEG. How to turn it may be left to its orientation. Of
    /// the rest that it says about itself only the colors and the resolution are kept, whatever
    /// is written here.
    fn convert(&self, photo: &Path, jpeg: &Path) -> Result<(), PdfError>;
}

const ENDINGS: [&str; 2] = ["heic", "heif"];

pub(crate) fn is_photo(path: &Path) -> bool {
    let ending = path.extension().unwrap_or_default();
    ENDINGS.iter().any(|one| ending.eq_ignore_ascii_case(one))
}

/// The converter, when this file needs it.
fn converter<'a>(service: &'a dyn Service, path: &Path) -> Option<&'a dyn PhotoConverter> {
    service.photos().filter(|_| is_photo(path))
}

/// Like [`Service::inspect`], for the photos too.
pub(crate) fn inspect(service: &dyn Service, file: &InputFile) -> Result<DocInfo, PdfError> {
    let Some(converter) = converter(service, &file.path) else {
        return service.inspect(file);
    };
    Ok(DocInfo {
        pages: vec![converter.size(&file.path)?],
        encrypted: false,
        restricted: false,
        damaged: false,
        signed: false,
        pdfa: false,
        tagged: false,
        needs_adobe: false,
    })
}

/// Like [`Service::render`], for the photos too.
pub(crate) fn render(
    service: &dyn Service,
    file: &InputFile,
    page: u32,
    max_px: u32,
) -> Result<Bitmap, PdfError> {
    match converter(service, &file.path) {
        Some(converter) => converter.draw(&file.path, max_px),
        None => service.render(file, page, max_px),
    }
}

/// The file itself when the engine reads it, or a JPEG with the same name made in `folder`.
pub(crate) fn readable(
    service: &dyn Service,
    image: &Path,
    folder: &Path,
) -> Result<PathBuf, PdfError> {
    let Some(converter) = converter(service, image) else {
        return Ok(image.to_owned());
    };
    let mut name = image.file_stem().unwrap_or_default().to_owned();
    name.push(".jpg");
    let jpeg = folder.join(name);
    converter.convert(image, &jpeg)?;
    let written = fs::read(&jpeg).map_err(|error| PdfError::reading(&error))?;
    // Where a photo was taken must not end up in a document that will be sent to someone.
    let clean = without_details(&written)
        .ok_or_else(|| PdfError::new(ErrorCode::DamagedImage, "not a whole JPEG"))?;
    fs::write(&jpeg, clean).map_err(|error| PdfError::writing(&error))?;
    Ok(jpeg)
}

/// The photos of a job, converted.
pub(crate) struct Converted {
    /// From the files made to the photos.
    originals: HashMap<PathBuf, PathBuf>,
    /// Goes before the end of the job is told.
    folder: Mutex<Option<PrivateFolder>>,
}

/// A photo that cannot be converted, by its name.
pub(crate) struct NotConverted {
    pub name: String,
    pub error: PdfError,
}

/// Puts a converted file in the place of each photo. `None` when there are none, and when
/// `is_stopping` has made it end before. Blocks.
pub(crate) fn convert(
    service: &dyn Service,
    inputs: &mut [InputFile],
    is_stopping: &AtomicBool,
) -> Result<Option<Converted>, NotConverted> {
    let mut photos: Vec<&mut InputFile> = inputs
        .iter_mut()
        .filter(|input| converter(service, &input.path).is_some())
        .collect();
    let Some(first) = photos.first() else {
        return Ok(None);
    };
    let not_converted = |path: &Path, error| NotConverted {
        name: display_name(path),
        error,
    };
    let folder = PrivateFolder::new()
        .map_err(|error| not_converted(&first.path, PdfError::writing(&error)))?;

    let made: Vec<OnceLock<Result<PathBuf, PdfError>>> =
        photos.iter().map(|_| OnceLock::new()).collect();
    let paths: Vec<&Path> = photos.iter().map(|photo| photo.path.as_path()).collect();
    let (next, has_failed) = (AtomicUsize::new(0), AtomicBool::new(false));
    let work = || {
        while !is_stopping.load(Ordering::SeqCst) && !has_failed.load(Ordering::SeqCst) {
            let at = next.fetch_add(1, Ordering::SeqCst);
            let Some(path) = paths.get(at) else { return };
            let result = guarded(|| {
                // Each in its own folder: two may have the same name.
                let inside = folder.path().join(at.to_string());
                fs::create_dir(&inside).map_err(|error| PdfError::writing(&error))?;
                readable(service, path, &inside)
            });
            has_failed.fetch_or(result.is_err(), Ordering::SeqCst);
            let _ = made[at].set(result);
        }
    };
    let processors = thread::available_parallelism().map_or(1, usize::from);
    thread::scope(|scope| {
        for _ in 0..processors.min(paths.len()).min(AT_ONCE) {
            scope.spawn(work);
        }
    });

    let mut originals = HashMap::new();
    for (photo, made) in photos.iter_mut().zip(made) {
        match made.into_inner() {
            Some(Ok(jpeg)) => {
                let original = std::mem::replace(&mut photo.path, jpeg.clone());
                originals.insert(jpeg, original);
            }
            Some(Err(error)) => return Err(not_converted(&photo.path, error)),
            // Another has failed, or the job is not wanted any more.
            None => {}
        }
    }
    Ok(Some(Converted {
        originals,
        folder: Mutex::new(Some(folder)),
    }))
}

/// Each holds a whole photo in memory, which may be of two hundred megabytes.
const AT_ONCE: usize = 8;

impl Converted {
    /// The event as people understand it: they know the photo, not the file made from it.
    pub fn tell(&self, event: JobEvent) -> JobEvent {
        match event {
            JobEvent::File(outcome) => JobEvent::File(FileOutcome {
                inputs: outcome
                    .inputs
                    .into_iter()
                    .map(|path| self.originals.get(&path).cloned().unwrap_or(path))
                    .collect(),
                ..outcome
            }),
            JobEvent::Finished { .. } => {
                let folder = self.folder.lock();
                drop(folder.unwrap_or_else(|gone| gone.into_inner()).take());
                event
            }
            JobEvent::Progress { .. } => event,
        }
    }
}

const ICC: &[u8] = b"ICC_PROFILE\0";
const EXIF: &[u8] = b"Exif\0\0";

/// A JPEG with nothing but the picture: its pixels, its colors, how to turn it and how large it is on
/// paper. `None` when it is not a whole JPEG.
fn without_details(jpeg: &[u8]) -> Option<Vec<u8>> {
    let mut rest = jpeg.strip_prefix(&[0xff, 0xd8])?;
    let mut clean = vec![0xff, 0xd8];
    loop {
        // Any number of 0xff may come before a marker.
        let at = rest.iter().position(|&byte| byte != 0xff)?;
        if at == 0 {
            return None;
        }
        let marker = rest[at];
        rest = &rest[at + 1..];
        if marker == 0xd9 {
            // Phones may leave another picture after the end, with its own details.
            clean.extend([0xff, 0xd9]);
            return Some(clean);
        }
        let length = usize::from(u16::from_be_bytes([*rest.first()?, *rest.get(1)?]));
        let (segment, after) = rest.split_at_checked(length.max(2))?;
        rest = after;
        let data = &segment[2..];
        let is_kept = match marker {
            0xe1 => {
                if let Some(kept) = data.strip_prefix(EXIF).and_then(Kept::read) {
                    clean.extend(kept.segment());
                }
                false
            }
            0xe2 => data.starts_with(ICC),
            // The format itself, and how Adobe programs store the colors.
            0xe0 => data.starts_with(b"JFIF\0"),
            0xee => data.starts_with(b"Adobe"),
            0xe3..=0xef | 0xfe => false,
            _ => true,
        };
        if is_kept {
            clean.extend([0xff, marker]);
            clean.extend(segment);
        }
        if marker == 0xda {
            // The pixels, up to a marker that is not one of theirs.
            let is_end = |pair: &[u8]| pair[0] == 0xff && !matches!(pair[1], 0x00 | 0xd0..=0xd7);
            let end = rest.windows(2).position(is_end)?;
            clean.extend(&rest[..end]);
            rest = &rest[end..];
        }
    }
}

/// What is kept of all that a photo says about itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Kept {
    /// How to turn the picture, from 1 to 8.
    orientation: Option<u16>,
    /// How many pixels there are in a unit, each as a fraction: the size of the page can depend on it.
    resolution: [Option<(u32, u32)>; 2],
    unit: Option<u16>,
}

const ORIENTATION: u16 = 0x0112;
const RESOLUTIONS: [u16; 2] = [0x011a, 0x011b];
const UNIT: u16 = 0x0128;

impl Kept {
    /// Reads the first list of a TIFF, which is how these details are written.
    fn read(tiff: &[u8]) -> Option<Kept> {
        let is_little = tiff.starts_with(b"II");
        let bytes = |at: usize, count: usize| tiff.get(at..at.checked_add(count)?);
        let short = |at| {
            let two = bytes(at, 2)?.try_into().ok()?;
            Some(match is_little {
                true => u16::from_le_bytes(two),
                false => u16::from_be_bytes(two),
            })
        };
        let long = |at| {
            let four = bytes(at, 4)?.try_into().ok()?;
            Some(match is_little {
                true => u32::from_le_bytes(four),
                false => u32::from_be_bytes(four),
            })
        };
        let start = long(4)? as usize;
        let mut kept = Kept::default();
        for entry in 0..usize::from(short(start)?) {
            let at = start + 2 + entry * 12;
            let tag = short(at)?;
            if tag == ORIENTATION {
                kept.orientation = short(at + 8).filter(|turn| (1..=8).contains(turn));
            } else if tag == UNIT {
                kept.unit = short(at + 8);
            } else if let Some(side) = RESOLUTIONS.iter().position(|one| *one == tag) {
                let place = long(at + 8)? as usize;
                kept.resolution[side] = long(place).zip(place.checked_add(4).and_then(long));
            }
        }
        Some(kept)
    }

    /// The same details, alone, in a segment of a JPEG.
    fn segment(self) -> Vec<u8> {
        let resolutions = self.resolution.iter().flatten().count();
        let count = resolutions
            + usize::from(self.orientation.is_some())
            + usize::from(self.unit.is_some());
        // After the list, the fractions that do not fit in it.
        let mut place = 8 + 2 + count as u32 * 12 + 4;
        let mut tiff = b"II*\0\x08\0\0\0".to_vec();
        tiff.extend((count as u16).to_le_bytes());
        let mut entry = |tag: u16, kind: u16, value: u32| {
            tiff.extend(tag.to_le_bytes());
            tiff.extend(kind.to_le_bytes());
            tiff.extend(1u32.to_le_bytes());
            tiff.extend(value.to_le_bytes());
        };
        const SHORT: u16 = 3;
        const FRACTION: u16 = 5;
        // In the order of their numbers, as the format wants.
        if let Some(turn) = self.orientation {
            entry(ORIENTATION, SHORT, u32::from(turn));
        }
        for (tag, _) in RESOLUTIONS
            .iter()
            .zip(self.resolution)
            .filter(|one| one.1.is_some())
        {
            entry(*tag, FRACTION, place);
            place += 8;
        }
        if let Some(unit) = self.unit {
            entry(UNIT, SHORT, u32::from(unit));
        }
        tiff.extend([0; 4]);
        for (over, under) in self.resolution.into_iter().flatten() {
            tiff.extend(over.to_le_bytes());
            tiff.extend(under.to_le_bytes());
        }
        let length = (2 + EXIF.len() + tiff.len()) as u16;
        [&[0xff, 0xe1], &length.to_be_bytes()[..], EXIF, &tiff].concat()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEPT: Kept = Kept {
        orientation: Some(8),
        resolution: [Some((300, 1)), Some((1500, 10))],
        unit: Some(2),
    };

    #[test]
    fn what_is_not_a_whole_jpeg_is_refused_and_not_kept() {
        let whole = [
            &[0xff, 0xd8][..],
            &KEPT.segment(),
            &[0xff, 0xda, 0, 2, 1, 2, 3, 0xff, 0xd9],
        ]
        .concat();
        assert_eq!(without_details(&whole), Some(whole.clone()));
        for length in 0..whole.len() {
            assert_eq!(without_details(&whole[..length]), None, "{length}");
        }
        assert_eq!(without_details(b"\xff\xd8\x12\xff\xd9"), None);
    }

    #[test]
    fn how_to_turn_it_and_its_size_on_paper_are_found_in_both_orders() {
        let big = b"MM\0*\0\0\0\x08\0\x03\x01\x0f\0\x02\0\0\0\x01a\0\0\0\x01\x12\0\x03\0\0\0\x01\0\x03\0\0\
            \x01\x1a\0\x05\0\0\0\x01\0\0\0\x32\0\0\0\0\0\0\0\x48\0\0\0\x01";
        let kept = Kept::read(big).unwrap();
        assert_eq!(kept.orientation, Some(3));
        assert_eq!(kept.resolution, [Some((72, 1)), None]);
        for kept in [KEPT, kept, Kept::default()] {
            assert_eq!(Kept::read(&kept.segment()[10..]), Some(kept));
        }
        assert_eq!(Kept::read(b"II*\0\xff\xff\xff\xff"), None);
        let wrong = Kept {
            orientation: Some(9),
            ..KEPT
        };
        assert_eq!(
            Kept::read(&wrong.segment()[10..]).unwrap().orientation,
            None
        );
    }
}
