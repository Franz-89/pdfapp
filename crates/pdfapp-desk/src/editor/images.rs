//! The images added to a document, and what is copied with them.
//!
//! Each image is a file of ours in a temporary folder, made when it is added: what the person does
//! later to their own file does not change the document, and a photo of a kind that PDFs do not have
//! is already converted.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use pdfapp_core::{Bitmap, ErrorCode, InputFile, PdfError, ToolId};
use pdfapp_page::{EditList, ImageRef, MAX_JSON, Object, Size};

use super::tiles::Picture;
use crate::item::{display_name, guarded};
use crate::photos;
use crate::private::PrivateFolder;
use crate::service::Service;

/// An image in our own file, whole, and a picture of it to show, which can be smaller.
pub struct Image {
    pub(crate) path: PathBuf,
    /// The file goes with the last one who has it.
    _folder: PrivateFolder,
    /// On paper, in points.
    pub(crate) size: Size,
    pub(crate) shown: Arc<Picture>,
}

impl Image {
    /// One whose file is made here.
    pub(super) fn made(path: PathBuf, folder: PrivateFolder, size: Size, shown: Bitmap) -> Image {
        Image {
            path,
            _folder: folder,
            size,
            shown: Picture::new(shown),
        }
    }
}

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Image({:?})", self.shown.bitmap)
    }
}

pub(crate) enum Source {
    File(PathBuf),
    /// As a system gives it when an image is pasted.
    Bytes(Vec<u8>),
}

/// Why an image cannot be used, and its name when it has one.
#[derive(Debug)]
pub(crate) struct NotLoaded {
    pub name: Option<String>,
    pub error: PdfError,
}

/// The longest side of a picture to show. What is saved is the whole image.
const LARGEST: u32 = 2048;
const SMALLEST: u32 = 256;
/// What the pictures of a document should take. Those that come after are smaller.
const ROOM: usize = 192 << 20;

/// How large the next picture can be, when the others take so many bytes.
pub(crate) fn size_to_show(taken: usize) -> u32 {
    let left = ROOM.saturating_sub(taken);
    let mut side = LARGEST;
    while side > SMALLEST && (side as usize).pow(2) * 4 > left / 2 {
        side /= 2;
    }
    side
}

/// Copies the image, looks at it and draws it. Blocks.
pub(crate) fn load(
    service: &dyn Service,
    source: Source,
    longest: u32,
) -> Result<Arc<Image>, NotLoaded> {
    let name = match &source {
        Source::File(path) => Some(display_name(path)),
        Source::Bytes(_) => None,
    };
    guarded(|| load_one(service, source, longest)).map_err(|error| NotLoaded { name, error })
}

fn load_one(service: &dyn Service, source: Source, longest: u32) -> Result<Arc<Image>, PdfError> {
    let writing = |error: std::io::Error| PdfError::writing(&error);
    let folder = PrivateFolder::new().map_err(writing)?;
    let inside = folder.path().join("image");
    fs::create_dir(&inside).map_err(writing)?;
    let path = match source {
        Source::File(path) => {
            let is_image = ToolId::ImagesToPdf.spec().accepts.path(&path);
            let is_photo = service.photos().is_some() && photos::is_photo(&path);
            if !is_image && !is_photo {
                return Err(PdfError::new(ErrorCode::UnsupportedImage, "by its name"));
            }
            if is_photo {
                photos::readable(service, &path, &inside)?
            } else {
                let copy = inside.join(path.file_name().unwrap_or_default());
                fs::copy(&path, &copy).map_err(|error| PdfError::reading(&error))?;
                copy
            }
        }
        Source::Bytes(bytes) => {
            let name = name_for(&bytes)
                .ok_or_else(|| PdfError::new(ErrorCode::UnsupportedImage, "by its start"))?;
            let path = inside.join(name);
            fs::write(&path, bytes).map_err(writing)?;
            if photos::is_photo(&path) {
                if service.photos().is_none() {
                    return Err(PdfError::new(ErrorCode::UnsupportedImage, "a photo"));
                }
                photos::readable(service, &path, &inside)?
            } else {
                path
            }
        }
    };
    let input = InputFile::new(&path);
    let page = service.inspect(&input)?.pages.first().copied();
    let page = page.ok_or_else(|| PdfError::internal("an image without a size"))?;
    let shown = service.picture(&input, longest)?;
    Ok(Arc::new(Image {
        path,
        _folder: folder,
        size: Size::new(
            f64::from(page.width).max(1.0),
            f64::from(page.height).max(1.0),
        ),
        shown: Picture::new(shown),
    }))
}

/// By the first bytes: a system does not always say the kind.
fn name_for(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG") {
        Some("image.png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image.jpg")
    } else if bytes.get(4..8) == Some(b"ftyp") {
        Some("image.heic")
    } else {
        None
    }
}

/// Some objects with their images: what is copied, and a signature. A clone is the same.
///
/// Inside a program pass it on as it is. For the clipboard of the system, and to keep it in a file,
/// it becomes bytes: [`Clip::to_bytes`].
#[derive(Clone, Debug)]
pub struct Clip(Arc<Contents>);

#[derive(Debug)]
struct Contents {
    objects: Vec<Object>,
    /// Those that the objects speak of.
    images: Vec<Arc<Image>>,
    /// The only image was drawn by the engine: see [`Clip::png`].
    is_copied: bool,
}

const START: &[u8] = b"pdfapp objects 1\n";
/// Larger ones are not read. The images are most of it.
const MOST: usize = 1 << 30;
const MOST_IMAGES: usize = 1000;

impl Clip {
    /// The type to give to the bytes in the clipboard of a system.
    pub const TYPE: &'static str = "application/x-pdfapp-objects";

    /// `image` finds the one that an object speaks of.
    pub(crate) fn new(
        objects: Vec<Object>,
        image: impl Fn(ImageRef) -> Option<Arc<Image>>,
    ) -> Clip {
        let (objects, images) = with_only_used(objects, image);
        Clip(Arc::new(Contents {
            objects,
            images,
            is_copied: false,
        }))
    }

    /// An image of a document, in the picture that the engine has made of it.
    pub(crate) fn copied(object: Object, image: Arc<Image>) -> Clip {
        Clip(Arc::new(Contents {
            objects: vec![object],
            images: vec![image],
            is_copied: true,
        }))
    }

    pub(crate) fn objects(&self) -> &[Object] {
        &self.0.objects
    }

    pub(crate) fn images(&self) -> &[Arc<Image>] {
        &self.0.images
    }

    /// What it says, for a program that takes only text.
    pub fn text(&self) -> String {
        let texts = self.0.objects.iter().filter_map(|object| {
            let pdfapp_page::Content::Text(text) = &object.content else {
                return None;
            };
            Some(text.text.as_str())
        });
        texts.collect::<Vec<_>>().join("\n")
    }

    /// An image copied from the document, with all its pixels, in a PNG that is there as long as the clip: for a
    /// program that takes only a picture. `None` for an image that the person has added, because its file can
    /// have more than what they see, such as the place where a photograph was taken: then there is
    /// [`Clip::picture`].
    pub fn png(&self) -> Option<&Path> {
        let only = self.images().first().filter(|_| self.0.is_copied);
        only.map(|image| &*image.path)
    }

    /// When it is only an image: for a program that takes only a picture, with what is transparent in it. A large
    /// one has fewer pixels here than in its file: see [`Clip::png`].
    pub fn picture(&self) -> Option<&Arc<Picture>> {
        let [only] = self.objects() else { return None };
        let ImageRef(place) = only.content.image()?;
        self.images().get(place as usize).map(|image| &image.shown)
    }

    /// Reads the files of the images: not on the thread of the interface when there are some.
    pub fn to_bytes(&self) -> std::io::Result<Vec<u8>> {
        let list = EditList::new(self.0.objects.clone());
        let json = serde_json::to_vec(&list)?;
        let mut bytes = START.to_vec();
        let mut add = |part: &[u8]| {
            bytes.extend((part.len() as u64).to_le_bytes());
            bytes.extend(part);
        };
        add(&json);
        for image in &self.0.images {
            add(&fs::read(&image.path)?);
        }
        Ok(bytes)
    }

    /// Reads what [`Clip::to_bytes`] wrote, which anybody can have changed meanwhile. Blocks.
    pub(crate) fn from_bytes(service: &dyn Service, bytes: &[u8]) -> Option<Clip> {
        let mut rest = bytes.strip_prefix(START).filter(|_| bytes.len() <= MOST)?;
        let mut parts: Vec<&[u8]> = Vec::new();
        while !rest.is_empty() {
            let (length, after) = rest.split_first_chunk::<8>()?;
            let length = usize::try_from(u64::from_le_bytes(*length)).ok()?;
            let (part, after) = after.split_at_checked(length)?;
            if parts.len() > MOST_IMAGES {
                return None;
            }
            parts.push(part);
            rest = after;
        }
        let (json, files) = parts.split_first()?;
        if json.len() > MAX_JSON {
            return None;
        }
        let list: EditList = serde_json::from_slice(json).ok()?;
        list.validate_images(files.len()).ok()?;
        let mut taken = 0;
        let mut images = Vec::new();
        for file in files {
            let source = Source::Bytes(file.to_vec());
            let image = load(service, source, size_to_show(taken)).ok()?;
            taken += image.shown.bitmap.rgba.len();
            images.push(image);
        }
        Some(Clip(Arc::new(Contents {
            objects: list.objects,
            images,
            is_copied: false,
        })))
    }
}

/// The objects with their images numbered again, without those that nobody uses. An object whose
/// image is not there is left out.
pub(crate) fn with_only_used(
    objects: Vec<Object>,
    image: impl Fn(ImageRef) -> Option<Arc<Image>>,
) -> (Vec<Object>, Vec<Arc<Image>>) {
    let mut images: Vec<Arc<Image>> = Vec::new();
    let mut kept = Vec::with_capacity(objects.len());
    for mut object in objects {
        if let Some(old) = object.content.image() {
            let Some(found) = image(old) else { continue };
            set_image(&mut object, numbered(&mut images, &found));
        }
        kept.push(object);
    }
    (kept, images)
}

/// The number of an image in a list, where it is put if it is not there.
pub(crate) fn numbered(images: &mut Vec<Arc<Image>>, image: &Arc<Image>) -> ImageRef {
    let place = images.iter().position(|other| Arc::ptr_eq(other, image));
    let place = place.unwrap_or_else(|| {
        images.push(image.clone());
        images.len() - 1
    });
    ImageRef(place as u32)
}

pub(crate) fn set_image(object: &mut Object, to: ImageRef) {
    use pdfapp_page::{Content, Signature};
    if let Content::Image(image) | Content::Signature(Signature::Image(image)) = &mut object.content
    {
        *image = to;
    }
}

/// Writes a file that only this user can read, whole or not at all. On Windows the folder of the
/// settings is already only for the user.
pub(crate) fn write_private(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let folder = file.parent().unwrap_or(Path::new(""));
    fs::create_dir_all(folder)?;
    // It is made only for the user.
    let mut new = tempfile::NamedTempFile::new_in(folder)?;
    new.write_all(bytes)?;
    new.persist(file).map_err(|error| error.error)?;
    Ok(())
}
