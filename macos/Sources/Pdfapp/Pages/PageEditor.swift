import Foundation
import PdfappCore

/// The document being put together with "organize": the files the pages come from and what was done to them.
@MainActor
final class PageEditor {
    /// The files, also those whose pages were all removed: undoing may bring them back.
    private(set) var sources: [DocumentItem]
    private(set) var edits: PageEdits
    /// Its own, so that leaving the pages and coming back finds everything as it was.
    let undo = UndoManager.oneChangeAtATime()

    /// Called after every change, with the pages that it moved or made, to select them.
    var onChange: ((Set<Int>) -> Void)?
    /// The pages of the last change, for a view that has to select them.
    private(set) var touched: Set<Int> = []

    init(sources: [DocumentItem]) {
        self.sources = sources
        edits = PageEdits(pageCounts: sources.map { $0.pageCount ?? 0 })
    }

    var pages: [GridPage] { edits.pages }

    /// Whether to say from which file each page comes.
    var isMixed: Bool { Set(pages.map(\.source)).count > 1 }

    // MARK: Changes

    func rotate(_ ids: Set<Int>, by angle: Int) {
        perform(.rotate(ids, by: angle), name: angle < 0 ? "app.pages.rotate-left" : "app.pages.rotate-right", select: ids)
    }

    func remove(_ ids: Set<Int>) { perform(.remove(ids), name: "app.pages.delete", select: []) }

    func move(_ ids: Set<Int>, to position: Int) {
        perform(.move(ids, to: position), name: "app.pages.move", select: ids)
    }

    /// Copies some pages, at a position or after the last of them.
    func duplicate(_ ids: Set<Int>, at position: Int? = nil) {
        guard let last = pages.lastIndex(where: { ids.contains($0.id) }) else { return }
        let copies = edits.copies(of: ids)
        perform(
            .insert(copies, at: position ?? last + 1), name: "app.pages.duplicate", select: Set(copies.map(\.id)))
    }

    /// Adds all the pages of some files, at a position or at the end.
    func insert(_ items: [DocumentItem], at position: Int?) {
        let new = items.flatMap { item in
            sources.append(item)
            return edits.newPages(source: sources.count - 1, count: item.pageCount ?? 0)
        }
        perform(.insert(new, at: position ?? pages.count), name: "app.pages.insert", select: Set(new.map(\.id)))
    }

    func reset() { perform(.reset, name: "app.pages.reset", select: []) }

    private func perform(_ change: PageChange, name: String, select ids: Set<Int>) {
        guard edits.perform(change) else { return }
        register(name: text(name)) { $0.goBack(name) }
        touched = ids
        onChange?(ids)
    }

    private func goBack(_ name: String) {
        let change = edits.changes[edits.done - 1]
        edits.undo()
        register(name: text(name)) { $0.goForward(name) }
        tell(change)
    }

    private func goForward(_ name: String) {
        let change = edits.changes[edits.done]
        edits.redo()
        register(name: text(name)) { $0.goBack(name) }
        tell(change)
    }

    /// After going back or forth: selects what has come back, or is where it was.
    private func tell(_ change: PageChange) {
        touched = change.pages.intersection(edits.pages.map(\.id))
        onChange?(touched)
    }

    private func register(name: String, _ run: @escaping @MainActor (PageEditor) -> Void) {
        undo.register(name, on: self, run)
    }

    // MARK: The result

    /// The files that are really used, and the pages as the engine wants them.
    var request: (files: [DocumentItem], pages: [PageRef]) {
        let used = Set(pages.map(\.source)).sorted()
        let places = Dictionary(uniqueKeysWithValues: used.enumerated().map { ($1, UInt32($0)) })
        let refs = pages.map {
            PageRef(source: places[$0.source]!, page: UInt32($0.page), rotate: UInt16($0.rotation))
        }
        return (used.map { sources[$0] }, refs)
    }

    /// Whether saving would give something different from the file there is already.
    var isWorthSaving: Bool { edits.isChanged || Set(edits.original.map(\.source)).count > 1 }
}

/// The pages chosen in one document for a tool that takes a range. The text in the options and the pages in the
/// grid are always the same thing: whichever changes, the other follows.
@MainActor
final class PageChooser {
    let item: DocumentItem
    let count: Int
    let form: OptionsForm
    /// The option with the range.
    private let key: String?
    private(set) var selection: PageSelection
    private var known: String?

    /// `nil` when the tool does not choose pages.
    init?(item: DocumentItem, form: OptionsForm) {
        guard let count = item.pageCount, !item.isImage else { return nil }
        let key = form.tool.options.first { if case .pageRange = $0.kind { true } else { false } }?.key
        guard key != nil else { return nil }
        self.item = item
        self.count = count
        self.form = form
        self.key = key
        selection = PageSelection(count: count)
        refresh()
    }

    /// Each part of the range is a file.
    var isSplitting: Bool { form.tool.id == "split" }

    /// The pages can be chosen now: with "every so many pages" there is nothing to choose.
    var isOpen: Bool { form.visible.contains { $0.key == key } }

    /// Reads again what is in the options.
    func refresh() {
        guard isOpen, let key else {
            if case .number(let size)? = form.value("every"), size > 0 {
                let parts = stride(from: 0, to: count, by: Int(clamping: size)).map { start in
                    start...min(start + Int(clamping: size) - 1, count - 1)
                }
                selection = PageSelection(count: count, parts: parts)
            } else {
                selection = PageSelection(count: count)
            }
            known = nil
            return
        }
        let typed = form.string(key)
        guard typed != known else { return }
        known = typed
        // While something wrong is being typed, nothing is chosen: the options say what to correct.
        let groups = try? readPageGroups(language: Texts.language, text: typed, pageCount: UInt32(count))
        // Not a new selection, or the cuts already made would be forgotten.
        let parts = (groups ?? []).map { Int($0.first)...Int($0.last) }
        if parts != selection.parts { selection = PageSelection(count: count, parts: parts) }
    }

    func choose(_ pages: IndexSet) { change { $0.choose(pages) } }
    func toggleCut(before page: Int) { change { $0.toggleCut(before: page) } }
    func divide(around pages: IndexSet) { change { $0.divide(around: pages) } }

    private func change(_ edit: (inout PageSelection) -> Void) {
        guard isOpen, let key else { return }
        var next = selection
        edit(&next)
        guard next != selection else { return }
        selection = next
        known = next.text
        form.set(key, .text(text: next.text))
    }

    /// How a page will be turned.
    func angle(of page: Int) -> Int {
        guard form.tool.id == "rotate", let angle = Int(form.string("angle")), let key else { return 0 }
        // No pages means all of them, but not while there is a mistake.
        let isEverything = form.string(key).trimmingCharacters(in: .whitespaces).isEmpty
        return isEverything || selection.part(of: page) != nil ? angle : 0
    }
}
