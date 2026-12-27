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
    }

    /// Something to know before starting.
    struct Advice: Equatable {
        enum Kind { case locked, damaged, signed, passwordLost }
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
    /// Tells the events of this job from late ones of another.
    private var run = 0

    init(service: PdfService, executor: Executor, preferences: Preferences) {
        self.service = service
        self.executor = executor
        self.preferences = preferences
    }

    func observe(_ observer: @escaping (Change) -> Void) { observers.append(observer) }

    private func changed(_ change: Change) { observers.forEach { $0(change) } }

    /// The files on the desk: the results take the place of the originals.
    var shown: [DocumentItem] { stage == .results ? results : files }

    // MARK: Tools

    var search = "" {
        didSet { if search != oldValue { changed(.tools) } }
    }

    /// The tools that take all the files on the desk and match the search.
    var offeredTools: [Tool] {
        // One file for each kind is enough: there may be thousands, and this is asked at every key pressed.
        let kinds = Dictionary(files.map { ($0.url.pathExtension.lowercased(), $0.url) }) { first, _ in first }
        return Catalogue.tools.filter { tool in kinds.values.allSatisfy(tool.accepts) && tool.matches(search) }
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
        changed([.stage, .files, .options])
        if left > 0 {
            undo.removeAllActions()
            onSkipped?(counted("app.skipped", left))
        }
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
        undo.removeAllActions()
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

    // MARK: Files

    /// Called when some files cannot be added, with what to say.
    var onSkipped: ((String) -> Void)?

    func canAdd(_ url: URL) -> Bool {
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
        if refused > 0 { onSkipped?(counted("app.skipped", refused)) }
    }

    /// New files after a job: the old ones have had their turn. The tool stays if it takes them.
    private func startOver(for urls: [URL]) {
        files = []
        undo.removeAllActions()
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
        release(files.filter { ids.contains($0.id) })
        arrange(files.filter { !ids.contains($0.id) }, action: text("app.action.remove"))
    }

    // MARK: Undo

    /// Undoes what is done to the files on the desk: adding, removing, changing the order.
    let undo = UndoManager()

    /// Every change to the files that can be undone goes through here.
    private func arrange(_ next: [DocumentItem], action: String) {
        let previous = files
        undo.registerUndo(withTarget: self) { workspace in
            MainActor.assumeIsolated { workspace.bringBack(previous, action: action) }
        }
        undo.setActionName(action)
        files = next
        startFailure = nil
        changed([.files, .tools, .options])
    }

    private func bringBack(_ previous: [DocumentItem], action: String) {
        guard stage == .tools || stage == .options else { return }
        // The tool may have been chosen after: it cannot get files it does not take.
        arrange(previous.filter { tool?.accepts($0.url) ?? true }, action: action)
    }

    /// Lets go of the files, so that they can be moved, deleted or ejected at once.
    private func release(_ items: [DocumentItem]) {
        let (service, paths) = (service, items.map(\.url.path))
        executor.background({ paths.forEach(service.release) }) { _ in }
    }

    /// The window is closing.
    func close() { release(files + results) }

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
        let (service, source, url) = (service, item.source, item.url)
        let isImage = item.isImage
        executor.background({ () throws -> DocumentItem.State in
            isImage ? .ofImage(at: url) : .pdf(try service.inspect(source))
        }) { [weak self] result in
            switch result {
            case .success(let state): item.state = state
            case .failure(let error):
                let failure = error.failure
                let isLocked = failure.kind == .passwordRequired || failure.kind == .wrongPassword
                item.state = isLocked ? .locked : .failed(failure)
            }
            self?.detailsChanged()
        }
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
        if let max = tool.maxFiles, files.count > max { return text("error.too-many-files", max.formatted()) }
        return nil
    }

    var canRun: Bool {
        guard stage == .options, let form else { return false }
        return whatIsMissing == nil && !isChecking && form.isReady(pageCount: onlyPageCount)
    }

    var advice: [Advice] {
        guard stage == .options, let tool, let form else { return [] }
        var advice: [Advice] = []
        let locked = lockedFiles.count
        if locked > 0 {
            advice.append(Advice(kind: .locked, message: counted("app.advice.locked", locked)))
        }
        let documents = files.compactMap(\.document)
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

    /// Starts the job. The locked files must have been dealt with before.
    func start() {
        guard canRun, let tool, let form else { return }
        let values = form.request
        preferences.remember(values, for: tool)
        let destination = preferences.destination
        let request = JobRequest(
            tool: tool.id, files: files.map(\.source), options: values, destination: destination?.path)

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
            return try service.submit(request, listener: relay)
        }) { [weak self] result in
            guard let self, self.run == run, self.stage == .running else { return }
            switch result {
            case .success(let job):
                self.job = job
                if self.isStopping { job.cancel() }
            case .failure(let error):
                self.startFailure = (error as? MissingDestination)?.message ?? error.failure.message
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
        if summary.created.isEmpty { results = files }
        stage = .results
        changed([.stage, .files])
        results.filter { $0.state == .checking }.forEach(check)
    }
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

    init(send: @escaping (Event) -> Void) { self.send = send }

    func progress(done: UInt32, total: UInt32) { send(.progress(done: done, total: total)) }
    func fileDone(outcome: Outcome) { send(.file(outcome)) }
    func finished(cancelled: Bool) { send(.finished(cancelled: cancelled)) }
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
