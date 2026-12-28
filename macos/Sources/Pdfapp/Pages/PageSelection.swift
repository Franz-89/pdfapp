import Foundation

/// The pages chosen in one document, for a tool that asks for a range such as `1-3, 5`: the same thing seen as
/// text and as pages. For "split" each part between commas is a file, so it also knows where the document is cut.
struct PageSelection: Equatable {
    let count: Int
    /// The parts, from 0, in the order in which they are written.
    private(set) var parts: [ClosedRange<Int>]
    /// The pages before which there is a cut. They stay when the pages around them are no longer chosen.
    private var cuts: Set<Int> = []

    init(count: Int, parts: [ClosedRange<Int>] = []) {
        self.count = count
        self.parts = parts
        for part in parts where part.lowerBound > 0 && parts.contains(where: { $0.upperBound == part.lowerBound - 1 }) {
            cuts.insert(part.lowerBound)
        }
    }

    var pages: IndexSet { parts.reduce(into: IndexSet()) { $0.insert(integersIn: $1) } }

    /// The part with this page, from 0. The first, when there is more than one.
    func part(of page: Int) -> Int? { parts.firstIndex { $0.contains(page) } }

    /// Chooses exactly these pages. Those next to each other make one part, unless there is a cut.
    mutating func choose(_ pages: IndexSet) {
        parts = pages.rangeView.flatMap { run -> [ClosedRange<Int>] in
            let edges = [run.lowerBound] + cuts.filter { $0 > run.lowerBound && $0 < run.upperBound }.sorted() + [run.upperBound]
            return zip(edges, edges.dropFirst()).map { $0...($1 - 1) }
        }
    }

    /// Whether the document is cut between this page and the one before.
    func isCut(before page: Int) -> Bool {
        guard let part = part(of: page), page > 0 else { return false }
        return parts[part].lowerBound == page && self.part(of: page - 1) != nil
    }

    /// Cuts or joins again between this page and the one before. With no page chosen it is about all of them.
    mutating func toggleCut(before page: Int) {
        guard page > 0, page < count else { return }
        let chosen = pages.isEmpty ? IndexSet(integersIn: 0..<count) : pages
        if isCut(before: page) { cuts.remove(page) } else { cuts.insert(page) }
        choose(chosen)
    }

    /// Makes one file of some pages next to each other, and others of what is before and after.
    mutating func divide(around chosen: IndexSet) {
        guard let first = chosen.first, let last = chosen.last else { return }
        for edge in [first, last + 1] where edge > 0 && edge < count { cuts.insert(edge) }
        choose(IndexSet(integersIn: 0..<count))
    }

    /// As a person would write it.
    var text: String {
        parts.map { $0.count == 1 ? "\($0.lowerBound + 1)" : "\($0.lowerBound + 1)-\($0.upperBound + 1)" }
            .joined(separator: ", ")
    }
}
