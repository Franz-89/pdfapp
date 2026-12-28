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

    /// The tools that match the search, those whose name answers best first. Those that answer equally well
    /// stay in their order. Without a search they are all there, as they are.
    static func found(_ tools: [Tool], search: String) -> [Tool] {
        let words = plain(search).split(whereSeparator: \.isWhitespace).map(String.init)
        guard !words.isEmpty else { return tools }
        return tools.filter { $0.matches(search) }.enumerated()
            .map { (rank: rank($0.element.name, words), place: $0.offset, tool: $0.element) }
            .sorted { ($0.rank, $0.place) < ($1.rank, $1.place) }
            .map(\.tool)
    }

    /// How well a name answers to the search, the smaller the better: it is what was typed, it starts with it,
    /// one of its words does, it has it inside, or only the description does.
    private static func rank(_ name: String, _ words: [String]) -> Int {
        let name = plain(name)
        let typed = words.joined(separator: " ")
        if name == typed { return 0 }
        if name.hasPrefix(typed) { return 1 }
        let startsAWord = name.indices.dropFirst().contains { place in
            let before = name[name.index(before: place)]
            return !before.isLetter && !before.isNumber && name[place...].hasPrefix(typed)
        }
        if startsAWord { return 2 }
        return words.allSatisfy(name.contains) ? 3 : 4
    }

    /// Without accents and capitals.
    static func plain(_ text: String) -> String {
        text.folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil)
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
        let place = Catalogue.plain("\(name) \(description)")
        return Catalogue.plain(search).split(whereSeparator: \.isWhitespace).allSatisfy(place.contains)
    }
}
