import Foundation
import PdfappCore

/// What one window is doing. The rules are in the desk, which is in Rust: here is who has to be told when
/// something changes, and the few things that only a Mac does.
@MainActor
final class Workspace {
    /// What changed, so that the views redraw only that.
    struct Change: OptionSet {
        let rawValue: Int
        static let stage = Change(rawValue: 1)
        /// Which files there are, or their order.
        static let files = Change(rawValue: 1 << 1)
        /// What is known of some file.
        static let details = Change(rawValue: 1 << 2)
        static let options = Change(rawValue: 1 << 3)
        static let progress = Change(rawValue: 1 << 4)
        static let tools = Change(rawValue: 1 << 5)
        /// The pages of the document being put together.
        static let pages = Change(rawValue: 1 << 6)
        /// Some pictures are ready: see `showDrawn`.
        static let previews = Change(rawValue: 1 << 7)
        /// Where the results go, also when another window chose it.
        static let destination = Change(rawValue: 1 << 8)
        /// Which pages of the grid are selected.
        static let pageSelection = Change(rawValue: 1 << 9)
        /// Something on the canvas, or around it.
        static let editor = Change(rawValue: 1 << 10)
        /// There is a question before leaving a document, or there is no longer.
        static let question = Change(rawValue: 1 << 11)
    }

    /// Only for reading: a command goes through `act`, which tells what it changed.
    private(set) var desk: Desk!
    /// The document in the editor of the pages. The same rule: its commands go through `edit`.
    private(set) var canvas: Canvas!
    let pictures = Pictures()

    private var observers: [(Change) -> Void] = []
    /// The pages whose pictures have just become ready, whatever their size.
    private(set) var drawn: Set<PageOfFile> = []

    struct PageOfFile: Hashable {
        let file: UInt32
        let page: UInt32
    }

    /// Called when some files cannot be used, with what to say.
    var onSkipped: ((String) -> Void)?
    /// The password of a file is needed to go on: see `Desk.passwordAskedFor`.
    var onQuestion: (() -> Void)?
    /// The answer to a password.
    var onPasswordTried: ((_ file: UInt32, _ isRight: Bool) -> Void)?

    init(app: DeskApp) {
        desk = app.openDesk(waker: MainWaker { [weak self] in self?.takeIn() })
        canvas = desk.canvas()
        pictures.desk = desk
    }

    /// Takes in what the background has found.
    func takeIn() { act { $0.pump() } }

    func observe(_ observer: @escaping (Change) -> Void) { observers.append(observer) }

    // MARK: Commands

    /// Does something with the desk, and tells what has changed.
    @discardableResult
    func act<Answer>(_ command: (Desk) -> Answer) -> Answer {
        let answer = command(desk)
        tell()
        return answer
    }

    /// Does something with the document in the editor, and tells what has changed.
    @discardableResult
    func edit<Answer>(_ command: (Canvas) -> Answer) -> Answer {
        let answer = command(canvas)
        tell()
        return answer
    }

    /// There is a document in the editor, and it is what the window shows.
    var isEditing: Bool { canvas.file() != nil }

    /// After every command, also when nothing on the pages has changed: a command can only ask for something, such as a
    /// signature. What answers one may cause another.
    private func tellEditorEvents() {
        while case let events = canvas.events(), !events.isEmpty { events.forEach { onEditorEvent?($0) } }
    }

    /// After every command, whoever gave it.
    var onTold: (() -> Void)?
    /// A closing that was asked for does not happen: the person has changed their mind, or it could not be saved.
    var onStay: (() -> Void)?

    /// Before what a person asks for: something may be written in a field, and not confirmed.
    var confirmTyped: () -> Void = {}

    /// What the editor wants the app to do or tell.
    var onEditorEvent: ((EditorEvent) -> Void)?

    /// How many `tell` are going on: a view that draws what is new may give a command of its own.
    private var telling = 0

    private func tell() {
        telling += 1
        defer { telling -= 1 }
        let news = desk.news()
        drawn = Set(news.drawn.map { PageOfFile(file: $0.file, page: $0.page) })
        let change = Change(news.changes)
        if !change.isEmpty { observers.forEach { $0(change) } }
        for event in news.events {
            switch event {
            case .skipped(let message): onSkipped?(message)
            case .passwordNeeded: onQuestion?()
            case .passwordTried(let file, let isRight): onPasswordTried?(file, isRight)
            case .canClose:
                let waiting = waiting
                (self.waiting, staying) = ([], [])
                waiting.forEach { $0() }
            }
        }
        if telling == 1 {
            onTold?()
            tellEditorEvents()
        }
        // The one outside may still have to say that the window can close.
        if telling == 1 { lookIfStaying() }
    }

    /// Gives a sheet its picture if it is one of those just drawn. One made for another size is better than nothing:
    /// the right one follows, because the cells ask again when their size changes.
    func showDrawn(_ request: PreviewRequest, on sheet: PageView) {
        guard drawn.contains(PageOfFile(file: request.file, page: request.page)),
            let image = pictures.image(request), image !== sheet.image
        else { return }
        sheet.received(image)
    }

    /// The grid tells which commands make sense now.
    func pageSelectionChanged() { observers.forEach { $0(.pageSelection) } }

    /// Adds the files at a position, or at the end. Folders give the files inside them, as Finder shows them: what
    /// looks like a file there, such as an app, is not opened. The desk leaves out the folders that are only linked,
    /// and says so.
    func add(_ urls: [URL], at position: Int? = nil) {
        let position = position.map(UInt32.init)
        guard urls.contains(where: \.hasDirectoryPath) else {
            return act { $0.addFiles(paths: urls.map(\.path), position: position) }
        }
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let files = urls.flatMap(Self.filesInside)
            DispatchQueue.main.async {
                MainActor.assumeIsolated { self?.act { $0.addFiles(paths: files.map(\.path), position: position) } }
            }
        }
    }

    nonisolated static func filesInside(_ url: URL) -> [URL] {
        guard url.hasDirectoryPath else { return [url] }
        let found = FileManager.default.enumerator(
            at: url, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles, .skipsPackageDescendants])
        let files = (found?.allObjects as? [URL] ?? []).filter { !$0.hasDirectoryPath }
        return files.sorted { $0.path.localizedStandardCompare($1.path) == .orderedAscending }
    }

    private var waiting: [() -> Void] = []
    /// Who was waiting is told that the window stays open.
    private var staying: [() -> Void] = []
    private var isLeaving = false

    /// Stops the job, if there is one, and calls back when it is really over, with its temporary files removed. A
    /// program that never answers is waited for only some seconds. What was added to a document and not saved is asked
    /// about first: `stayed` is called when the person changes their mind, or it cannot be saved.
    func stop(then done: @escaping () -> Void, stayed: @escaping () -> Void = {}) {
        confirmTyped()
        waiting.append(done)
        staying.append(stayed)
        act { $0.close() }
    }

    private func lookIfStaying() {
        let wasLeaving = isLeaving
        isLeaving = desk.isLeaving()
        guard wasLeaving, !isLeaving, !waiting.isEmpty else { return }
        let staying = staying
        (waiting, self.staying) = ([], [])
        staying.forEach { $0() }
        onStay?()
    }

    // MARK: Undo

    /// What the Edit menu shows and does: always what the desk says.
    private(set) lazy var undo: UndoManager = DeskUndo(self)
}

extension Workspace.Change {
    init(_ changes: Changes) {
        let all: [(Bool, Workspace.Change)] = [
            (changes.stage, .stage), (changes.files, .files), (changes.details, .details),
            (changes.options, .options), (changes.progress, .progress), (changes.tools, .tools),
            (changes.pages, .pages), (changes.previews, .previews), (changes.destination, .destination),
            (changes.editor, .editor), (changes.question, .question),
        ]
        self = all.reduce(into: []) { if $1.0 { $0.insert($1.1) } }
    }
}

/// The changes to undo are in the desk: nothing is registered here. AppKit asks for the names whenever it shows
/// the menu.
private final class DeskUndo: UndoManager {
    private weak var workspace: Workspace?

    init(_ workspace: Workspace) {
        self.workspace = workspace
        super.init()
    }

    private func name(_ read: @MainActor (Desk) -> String?) -> String? {
        MainActor.assumeIsolated { workspace.flatMap { read($0.desk) } }
    }

    private func act(_ command: @MainActor (Desk) -> Void) {
        MainActor.assumeIsolated { workspace?.act { command($0) } }
    }

    override var canUndo: Bool { name { $0.undoName() } != nil }
    override var canRedo: Bool { name { $0.redoName() } != nil }
    override var undoActionName: String { name { $0.undoName() } ?? "" }
    override var redoActionName: String { name { $0.redoName() } ?? "" }
    override var undoMenuItemTitle: String { canUndo ? undoMenuTitle(forUndoActionName: undoActionName) : super.undoMenuItemTitle }
    override var redoMenuItemTitle: String { canRedo ? redoMenuTitle(forUndoActionName: redoActionName) : super.redoMenuItemTitle }
    override func undo() { act { $0.undo() } }
    override func redo() { act { $0.redo() } }
}

// MARK: What the desk says, as AppKit wants it

extension Desk {
    /// The files on the desk: the results take the place of the originals.
    var files: [DeskFile] { shown().compactMap { file(id: $0) } }
}

extension DeskFile {
    var url: URL { URL(fileURLWithPath: path) }

    /// The name as Finder shows it: it may hide how it ends.
    var displayName: String { FileManager.default.displayName(atPath: path) }
}

extension PageSize {
    var cgSize: CGSize { CGSize(width: CGFloat(width), height: CGFloat(height)) }
}

extension PageGrid {
    /// A document is being put together. Otherwise some pages are chosen in a file.
    var isArranging: Bool {
        if case .arranged = set { true } else { false }
    }
}
