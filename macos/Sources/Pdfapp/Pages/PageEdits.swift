import Foundation

/// A page of the document being put together. A page used twice is there twice, each with its own `id`.
struct GridPage: Hashable, Identifiable {
    let id: Int
    /// Which of the files, from 0.
    let source: Int
    /// Which page of that file, from 0.
    let page: Int
    /// Clockwise degrees added to the page's own rotation: 0, 90, 180 or 270.
    var rotation = 0
}

/// One thing done to the pages. A new kind of change is a new case, with what it does in `apply`: undo, redo
/// and everything else work without knowing which kinds there are.
enum PageChange: Equatable {
    /// New pages, before the one that is now at a position.
    case insert([GridPage], at: Int)
    case remove(Set<Int>)
    /// Some pages, together and in their order, before the one that is now at a position.
    case move(Set<Int>, to: Int)
    /// Clockwise degrees, also negative.
    case rotate(Set<Int>, by: Int)
    /// Everything as it was at the beginning.
    case reset

    /// The pages it is about.
    var pages: Set<Int> {
        switch self {
        case .insert(let new, _): Set(new.map(\.id))
        case .remove(let ids), .move(let ids, _), .rotate(let ids, _): ids
        case .reset: []
        }
    }

    func apply(to pages: [GridPage], original: [GridPage]) -> [GridPage] {
        switch self {
        case .insert(let new, let position):
            let place = min(max(position, 0), pages.count)
            return Array(pages[..<place]) + new + Array(pages[place...])
        case .remove(let ids):
            return pages.filter { !ids.contains($0.id) }
        case .move(let ids, let position):
            let place = min(max(position, 0), pages.count)
            return pages[..<place].filter { !ids.contains($0.id) } + pages.filter { ids.contains($0.id) }
                + pages[place...].filter { !ids.contains($0.id) }
        case .rotate(let ids, let angle):
            return pages.map { page in
                guard ids.contains(page.id) else { return page }
                var turned = page
                turned.rotation = ((page.rotation + angle) % 360 + 360) % 360
                return turned
            }
        case .reset:
            return original
        }
    }
}

/// An open document and the list of what was done to it. The pages are always the original ones with the
/// changes applied, so undoing is going back along the list.
struct PageEdits {
    let original: [GridPage]
    private(set) var pages: [GridPage]
    /// Also those undone, until something else is done.
    private(set) var changes: [PageChange] = []
    /// How many of the changes are in `pages`.
    private(set) var done = 0
    /// The pages after some of the changes, every `stride`: undoing with thousands of changes on thousands of
    /// pages must not start from the beginning.
    private var checkpoints: [Int: [GridPage]] = [:]
    private var nextID: Int

    private static let stride = 50

    /// Every page of some files, one file after the other.
    init(pageCounts: [Int]) {
        var pages: [GridPage] = []
        for (source, count) in pageCounts.enumerated() {
            for page in 0..<count { pages.append(GridPage(id: pages.count, source: source, page: page)) }
        }
        original = pages
        self.pages = pages
        nextID = pages.count
    }

    var isChanged: Bool { pages != original }
    var canUndo: Bool { done > 0 }
    var canRedo: Bool { done < changes.count }

    /// Does something. Returns false, and remembers nothing, when it makes no difference.
    @discardableResult
    mutating func perform(_ change: PageChange) -> Bool {
        let next = change.apply(to: pages, original: original)
        guard next != pages else { return false }
        changes.removeSubrange(done...)
        checkpoints = checkpoints.filter { $0.key <= done }
        changes.append(change)
        done += 1
        pages = next
        if done % Self.stride == 0 { checkpoints[done] = next }
        return true
    }

    mutating func undo() {
        guard canUndo else { return }
        done -= 1
        let start = done / Self.stride * Self.stride
        pages = changes[start..<done].reduce(checkpoints[start] ?? original) { pages, change in
            change.apply(to: pages, original: original)
        }
    }

    mutating func redo() {
        guard canRedo else { return }
        pages = changes[done].apply(to: pages, original: original)
        done += 1
    }

    /// New pages, not yet in the document, taken from a file.
    mutating func newPages(source: Int, count: Int) -> [GridPage] {
        (0..<count).map { GridPage(id: takeID(), source: source, page: $0) }
    }

    /// Copies of some pages, in their order, not yet in the document.
    mutating func copies(of ids: Set<Int>) -> [GridPage] {
        pages.filter { ids.contains($0.id) }
            .map { GridPage(id: takeID(), source: $0.source, page: $0.page, rotation: $0.rotation) }
    }

    private mutating func takeID() -> Int {
        nextID += 1
        return nextID - 1
    }
}
