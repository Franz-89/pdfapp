//! The photos that macOS reads and the engine does not.

use std::path::Path;
use std::sync::Arc;

use pdfapp_core::{ErrorCode, PdfError};
use pdfapp_desk::PhotoConverter;

use crate::records::path;
use crate::{Bitmap, PageSize};

/// Why a photo cannot be read.
#[derive(Clone, Debug, thiserror::Error, uniffi::Error)]
pub enum PhotoError {
    #[error("the photo cannot be read")]
    Damaged,
    #[error("the result cannot be written")]
    CannotWrite,
}

impl From<uniffi::UnexpectedUniFFICallbackError> for PhotoError {
    fn from(_: uniffi::UnexpectedUniFFICallbackError) -> PhotoError {
        PhotoError::Damaged
    }
}

impl From<PhotoError> for PdfError {
    fn from(error: PhotoError) -> PdfError {
        match error {
            PhotoError::Damaged => PdfError::new(ErrorCode::DamagedImage, "macOS cannot read it"),
            PhotoError::CannotWrite => PdfError::writing(&std::io::Error::other("a photo")),
        }
    }
}

/// Reads HEIC and HEIF photos with macOS. Every method blocks, and is called away from the main
/// thread, from several threads at once.
#[uniffi::export(with_foreign)]
pub trait PhotoReader: Send + Sync {
    /// How large the photo is as displayed. Only its shape matters.
    fn size(&self, photo: String) -> Result<PageSize, PhotoError>;
    /// Draws the photo as displayed, with the longest side of `max_pixels`.
    fn draw(&self, photo: String, max_pixels: u32) -> Result<Bitmap, PhotoError>;
    /// Writes the photo in a new file, as JPEG. Where it was taken is removed afterwards.
    fn convert(&self, photo: String, jpeg: String) -> Result<(), PhotoError>;
}

pub(crate) struct Photos(pub Arc<dyn PhotoReader>);

impl PhotoConverter for Photos {
    fn size(&self, photo: &Path) -> Result<pdfapp_core::PageSize, PdfError> {
        let size = self.0.size(path(photo))?;
        Ok(pdfapp_core::PageSize {
            width: size.width,
            height: size.height,
        })
    }

    fn draw(&self, photo: &Path, max_px: u32) -> Result<pdfapp_core::Bitmap, PdfError> {
        let Bitmap {
            width,
            height,
            rgba,
        } = self.0.draw(path(photo), max_px)?;
        // The pixels are read by their place.
        if rgba.len() as u64 != u64::from(width) * u64::from(height) * 4 {
            return Err(PdfError::internal("a photo of the wrong size"));
        }
        Ok(pdfapp_core::Bitmap {
            width,
            height,
            rgba,
        })
    }

    fn convert(&self, photo: &Path, jpeg: &Path) -> Result<(), PdfError> {
        Ok(self.0.convert(path(photo), path(jpeg))?)
    }
}
