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
    /// the rest that it says about itself only the colors are kept, whatever is written here.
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

/// A JPEG with nothing but the picture: its pixels, its colors and how to turn it. `None` when it
/// is not a whole JPEG.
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
                if let Some(turn) = data.strip_prefix(EXIF).and_then(orientation) {
                    clean.extend(only_orientation(turn));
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

/// How to turn the picture, from 1 to 8.
fn orientation(tiff: &[u8]) -> Option<u8> {
    let is_little = tiff.starts_with(b"II");
    let bytes = |at: usize, count: usize| tiff.get(at..at.checked_add(count)?);
    let short = |at| {
        let pair = bytes(at, 2)?.try_into().ok()?;
        Some(match is_little {
            true => u16::from_le_bytes(pair),
            false => u16::from_be_bytes(pair),
        })
    };
    let four: [u8; 4] = bytes(4, 4)?.try_into().ok()?;
    let start = match is_little {
        true => u32::from_le_bytes(four),
        false => u32::from_be_bytes(four),
    } as usize;
    let entries = usize::from(short(start)?);
    let found = (0..entries)
        .map(|entry| start + 2 + entry * 12)
        .find(|&at| short(at) == Some(0x0112))?;
    let turn = u8::try_from(short(found + 8)?).ok()?;
    (1..=8).contains(&turn).then_some(turn)
}

fn only_orientation(turn: u8) -> Vec<u8> {
    let mut segment = vec![0xff, 0xe1, 0, 34];
    segment.extend(EXIF);
    // One entry: a short, once, and no other list after it.
    segment.extend(b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0");
    segment.extend([turn, 0, 0, 0, 0, 0, 0, 0]);
    segment
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_not_a_whole_jpeg_is_refused_and_not_kept() {
        let whole = [
            &[0xff, 0xd8][..],
            &only_orientation(8),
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
    fn the_orientation_is_found_in_both_orders() {
        let big = b"MM\0*\0\0\0\x08\0\x02\x01\x0f\0\x02\0\0\0\x01a\0\0\0\x01\x12\0\x03\0\0\0\x01\0\x03\0\0";
        assert_eq!(orientation(big), Some(3));
        assert_eq!(orientation(&only_orientation(5)[10..]), Some(5));
        assert_eq!(orientation(b"II*\0\xff\xff\xff\xff"), None);
        assert_eq!(orientation(&only_orientation(9)[10..]), None);
    }
}
