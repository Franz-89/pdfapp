//! The icons of the tools: those of the platform where there is one, otherwise ours, in `data`.

use pdfapp_core::ToolId;
use pdfapp_desk::editor::Tool;

/// Where the icons built into the program are.
pub const RESOURCES: &str = "/app/icons";

/// A tool without an icon does not compile.
pub fn of(tool: ToolId) -> &'static str {
    match tool {
        ToolId::Merge => "tool-merge-symbolic",
        ToolId::Split => "view-dual-symbolic",
        ToolId::Organize => "view-grid-symbolic",
        ToolId::Extract => "tool-extract-symbolic",
        ToolId::Rotate => "object-rotate-right-symbolic",
        ToolId::Compress => "tool-compress-symbolic",
        ToolId::ImagesToPdf => "tool-images-to-pdf-symbolic",
        ToolId::PdfToImages => "image-x-generic-symbolic",
        ToolId::Protect => LOCKED,
        ToolId::Unlock => "changes-allow-symbolic",
        ToolId::Repair => "tool-repair-symbolic",
        ToolId::Edit => "document-edit-symbolic",
    }
}

/// The same for the tools of the editor.
pub fn of_editor(tool: Tool) -> &'static str {
    match tool {
        Tool::Select => "edit-pointer-symbolic",
        Tool::Text => "insert-text-symbolic",
        Tool::Image => "insert-image-symbolic",
        Tool::Highlight => "edit-highlight-symbolic",
        Tool::Rectangle => "shape-rectangle-symbolic",
        Tool::Ellipse => "shape-ellipse-symbolic",
        Tool::Line => "shape-line-symbolic",
        Tool::Arrow => "shape-arrow-symbolic",
        Tool::Ink => "edit-ink-symbolic",
        Tool::Signature => SIGNED,
    }
}

pub const LOCKED: &str = "changes-prevent-symbolic";
pub const UNREADABLE: &str = "dialog-question-symbolic";
pub const WARNING: &str = "dialog-warning-symbolic";
pub const INFORMATION: &str = "dialog-information-symbolic";
pub const SIGNED: &str = "signature-symbolic";
