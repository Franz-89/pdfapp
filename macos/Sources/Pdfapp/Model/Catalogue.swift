import Foundation
import PdfappCore

/// What the Mac app adds to the catalogue of the core: a symbol for each tool and the groups in the list.
/// A tool missing here still appears, with a plain symbol and in the last group.
enum Catalogue {
    static let tools = PdfappCore.tools(language: Texts.language)

    static func tool(_ id: String) -> Tool? {
        tools.first { $0.id == id }
    }

    struct Group: Equatable {
        let title: String
        let tools: [Tool]
    }

    private static let groups: [(title: String, ids: [String])] = [
        ("app.group.pages", ["merge", "split", "organize", "extract", "rotate"]),
        ("app.group.files", ["compress", "images-to-pdf", "pdf-to-images"]),
        ("app.group.safety", ["protect", "unlock", "repair"]),
    ]

    /// The tools that match, in groups. Empty groups are left out.
    static func grouped(_ tools: [Tool]) -> [Group] {
        let known = Set(groups.dropLast().flatMap(\.ids))
        return groups.enumerated().compactMap { index, group in
            let isLast = index == groups.count - 1
            let members = tools.filter { group.ids.contains($0.id) || (isLast && !known.contains($0.id)) }
            return members.isEmpty ? nil : Group(title: text(group.title), tools: members)
        }
    }

    static func symbol(for id: String) -> String {
        symbols[id] ?? "doc"
    }

    static let symbols = [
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

    /// Tools whose results are not PDFs: what they do says nothing about a signature.
    static let withoutPdfResults: Set<String> = ["pdf-to-images"]
}

extension Tool {
    func accepts(_ url: URL) -> Bool {
        // The system turns these photos into JPEG before the engine sees them.
        toolAccepts(tool: id, path: url.path) || (acceptsImages && Photos.needsConversion(url))
    }

    /// Whether the tool answers to what was typed in the search field: every word must be in its name or
    /// description, whatever the accents and the capitals.
    func matches(_ search: String) -> Bool {
        let place = "\(name) \(description)"
        return search.split(separator: " ").allSatisfy { word in
            place.range(of: word, options: [.caseInsensitive, .diacriticInsensitive]) != nil
        }
    }
}
