import Foundation
import PdfappCore

/// What one window is doing: the files on its desk, the tool chosen, the job and its results.
@MainActor
final class Workspace {
    enum Stage: Equatable {
        /// Choosing a tool, with or without files.
        case tools
        /// A tool is chosen: its options.
        case options
        case running
        case results
    }

    /// What changed, so that the views redraw only that.
    struct Change: OptionSet {
        let rawValue: Int
        static let stage = Change(rawValue: 1)
        /// Which files there are, or their order.
        static let files = Change(rawValue: 2)
        /// What is known of some file.
        static let details = Change(rawValue: 4)
        static let options = Change(rawValue: 8)
        static let progress = Change(rawValue: 16)
        static let tools = Change(rawValue: 32)
        /// The pages in the grid, or which of them are chosen.
        static let pages = Change(rawValue: 64)
        /// Which pages of the grid are selected.
        static let pageSelection = Change(rawValue: 128)
    }

    /// Something to know before starting.
    struct Advice: Equatable {
        enum Kind { case failed, locked, damaged, signed, passwordLost }
        let kind: Kind
        let message: String
    }

    let service: PdfService
    let executor: Executor
    let preferences: Preferences

    private(set) var stage: Stage = .tools
    private(set) var files: [DocumentItem] = []
    private(set) var results: [DocumentItem] = []
    private(set) var tool: Tool?
    private(set) var form: OptionsForm?
    private(set) var summary: Summary?
    /// From 0 to 1.
    private(set) var progress = 0.0
    /// Why the job could not start.
    private(set) var startFailure: String?

    private var observers: [(Change) -> Void] = []
    private var job: RunningJob?
    private var outcomes: [Outcome] = []
    private var isStopping = false
    /// The same, for the work done before the job, away from the main thread.
    private var stopping = Flag()
    /// Tells the events of this job from late ones of another.
    private var run = 0

    init(service: PdfService, executor: Executor, preferences: Preferences) {
        self.service = service
        self.executor = executor
        self.preferences = preferences
    }

    func observe(_ observer: @escaping (Change) -> Void) { observers.append(observer) }

    private func changed(_ change: Change) {
        if !change.isDisjoint(with: [.stage, .files, .details, .options]) { updatePages() }
        observers.forEach { $0(change) }
    }

    /// The files on the desk: the results take the place of the originals.
    var shown: [DocumentItem] { stage == .results ? results : files }

    // MARK: Tools

    var search = "" {
        didSet { if search != oldValue { changed(.tools) } }
    }

    /// Whether something is typed to look for a tool.
    var isSearching: Bool { !search.allSatisfy(\.isWhitespace) }

    /// The tools that take all the files on the desk and match the search, the best first.
    var offeredTools: [Tool] {
        // One file for each kind is enough: there may be thousands, and this is asked at every key pressed.
        let kinds = Dictionary(files.map { ($0.url.pathExtension.lowercased(), $0.url) }) { first, _ in first }
        let taking = Catalogue.tools.filter { tool in kinds.values.allSatisfy(tool.accepts) }
        return Catalogue.found(taking, search: search)
    }

    func choose(_ tool: Tool) {
        guard stage != .running else { return }
        if stage == .results { files.forEach { $0.jobFailure = nil } }
        // Changing tool from the menu can leave files that the new one does not take.
        let kept = files.filter { tool.accepts($0.url) }
        let left = files.count - kept.count
        files = kept
        self.tool = tool
        startFailure = nil
        let form = OptionsForm(tool: tool, saved: preferences.options(for: tool))
        form.onChange = { [weak self] in
            self?.startFailure = nil
            self?.changed(.options)
        }
        self.form = form
        stage = .options
        let staying = Set(kept.map(\.id))
        untold?.files.removeAll { !staying.contains($0.id) }
        tellChanges()
        changed([.stage, .files, .options])
        if left > 0 {
            undo.removeAllActions()
            onSkipped?(counted("app.skipped", left))
        }
        lookAgain()
    }

    /// One step back: from the results to the options, from the options to the tools.
    func goBack() {
        switch stage {
        case .tools, .running: return
        case .results:
            files.forEach { $0.jobFailure = nil }
            results = []
            summary = nil
            stage = .options
        case .options:
            tool = nil
            form = nil
            stage = .tools
        }
        changed([.stage, .files, .options, .tools])
    }

    /// The results become the files for another tool.
    func continueWithResults() {
        guard stage == .results, let created = summary?.created, !created.isEmpty else { return }
        // Not the originals that failed: they may be beside the results.
        let new = Set(created)
        files = results.filter { new.contains($0.url) }
        untold = nil
        undo.removeAllActions()
        dropArranged()
        results = []
        summary = nil
        tool = nil
        form = nil
        search = ""
        stage = .tools
        changed([.stage, .files, .tools])
    }

    /// Searching while a tool is chosen is looking for the next one: for the results, if there are any.
    func lookForAnotherTool() {
        if stage == .results, summary?.created.isEmpty == false { return continueWithResults() }
        if stage == .results { goBack() }
        if stage == .options { goBack() }
    }

    // MARK: Single pages

    /// The pages being put together. It stays when going back to the tools or to the results, to go on from
    /// there.
    private var arranged: (editor: PageEditor, files: [UUID])?

    /// The document being put together, while a tool that does it is chosen and every file can be read.
    private(set) var pageEditor: PageEditor?

    /// The pages of the only document there is, while a tool that takes a range of pages is chosen.
    private(set) var pageChooser: PageChooser?
    /// The choice that is not on screen, to find it again with its undo, as when coming back from the results.
    private var restingChooser: PageChooser?

    private func restChooser() {
        restingChooser = pageChooser ?? restingChooser
        pageChooser = nil
    }

    /// Files are being opened, to take their pages.
    private(set) var isInserting = false
    /// What was added meanwhile, and before which page.
    private var toInsert: [(urls: [URL], next: Int?)] = []

    private func updatePages() {
        // During the job the pages stay as they are, to be looked at.
        guard stage != .running, !isReopening else { return }
        guard stage == .options, let tool, let form else {
            pageEditor = nil
            restChooser()
            return
        }
        let readable = files.filter { $0.pageCount != nil }
        let isSettled = !readable.isEmpty && !isChecking && lockedFiles.isEmpty
        let list = tool.options.first { $0.kind == .pageList }

        if let list, isSettled {
            let ids = readable.map(\.id)
            if arranged?.files != ids {
                dropArranged()
                let editor = PageEditor(sources: readable)
                editor.onChange = { [weak self] _ in self?.pagesChanged() }
                arranged = (editor, ids)
            }
            pageEditor = arranged?.editor
            if let pageEditor {
                // This is not the person changing an option: what they were told still holds.
                let failure = startFailure
                form.set(list.key, .pages(pages: pageEditor.request.pages))
                startFailure = failure
            }
        } else {
            pageEditor = nil
        }

        if list == nil, isSettled, files.count == 1 {
            let known = pageChooser ?? restingChooser
            restingChooser = nil
            if let known, known.item === files[0], known.form === form, known.count == files[0].pageCount {
                pageChooser = known
                known.refresh()
            } else {
                pageChooser = PageChooser(item: files[0], form: form)
            }
        } else {
            restChooser()
        }
    }

    /// The grid tells which commands make sense now.
    func pageSelectionChanged() { changed(.pageSelection) }

    private func pagesChanged() {
        startFailure = nil
        changed([.pages, .options])
    }

    /// Asks for the password of a file whose pages are wanted. Without it the file is left out.
    var onLocked: ((DocumentItem, @escaping @MainActor (Bool) -> Void) -> Void)?

    /// Puts all the pages of some PDFs and images among those in the grid.
    private func insertPages(of urls: [URL], at position: Int?) {
        guard let editor = pageEditor else { return }
        // The place is remembered by the page that follows: other pages may move before these are ready.
        let next = position.flatMap { editor.pages.indices.contains($0) ? editor.pages[$0].id : nil }
        toInsert.append((urls, next))
        if !isInserting { insertNext() }
    }

    private func insertNext() {
        guard let editor = pageEditor, !toInsert.isEmpty else { return toInsert.removeAll() }
        let (urls, next) = toInsert.removeFirst()
        let service = service
        isInserting = true
        changed(.options)
        let accepted = urls.filter(canAdd)
        if accepted.count < urls.count { onSkipped?(counted("app.skipped", urls.count - accepted.count)) }
        executor.background({
            accepted.map { url in
                Result {
                    guard url.pathExtension.lowercased() != "pdf" else { return (url, nil as PrivateFolder?) }
                    let page = try Photos.page(from: url, with: service)
                    return (page.url, page.folder)
                }
            }
        }) { [weak self] result in
            var items: [DocumentItem] = []
            for (original, made) in zip(accepted, (try? result.get()) ?? []) {
                switch made {
                case .success((let url, let folder)):
                    items.append(DocumentItem(url: url, origin: folder == nil ? nil : original, folder: folder))
                case .failure(let error):
                    self?.onSkipped?("\(original.lastPathComponent): \(error.failure.message)")
                }
            }
            self?.admit(items[...], ready: []) { ready in
                guard let self else { return }
                self.isInserting = false
                // Meanwhile another tool may have been chosen.
                if self.pageEditor === editor {
                    editor.insert(ready, at: next.flatMap { id in editor.pages.firstIndex { $0.id == id } })
                }
                self.changed([.pages, .options])
                self.insertNext()
            }
        }
    }

    /// Opens some files one after the other, asking for the passwords that are needed.
    private func admit(
        _ items: ArraySlice<DocumentItem>, ready: [DocumentItem],
        then done: @escaping @MainActor ([DocumentItem]) -> Void
    ) {
        guard let item = items.first else { return done(ready) }
        let rest = items.dropFirst()
        open(item) { [weak self] in
            guard let self else { return }
            switch item.state {
            case .locked:
                guard let onLocked = self.onLocked else { return self.admit(rest, ready: ready, then: done) }
                onLocked(item) { isUnlocked in
                    self.admit(rest, ready: isUnlocked ? ready + [item] : ready, then: done)
                }
            case .failed(let failure):
                self.onSkipped?("\(item.name): \(failure.message)")
                self.admit(rest, ready: ready, then: done)
            default:
                self.admit(rest, ready: ready + [item], then: done)
            }
        }
    }

    // MARK: Files

    /// Called when some files cannot be added, with what to say.
    var onSkipped: ((String) -> Void)?

    func canAdd(_ url: URL) -> Bool {
        // Among the pages of a document there can be images too.
        if pageEditor != nil { return Catalogue.tools.contains { $0.accepts(url) } }
        if let tool, stage == .options { return tool.accepts(url) }
        return Catalogue.tools.contains { $0.accepts(url) }
    }

    /// Adds the files at a position, or at the end. Folders give the files inside them.
    func add(_ urls: [URL], at position: Int? = nil) {
        guard stage != .running, !urls.isEmpty else { return }
        let hasFolders = urls.contains(where: \.hasDirectoryPath)
        guard hasFolders else { return insert(urls, at: position) }
        executor.background({ urls.flatMap(Workspace.filesInside) }) { [weak self] result in
            self?.insert((try? result.get()) ?? [], at: position)
        }
    }

    nonisolated private static func filesInside(_ url: URL) -> [URL] {
        guard url.hasDirectoryPath else { return [url] }
        let found = FileManager.default.enumerator(
            at: url, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles, .skipsPackageDescendants])
        let files = (found?.allObjects as? [URL] ?? []).filter { !$0.hasDirectoryPath }
        return files.sorted { $0.path.localizedStandardCompare($1.path) == .orderedAscending }
    }

    private func insert(_ urls: [URL], at position: Int?) {
        guard stage != .running else { return }
        if pageEditor != nil { return insertPages(of: urls, at: position) }
        if stage == .results { startOver(for: urls) }

        // The same file twice makes sense only when putting files together.
        let allowsRepeats = tool?.together ?? false
        var present = Set(files.map(\.url.standardizedFileURL))
        let accepted = urls.filter { url in
            canAdd(url) && (allowsRepeats || present.insert(url.standardizedFileURL).inserted)
        }
        let refused = urls.filter { !canAdd($0) }.count
        let items = accepted.map { DocumentItem(url: $0) }
        if !items.isEmpty {
            var next = files
            next.insert(contentsOf: items, at: min(position ?? files.count, files.count))
            arrange(next, action: text("app.action.add-files"))
        }
        items.forEach(check)
        // Dropping a file that is already here may mean that it is another one now, or that it can be read at last.
        if accepted.count + refused < urls.count {
            let again = Set(urls.map(\.standardizedFileURL))
            retry { again.contains($0.url.standardizedFileURL) }
            lookAgain()
        }
        if refused > 0 { onSkipped?(counted("app.skipped", refused)) }
    }

    /// New files after a job: the old ones have had their turn. The tool stays if it takes them.
    private func startOver(for urls: [URL]) {
        files = []
        untold = nil
        undo.removeAllActions()
        dropArranged()
        results = []
        summary = nil
        if let tool, urls.contains(where: tool.accepts) {
            stage = .options
        } else {
            tool = nil
            form = nil
            stage = .tools
        }
        changed([.stage, .files])
    }

    func remove(_ ids: Set<UUID>) {
        guard stage == .tools || stage == .options, !ids.isEmpty else { return }
        arrange(files.filter { !ids.contains($0.id) }, action: text("app.action.remove"))
    }

    // MARK: Undo

    /// Undoes what is done to the files on the desk: adding, removing, changing the order.
    let undo = UndoManager.oneChangeAtATime()

    /// What undo is about now. The pages on screen have their own: it never reaches the files under them.
    var currentUndo: UndoManager {
        guard stage == .options else { return undo }
        return pageEditor?.undo ?? pageChooser?.undo ?? undo
    }

    /// The files that the last undo has brought back, to select them.
    private(set) var returned: Set<UUID> = []

    /// Every change to the files that can be undone goes through here.
    private func arrange(_ next: [DocumentItem], action: String, isUndo: Bool = false) {
        let previous = files
        let present = Set(files.map(\.id))
        returned = isUndo ? Set(next.map(\.id)).subtracting(present) : []
        undo.register(action, on: self) { $0.bringBack(previous, action: action) }
        let staying = Set(next.map(\.id))
        // The pages put together from a file go away with it.
        if let arranged, !staying.isSuperset(of: arranged.files) { dropArranged() }
        untold?.files.removeAll { !staying.contains($0.id) && present.contains($0.id) }
        forget(files.filter { !staying.contains($0.id) })
        files = next
        startFailure = nil
        changed([.files, .tools, .options])
    }

    /// The files that leave are kept to be able to undo, but not their passwords: if they come back, they are
    /// asked for again.
    private func forget(_ items: [DocumentItem]) {
        guard !items.isEmpty else { return }
        release(items)
        for item in items where item.password != nil {
            item.password = nil
            item.state = .locked
        }
    }

    /// Lets go of the document being put together, and of the files that were only part of it.
    private func dropArranged() {
        guard let old = arranged else { return }
        arranged = nil
        forget(old.editor.sources.filter { !old.files.contains($0.id) })
    }

    private func bringBack(_ previous: [DocumentItem], action: String) {
        guard stage == .tools || stage == .options else { return }
        // The tool may have been chosen after: it cannot get files it does not take.
        arrange(previous.filter { tool?.accepts($0.url) ?? true }, action: action, isUndo: true)
    }

    /// Lets go of the files, so that they can be moved, deleted or ejected at once.
    private func release(_ items: [DocumentItem]) {
        let (service, paths) = (service, items.map(\.url.path))
        executor.background({ paths.forEach(service.release) }) { _ in }
    }

    /// The window is closing.
    func close() { release(files + results + (arranged?.editor.sources ?? [])) }

    /// Moves some files, together and in their order, before the one that is now at `position`.
    func move(_ ids: Set<UUID>, to position: Int) {
        guard stage == .tools || stage == .options else { return }
        let moved = files.filter { ids.contains($0.id) }
        let before = files.prefix(position).filter { !ids.contains($0.id) }
        let after = files.dropFirst(position).filter { !ids.contains($0.id) }
        let order = before + moved + after
        guard order.map(\.id) != files.map(\.id) else { return }
        arrange(order, action: text("app.action.reorder"))
    }

    private var isTellingDetails = false

    /// Hundreds of files may be opened in a moment: the window is drawn again once for many of them.
    private func detailsChanged() {
        guard !isTellingDetails else { return }
        isTellingDetails = true
        executor.soon { [weak self] in
            self?.isTellingDetails = false
            self?.changed([.details, .options])
        }
    }

    /// Opens the file to know what it is.
    private func check(_ item: DocumentItem) {
        open(item) { [weak self] in self?.detailsChanged() }
    }

    private func open(_ item: DocumentItem, then done: @escaping @MainActor () -> Void) {
        let (service, source, url) = (service, item.source, item.url)
        let isImage = item.isImage
        executor.background({
            // Before reading: a change during the reading must be noticed later.
            let stamp = FileStamp(url)
            let state = Result { () throws -> DocumentItem.State in
                isImage ? .ofImage(at: url) : .pdf(try service.inspect(source))
            }
            return (state, stamp)
        }) { result in
            guard case .success(let (state, stamp)) = result else { return }
            item.stamp = stamp
            switch state {
            case .success(let state): item.state = state
            case .failure(let error):
                let failure = error.failure
                let isLocked = failure.kind == .passwordRequired || failure.kind == .wrongPassword
                item.state = isLocked ? .locked : .failed(failure)
            }
            done()
        }
    }

    /// Files that changed on the disk, until the person has been told.
    private struct Changes {
        var files: [DocumentItem]
        /// What had been done to the pages was removed.
        var hasLostPages: Bool
    }

    private var untold: Changes?

    /// Says it now if there is where to read it, that is beside the options. Otherwise it waits for a tool to be
    /// chosen, and is said only once.
    private func tellChanges() {
        guard stage == .options, !isReopening, let changes = untold else { return }
        untold = nil
        guard let first = changes.files.first else { return }
        let count = changes.files.count
        let what = count == 1 ? text("app.changed.one", first.name) : text("app.changed.many", count.formatted())
        startFailure = changes.hasLostPages ? what + " " + text("app.changed.pages") : what
    }

    /// Some files are being opened again, because they have changed.
    private(set) var isReopening = false

    /// Opens again files that another program has changed: what is on the desk is no longer what they are.
    private func reopen(_ items: [DocumentItem]) {
        isReopening = true
        // Of a file that could not be seen there is nothing to look at again.
        let known = Set((untold?.files ?? []).map(\.id))
        let seen = items.filter { $0.pageCount != nil && !known.contains($0.id) }
        if !seen.isEmpty { untold = Changes(files: (untold?.files ?? []) + seen, hasLostPages: untold?.hasLostPages ?? false) }
        let service = service
        let paths = items.map(\.url.path)
        let counts = items.map(\.pageCount)
        // The engine may still have the old one open.
        executor.background({ paths.forEach(service.release) }) { [weak self] _ in
            var left = items.count
            for item in items {
                self?.open(item) {
                    item.version += 1
                    left -= 1
                    if left == 0 { self?.reopened(items, hadPages: counts) }
                }
            }
        }
    }

    /// The files that can be opened again now: those on the desk and those that gave pages.
    private var openFiles: [DocumentItem] {
        guard stage == .tools || stage == .options, !isReopening else { return [] }
        let here = Set(files.map(\.id))
        // The document made from an image is ours: nobody else changes it.
        let others = (pageEditor?.sources ?? []).filter { !here.contains($0.id) && $0.origin == nil }
        return (files + others).filter { $0.state != .checking }
    }

    /// Opens again the files that are no longer what they were. What is known of them, such as that they are
    /// damaged or have no password, would otherwise be believed for ever.
    func lookAgain() {
        let items = openFiles
        guard !items.isEmpty else { return }
        let urls = items.map(\.url)
        executor.background({ urls.map { FileStamp($0) } }) { [weak self] result in
            guard let self, case .success(let stamps) = result else { return }
            let open = Set(self.openFiles.map(\.id))
            let changed = zip(items, stamps).filter { item, stamp in open.contains(item.id) && item.stamp != stamp }
            if !changed.isEmpty { self.reopen(changed.map(\.0)) }
        }
    }

    /// Opens again the files that could not be opened: the reason may have been of a moment.
    func retry(_ isWanted: (DocumentItem) -> Bool = { _ in true }) {
        let failed = openFiles.filter { $0.isFailed && isWanted($0) }
        if !failed.isEmpty { reopen(failed) }
    }

    private func reopened(_ items: [DocumentItem], hadPages counts: [Int?]) {
        isReopening = false
        let isDifferent = zip(items, counts).contains { $0.pageCount != $1 }
        if isDifferent, let editor = arranged?.editor {
            if editor.edits.isChanged { untold?.hasLostPages = true }
            dropArranged()
        }
        tellChanges()
        changed([.files, .details, .options, .pages])
    }

    // MARK: Passwords

    var lockedFiles: [DocumentItem] { files.filter { $0.state == .locked } }

    /// Tries a password. When it is right it is also tried on the other locked files, because files that
    /// arrive together often have the same one. It is kept only in memory.
    func unlock(_ item: DocumentItem, with password: String, then done: @escaping @MainActor (Bool) -> Void) {
        try_(password, on: item) { [weak self] isRight in
            guard let self, isRight else { return done(false) }
            let others = self.lockedFiles
            var left = others.count
            if left == 0 { return done(true) }
            for other in others {
                self.try_(password, on: other) { _ in
                    left -= 1
                    if left == 0 { done(true) }
                }
            }
        }
    }

    private func try_(
        _ password: String, on item: DocumentItem, then done: @escaping @MainActor (Bool) -> Void
    ) {
        let service = service
        let source = SourceFile(path: item.url.path, password: password)
        executor.background({ try service.inspect(source) }) { [weak self] result in
            switch result {
            case .success(let document):
                item.password = password
                item.state = .pdf(document)
            case .failure(let error):
                let failure = error.failure
                let isLocked = failure.kind == .passwordRequired || failure.kind == .wrongPassword
                if !isLocked { item.state = .failed(failure) }
            }
            self?.changed([.details, .options])
            done(item.state != .locked)
        }
    }

    // MARK: Before starting

    /// The number of pages, when there is one document: then the pages typed can be checked at once.
    var onlyPageCount: UInt32? {
        files.count == 1 ? files[0].document.map { UInt32($0.pages.count) } : nil
    }

    var isChecking: Bool { files.contains { $0.state == .checking } }

    /// What is missing to start, or `nil`.
    var whatIsMissing: String? {
        guard let tool else { return nil }
        if files.isEmpty { return text("app.needs.files") }
        if files.count < tool.minFiles { return text("error.too-few-files", tool.minFiles.formatted()) }
        if let pageEditor {
            if pageEditor.pages.isEmpty { return text("app.pages.none") }
            if !pageEditor.isWorthSaving { return text("app.pages.unchanged") }
        }
        if let max = tool.maxFiles, files.count > max { return text("error.too-many-files", max.formatted()) }
        return files.count == 1 ? refusal(of: files[0], by: tool) : nil
    }

    /// Why a tool can do nothing with a file, when what is known of it already says so. With more files the
    /// results tell it, one by one.
    private func refusal(of file: DocumentItem, by tool: Tool) -> String? {
        switch (tool.id, file.state) {
        case ("repair", _): return nil
        case (_, .failed(let failure)): return failure.message
        case ("protect", .locked): return text("error.already-protected")
        case ("protect", .pdf(let document)) where document.encrypted: return text("error.already-protected")
        case ("unlock", .pdf(let document)) where !document.encrypted: return text("error.not-protected")
        default: return nil
        }
    }

    var canRun: Bool {
        guard stage == .options, let form else { return false }
        return whatIsMissing == nil && !isChecking && !isInserting && !isReopening && form.isReady(pageCount: onlyPageCount)
    }

    var advice: [Advice] {
        guard stage == .options, let tool, let form else { return [] }
        var advice: [Advice] = []
        let failed = files.filter(\.isFailed)
        // To repair a file it does not have to open.
        if !failed.isEmpty, tool.id != "repair" {
            let message = files.count == 1 ? refusal(of: files[0], by: tool) : nil
            advice.append(Advice(kind: .failed, message: message ?? counted("app.advice.failed", failed.count)))
        }
        let locked = lockedFiles.count
        // Asking for a password that would be of no use is only a waste of time.
        if locked > 0, files.count > 1 || refusal(of: files[0], by: tool) == nil {
            advice.append(Advice(kind: .locked, message: counted("app.advice.locked", locked)))
        }
        let documents = jobFiles.compactMap(\.document)
        let damaged = documents.filter(\.damaged).count
        if damaged > 0, tool.id != "repair" {
            advice.append(Advice(kind: .damaged, message: counted("app.advice.damaged", damaged)))
        }
        let signed = documents.filter(\.signed).count
        if signed > 0, !Catalogue.withoutPdfResults.contains(tool.id) {
            advice.append(Advice(kind: .signed, message: counted("app.advice.signed", signed)))
        }
        let losesPassword = tool.together && documents.contains(where: \.encrypted) && form.newPassword == nil
        let canSetPassword = tool.options.contains { $0.kind == .password }
        if losesPassword, canSetPassword {
            advice.append(Advice(kind: .passwordLost, message: text("app.advice.password-lost")))
        }
        return advice
    }

    /// What made the last start fail has been dealt with.
    func forgetFailure() {
        guard startFailure != nil else { return }
        startFailure = nil
        changed(.options)
    }

    // MARK: The job

    /// The files the job works on: with single pages, only those they come from.
    private var jobFiles: [DocumentItem] { pageEditor?.request.files ?? files }
    private var filesOfJob: [DocumentItem] = []

    /// Starts the job. The locked files must have been dealt with before.
    func start() {
        guard canRun, let tool, let form else { return }
        let values = form.request
        preferences.remember(values, for: tool)
        let files = jobFiles
        filesOfJob = files
        let destination = preferences.destination
        // The converted photos are in a temporary folder: next to them is not where the results go.
        let first = files[0].origin ?? files[0].url
        let isTemporary = files[0].origin != nil || Photos.needsConversion(first)
        let folder = destination ?? (isTemporary ? first.deletingLastPathComponent() : nil)
        let sources = files.map(\.source)
        let opened = files.map { (url: $0.url, stamp: $0.stamp) }
        let stopping = Flag()
        self.stopping = stopping

        undo.removeAllActions()
        run += 1
        let run = run
        outcomes = []
        progress = 0
        job = nil
        isStopping = false
        startFailure = nil
        files.forEach { $0.jobFailure = nil }
        stage = .running
        changed([.stage, .progress])

        let (service, executor) = (service, executor)
        let relay = Relay { [weak self] event in
            executor.main { self?.received(event, run: run) }
        }
        executor.background({ () throws -> RunningJob in
            if let destination, !destination.isFolder { throw MissingDestination(folder: destination) }
            // One that is no longer there is a mistake that the engine tells about.
            let changed = opened.indices.filter { index in
                guard let before = opened[index].stamp, let now = FileStamp(opened[index].url) else { return false }
                return before != now
            }
            if !changed.isEmpty { throw ChangedFiles(places: changed) }
            let prepared = try Photos.prepare(sources, isStopped: { stopping.isSet })
            if stopping.isSet { throw StoppedEarly() }
            relay.prepared = prepared
            let request = JobRequest(
                tool: tool.id, files: prepared.files, options: values, destination: folder?.path)
            return try service.submit(request, listener: relay)
        }) { [weak self] result in
            guard let self, self.run == run, self.stage == .running else { return }
            switch result {
            case .success(let job):
                self.job = job
                if self.isStopping { job.cancel() }
            case .failure(let error):
                if let changed = error as? ChangedFiles {
                    self.stage = .options
                    self.reopen(changed.places.map { files[$0] })
                } else if !(error is StoppedEarly) {
                    self.startFailure = (error as? MissingDestination)?.message ?? error.failure.message
                }
                self.stage = .options
                self.changed([.stage, .options])
                self.jobEnded()
            }
        }
    }

    /// Asks the job to stop. The files already done stay.
    func stop() {
        guard stage == .running, !isStopping else { return }
        isStopping = true
        stopping.set()
        job?.cancel()
        changed(.progress)
    }

    private var waiting: [@MainActor () -> Void] = []

    /// Stops the job and calls back when it is really over, with its temporary files removed, or after `limit`
    /// seconds: a program that never answers must not keep the app open.
    func stop(limit: TimeInterval = 10, then done: @escaping @MainActor () -> Void) {
        guard stage == .running else { return done() }
        var isDone = false
        let once: @MainActor () -> Void = {
            if !isDone {
                isDone = true
                done()
            }
        }
        waiting.append(once)
        stop()
        executor.main(after: limit, once)
    }

    private func jobEnded() {
        let waiting = waiting
        self.waiting = []
        waiting.forEach { $0() }
    }

    var isStoppingJob: Bool { stage == .running && isStopping }

    private func received(_ event: Relay.Event, run: Int) {
        guard self.run == run, stage == .running else { return }
        switch event {
        case .progress(let done, let total):
            progress = total == 0 ? 0 : Double(done) / Double(total)
            changed(.progress)
        case .file(let outcome):
            outcomes.append(outcome)
        case .finished(let cancelled):
            finish(cancelled: cancelled)
            jobEnded()
        }
    }

    private func finish(cancelled: Bool) {
        job = nil
        guard let tool, !(cancelled && outcomes.isEmpty) else {
            // Stopped before anything was done: there is nothing to show.
            stage = .options
            changed([.stage, .options])
            return
        }
        let files = filesOfJob
        // They arrive as they end: tell them in the order of the files.
        let places = Dictionary(files.enumerated().map { ($1.url.path, $0) }, uniquingKeysWith: min)
        outcomes.sort { places[$0.inputs.first ?? ""] ?? 0 < places[$1.inputs.first ?? ""] ?? 0 }
        let summary = Summary(tool: tool, outcomes: outcomes, cancelled: cancelled)
        self.summary = summary
        let byPath = Dictionary(grouping: files) { $0.url.path }
        results = outcomes.flatMap { outcome -> [DocumentItem] in
            // A result keeps the protection of its original, unless it has a new one.
            let original = outcome.inputs.first.flatMap { byPath[$0]?.first }
            let password = form?.newPassword ?? original?.password
            return outcome.outputs.map { DocumentItem(url: URL(fileURLWithPath: $0), password: password) }
        }
        for outcome in outcomes {
            guard let failure = outcome.failure, let culprit = outcome.culprit, !summary.isNotReady else { continue }
            for file in byPath[culprit] ?? [] {
                file.jobFailure = failure.message
                // The originals that failed stay on the desk, beside the results.
                results.append(file)
            }
        }
        // Nothing new, or a result of all the files that could not be made: they are all still to be used.
        if summary.created.isEmpty { results = self.files }
        stage = .results
        changed([.stage, .files])
        results.filter { $0.state == .checking }.forEach(check)
    }
}

/// Some files are no longer those that were opened.
private struct ChangedFiles: Error {
    /// Which of the files of the job.
    let places: [Int]
}

/// The person changed their mind while the photos were being converted.
private struct StoppedEarly: Error {}

/// Something that can be said once, from any thread.
final class Flag: @unchecked Sendable {
    private let lock = NSLock()
    private var value = false

    var isSet: Bool { lock.withLock { value } }
    func set() { lock.withLock { value = true } }
}

/// The folder chosen for the results is not there.
private struct MissingDestination: Error {
    let folder: URL

    var message: String { text("app.destination.missing", folder.lastPathComponent) }
}

/// Passes the events of a job on, without knowing who listens.
private final class Relay: JobListener, @unchecked Sendable {
    enum Event {
        case progress(done: UInt32, total: UInt32)
        case file(Outcome)
        case finished(cancelled: Bool)
    }

    private let send: (Event) -> Void
    /// Set before the job starts. It holds the converted photos until the end.
    var prepared: Photos.Prepared?

    init(send: @escaping (Event) -> Void) { self.send = send }

    func progress(done: UInt32, total: UInt32) { send(.progress(done: done, total: total)) }

    func fileDone(outcome: Outcome) {
        var told = outcome
        // People know the photo, not the file made from it.
        told.inputs = outcome.inputs.map { prepared?.originals[$0] ?? $0 }
        send(.file(told))
    }

    func finished(cancelled: Bool) {
        prepared = nil
        send(.finished(cancelled: cancelled))
    }
}

extension Workspace {
    /// How far to turn the sheet of a file on the desk, so that the rotation chosen can be seen before doing
    /// it. The sheet is the first page: it stays as it is when the first page is not among those to rotate.
    func previewAngle(of item: DocumentItem) -> Int {
        guard stage == .options || stage == .running, tool?.id == "rotate", let form,
            let angle = Int(form.string("angle"))
        else { return 0 }
        let typed = form.string("pages")
        if typed.trimmingCharacters(in: .whitespaces).isEmpty { return angle }
        let count = UInt32(item.pageCount ?? 1)
        let pages = try? readPageRanges(language: Texts.language, text: typed, pageCount: count)
        return pages?.contains(0) ?? false ? angle : 0
    }
}
