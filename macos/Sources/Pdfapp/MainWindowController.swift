import AppKit
import PdfappCore
import UniformTypeIdentifiers

/// A window: the documents on the left, what to do with them on the right.
@MainActor
final class MainWindowController: NSWindowController, NSWindowDelegate, NSToolbarDelegate, NSSearchFieldDelegate,
    NSMenuItemValidation
{
    let workspace: Workspace
    private let desk: DeskController
    private let grid: PageGridController
    private let area: WorkAreaController
    private let panel: PanelController
    private let drop = DropHandler()
    private let typing = UndoManager()
    private let search = NSSearchToolbarItem(itemIdentifier: .searchTools)
    private let add = NSToolbarItem(itemIdentifier: .addFiles)
    var onClose: ((MainWindowController) -> Void)?

    private static let frameName = "main"

    init(workspace: Workspace, thumbnails: Thumbnails) {
        self.workspace = workspace
        desk = DeskController(workspace: workspace, thumbnails: thumbnails, drop: drop)
        grid = PageGridController(workspace: workspace, drop: drop)
        area = WorkAreaController(workspace: workspace, desk: desk, grid: grid)
        panel = PanelController(workspace: workspace, drop: drop, grid: grid)

        let window = SteadyWindow(
            contentRect: NSRect(x: 0, y: 0, width: 960, height: 640),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered, defer: true)
        super.init(window: window)

        let split = NSSplitViewController()
        let left = NSSplitViewItem(viewController: area)
        left.minimumThickness = 400
        let right = NSSplitViewItem(inspectorWithViewController: panel)
        right.minimumThickness = PanelController.width
        right.maximumThickness = PanelController.width
        right.canCollapse = false
        left.titlebarSeparatorStyle = .none
        right.titlebarSeparatorStyle = .none
        split.addSplitViewItem(left)
        split.addSplitViewItem(right)

        window.contentViewController = split
        window.setContentSize(NSSize(width: 960, height: 640))
        window.contentMinSize = NSSize(width: 720, height: 540)
        window.isReleasedWhenClosed = false
        window.tabbingMode = .disallowed
        window.delegate = self
        window.autorecalculatesKeyViewLoop = true
        window.center()
        window.setFrameAutosaveName(Self.frameName)

        let toolbar = NSToolbar(identifier: "main")
        toolbar.delegate = self
        toolbar.displayMode = .iconOnly
        toolbar.allowsUserCustomization = false
        window.toolbar = toolbar
        window.toolbarStyle = .unified
        window.titlebarAppearsTransparent = true
        window.titlebarSeparatorStyle = .none

        drop.isOpen = { [workspace] in workspace.stage != .running }
        drop.canAdd = { [workspace] in workspace.canAdd($0) }
        drop.onDrop = { [weak self] in
            self?.workspace.add($0)
            self?.window?.makeKeyAndOrderFront(nil)
        }
        desk.onChooseFiles = { [weak self] in self?.addFiles(nil) }
        desk.onUnlock = { [weak self] in self?.askPassword(of: $0) { _ in } }
        grid.onAddFiles = { [weak self] in self?.addFiles(nil) }
        workspace.onLocked = { [weak self] item, done in
            guard let self, self.window?.attachedSheet == nil else { return done(false) }
            self.askPassword(of: item) { done($0) }
        }
        panel.onUnlock = { [weak self] in self?.askMissingPasswords {} }
        panel.onStart = { [weak self] in self?.start(nil) }
        window.initialFirstResponder = panel.firstFocus
        workspace.observe { [weak self] in self?.update($0) }
        update([.stage, .files])
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    // MARK: Title and toolbar

    private func update(_ change: Workspace.Change) {
        guard let window, !change.isDisjoint(with: [.stage, .files, .details, .pages]) else { return }
        showTitle(in: window)
        search.searchField.isEnabled = workspace.stage != .running
        add.isEnabled = workspace.stage != .running
        if change.contains(.stage), workspace.stage != .tools {
            search.searchField.stringValue = ""
            workspace.search = ""
        }
    }

    /// The title says what is on the desk: the name of the tool is already in the panel.
    private func showTitle(in window: NSWindow) {
        if let editor = workspace.pageEditor {
            window.title = counted("app.files", Set(editor.pages.map(\.source)).count)
            window.subtitle = counted("app.pages", editor.pages.count)
            return
        }
        let files = workspace.shown
        window.title = files.isEmpty ? appName() : counted("app.files", files.count)
        let pages = files.compactMap(\.pageCount)
        // Pages not known yet, or never, would make the sum wrong.
        let isWhole = !files.isEmpty && pages.count == files.count
        window.subtitle = isWhole ? counted("app.pages", pages.reduce(0, +)) : ""
    }

    func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        [.flexibleSpace, .addFiles, .inspectorTrackingSeparator, .searchTools]
    }

    func toolbarAllowedItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        toolbarDefaultItemIdentifiers(toolbar)
    }

    func toolbar(
        _ toolbar: NSToolbar, itemForItemIdentifier identifier: NSToolbarItem.Identifier,
        willBeInsertedIntoToolbar flag: Bool
    ) -> NSToolbarItem? {
        switch identifier {
        case .addFiles:
            add.label = text("app.action.add-files")
            add.toolTip = text("app.action.add-files")
            add.image = NSImage(systemSymbolName: "plus", accessibilityDescription: text("app.action.add-files"))
            add.isBordered = true
            add.autovalidates = false
            add.target = self
            add.action = #selector(addFiles)
            return add
        case .searchTools:
            search.searchField.placeholderString = text("app.search")
            search.searchField.delegate = self
            search.preferredWidthForSearchField = PanelController.width - 24
            search.resignsFirstResponderWithCancel = true
            return search
        default: return nil
        }
    }

    // MARK: Search

    func controlTextDidChange(_ notification: Notification) {
        let typed = search.searchField.stringValue
        if !typed.isEmpty { workspace.lookForAnotherTool() }
        workspace.search = typed
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy command: Selector) -> Bool {
        guard control === search.searchField, workspace.stage == .tools else { return false }
        switch command {
        case #selector(NSResponder.insertNewline(_:)):
            if !workspace.search.isEmpty { panel.chooseFirstTool() }
            return true
        case #selector(NSResponder.moveDown(_:)):
            panel.focusTools()
            return true
        default: return false
        }
    }

    // MARK: Commands

    @objc func addFiles(_ sender: Any?) {
        guard let window, workspace.stage != .running else { return }
        let picker = NSOpenPanel()
        picker.allowsMultipleSelection = true
        picker.canChooseDirectories = true
        var types: [UTType] = []
        let isAny = workspace.stage != .options || workspace.pageEditor != nil
        if isAny || workspace.tool?.acceptsPdf ?? true { types.append(.pdf) }
        if isAny || workspace.tool?.acceptsImages ?? true { types += [.jpeg, .png, .heic, .heif] }
        let position = grid.insertPosition
        picker.allowedContentTypes = types
        picker.beginSheetModal(for: window) { [weak self] answer in
            if answer == .OK { self?.workspace.add(picker.urls, at: position) }
        }
    }

    @objc func start(_ sender: Any?) {
        guard workspace.canRun else { return }
        askMissingPasswords { [weak self] in self?.workspace.start() }
    }

    @objc func stop(_ sender: Any?) { workspace.stop() }
    @objc func goBack(_ sender: Any?) { workspace.goBack() }

    @objc func findTool(_ sender: Any?) { search.beginSearchInteraction() }

    @objc func chooseTool(_ sender: NSMenuItem) {
        guard let id = sender.representedObject as? String, let tool = Catalogue.tool(id) else { return }
        workspace.choose(tool)
    }

    /// The pages, when they are what is on the left.
    private var pages: PageGridController? { area.isShowingPages ? grid : nil }

    @objc func rotatePagesLeft(_ sender: Any?) { pages?.perform(.rotateLeft) }
    @objc func rotatePagesRight(_ sender: Any?) { pages?.perform(.rotateRight) }
    @objc func duplicatePages(_ sender: Any?) { pages?.perform(.duplicate) }
    @objc func insertPages(_ sender: Any?) { pages?.perform(.insert) }
    @objc func resetPages(_ sender: Any?) { pages?.perform(.reset) }
    @objc func dividePages(_ sender: Any?) { pages?.perform(.divide) }
    @objc func zoomIn(_ sender: Any?) { pages?.zoom(by: 1.25) }
    @objc func zoomOut(_ sender: Any?) { pages?.zoom(by: 0.8) }

    @objc func retryFiles(_ sender: Any?) { workspace.retry() }

    @objc func openDocuments(_ sender: Any?) { desk.openTarget() }
    @objc func revealDocuments(_ sender: Any?) { desk.revealTarget() }
    @objc func moveEarlier(_ sender: Any?) {
        if let pages { pages.perform(.earlier) } else { desk.shiftSelection(by: -1) }
    }

    @objc func moveLater(_ sender: Any?) {
        if let pages { pages.perform(.later) } else { desk.shiftSelection(by: 1) }
    }

    @objc func delete(_ sender: Any?) { if let pages { pages.perform(.delete) } else { desk.removeSelection() } }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        switch item.action {
        case #selector(addFiles): return workspace.stage != .running
        case #selector(start): return workspace.canRun
        case #selector(stop): return workspace.stage == .running
        case #selector(goBack): return workspace.stage == .options || workspace.stage == .results
        case #selector(findTool): return search.searchField.isEnabled
        case #selector(chooseTool):
            item.state = item.representedObject as? String == workspace.tool?.id ? .on : .off
            return workspace.stage == .tools || workspace.stage == .options
        case #selector(openDocuments), #selector(revealDocuments): return !desk.target.isEmpty
        case #selector(moveEarlier), #selector(moveLater): return pages?.can(.earlier) ?? desk.canShift
        case #selector(delete(_:)): return pages?.can(.delete) ?? desk.canRemove
        case #selector(rotatePagesLeft), #selector(rotatePagesRight): return pages?.can(.rotateLeft) ?? false
        case #selector(duplicatePages): return pages?.can(.duplicate) ?? false
        case #selector(insertPages): return pages?.can(.insert) ?? false
        case #selector(resetPages): return pages?.can(.reset) ?? false
        case #selector(dividePages): return pages?.can(.divide) ?? false
        case #selector(zoomIn), #selector(zoomOut): return pages != nil
        default: return true
        }
    }

    // MARK: Passwords

    private func askPassword(of item: DocumentItem, then done: @escaping (Bool) -> Void) {
        guard let window, window.attachedSheet == nil else { return }
        PasswordSheet.ask(for: item, in: workspace, over: window, then: done)
    }

    /// One file after the other, until none is locked. Giving up on one stops everything.
    private func askMissingPasswords(then done: @escaping () -> Void) {
        guard let next = workspace.lockedFiles.first else { return done() }
        askPassword(of: next) { [weak self] isUnlocked in
            if isUnlocked { self?.askMissingPasswords(then: done) }
        }
    }

    // MARK: Closing

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        guard workspace.stage == .running else { return true }
        guard window?.attachedSheet == nil else { return false }
        askToStop { [weak self] isStopping in
            guard isStopping else { return }
            // Closed only when the job has cleaned up after itself.
            self?.workspace.stop { self?.window?.close() }
        }
        return false
    }

    /// Asks before leaving a job in the middle. Going on with it is what happens by mistake, with Return or
    /// Escape.
    func askToStop(then done: @escaping (Bool) -> Void) {
        guard let window else { return done(true) }
        let alert = NSAlert()
        alert.messageText = text("app.close.title")
        alert.informativeText = text("app.close.detail")
        let goOn = alert.addButton(withTitle: text("app.close.continue"))
        alert.addButton(withTitle: text("app.close.stop")).hasDestructiveAction = true
        // A button has one key only, and Return is already the one of this.
        let escape = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            guard event.window === alert.window, event.charactersIgnoringModifiers == "\u{1b}" else { return event }
            goOn.performClick(nil)
            return nil
        }
        window.makeKeyAndOrderFront(nil)
        alert.beginSheetModal(for: window) { answer in
            escape.map(NSEvent.removeMonitor)
            done(answer == .alertSecondButtonReturn)
        }
    }

    /// The pages have their own list of what can be undone, and none of it during a job.
    func windowWillReturnUndoManager(_ window: NSWindow) -> UndoManager? {
        // What is typed has its own: a text field registers its changes in its own way.
        if window.firstResponder is NSText { return typing }
        return workspace.stage == .options ? workspace.pageEditor?.undo ?? workspace.undo : workspace.undo
    }

    func windowWillClose(_ notification: Notification) {
        workspace.close()
        onClose?(self)
    }
}

extension NSToolbarItem.Identifier {
    static let addFiles = NSToolbarItem.Identifier("add-files")
    static let searchTools = NSToolbarItem.Identifier("search-tools")
}

/// What is on the left: the documents, or the pages of the one a tool is working on.
@MainActor
final class WorkAreaController: NSViewController {
    private let workspace: Workspace
    private let desk: DeskController
    private let grid: PageGridController
    private var shown: NSViewController?

    init(workspace: Workspace, desk: DeskController, grid: PageGridController) {
        self.workspace = workspace
        self.desk = desk
        self.grid = grid
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    var isShowingPages: Bool { shown === grid }

    override func loadView() {
        view = NSView()
        workspace.observe { [weak self] in
            if !$0.isDisjoint(with: [.stage, .files, .details, .options]) { self?.update() }
        }
        update()
    }

    private func update() {
        let hasPages = workspace.pageEditor != nil || workspace.pageChooser != nil
        let next: NSViewController = hasPages ? grid : desk
        guard next !== shown else { return }
        let window = view.window
        shown?.view.removeFromSuperview()
        shown?.removeFromParent()
        shown = next
        addChild(next)
        next.view.fill(view)
        // Putting a document together is done on the pages: the arrows work at once.
        if workspace.pageEditor != nil { window?.makeFirstResponder(grid.firstResponder) }
    }
}

#if DEBUG
    extension MainWindowController {
        func rehearsePassword() { workspace.lockedFiles.first.map { askPassword(of: $0) { _ in } } }
        func rehearseOptions() { panel.rehearseOptions() }
        func rehearseDrop() { drop.show(true) }
        var rehearsedGrid: PageGridController { grid }

        func rehearseSearch(_ word: String) {
            search.beginSearchInteraction()
            search.searchField.stringValue = word
            workspace.search = word
        }
    }
#endif
