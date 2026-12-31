//! One file per tool.

mod compress;
mod edit;
mod extract;
mod images_to_pdf;
mod merge;
mod organize;
mod pdf_to_images;
mod protect;
pub(crate) mod repair;
mod rotate;
mod split;
mod unlock;

use pdfapp_core::ToolId;

use crate::run::Tool;

pub fn get(tool: ToolId) -> &'static dyn Tool {
    match tool {
        ToolId::Merge => &merge::Merge,
        ToolId::Split => &split::Split,
        ToolId::Organize => &organize::Organize,
        ToolId::Extract => &extract::Extract,
        ToolId::Rotate => &rotate::Rotate,
        ToolId::Compress => &compress::Compress,
        ToolId::ImagesToPdf => &images_to_pdf::ImagesToPdf,
        ToolId::PdfToImages => &pdf_to_images::PdfToImages,
        ToolId::Protect => &protect::Protect,
        ToolId::Unlock => &unlock::Unlock,
        ToolId::Repair => &repair::Repair,
        ToolId::Edit => &edit::Edit,
    }
}
