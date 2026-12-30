import PdfappCore

/// What the Mac app adds to the tools: a symbol for each. One missing here has a plain symbol.
enum Catalogue {
    /// All of them, for the menu. Those that can be used now are in `Desk.offeredTools`.
    static let tools = allTools(language: Texts.language)

    /// It has a canvas of its own: see `EditorController`.
    static let edit = editTool(language: Texts.language)

    static func symbol(for id: String) -> String {
        symbols[id] ?? "doc"
    }

    static let symbols = [
        "edit": "square.and.pencil",
        "merge": "square.stack.3d.up",
        "split": "rectangle.split.2x1",
        "organize": "square.grid.2x2",
        "extract": "doc.badge.arrow.up",
        "rotate": "rotate.right",
        "compress": "arrow.down.right.and.arrow.up.left",
        "images-to-pdf": "photo.on.rectangle",
        "pdf-to-images": "photo",
        "protect": "lock",
        "unlock": "lock.open",
        "repair": "bandage",
    ]
}
