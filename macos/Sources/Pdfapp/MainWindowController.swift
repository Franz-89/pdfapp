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
    /// Made the first time it is needed: most windows never edit a document, and none has to wait for it.
    private(set) lazy var editor = EditorController(workspace: workspace, drop: drop)
    private(set) lazy var editorBar: EditorToolbar = {
        let bar = EditorToolbar(workspace)
        bar.onDone = { [weak self] in self?.editor.focusAfterPointer() }
        return bar
    }()
    private let toolbar = NSToolbar(identifier: "main")
    private let side: NSSplitViewItem
    /// The question before losing what was added that is on screen.
    private var leaving: (question: LeaveQuestion, alert: NSAlert)?
    private let drop = DropHandler()
    private let typing = UndoManager()
    /// The question for a password that is on screen.
    private var question: PasswordSheet?
    private let search = NSSearchToolbarItem(itemIdentifier: .searchTools)
    private let add = NSToolbarItem(itemIdentifier: .addFiles)
    var onClose: ((MainWindowController) -> Void)?

    private static let frameName = "main"

    init(workspace: Workspace) {
        Unseen.prepareIfNeeded()
        self.workspace = workspace
        desk = DeskController(workspace: workspace, drop: drop)
        grid = PageGridController(workspace: workspace, drop: drop)
        area = WorkAreaController(workspace: workspace, desk: desk, grid: grid)
        panel = PanelController(workspace: workspace, drop: drop, grid: grid)
        side = NSSplitViewItem(inspectorWithViewController: panel)

        let window = SteadyWindow(
            contentRect: NSRect(x: 0, y: 0, width: 960, height: 640),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered, defer: true)
        super.init(window: window)

        let split = NSSplitViewController()
        let left = NSSplitViewItem(viewController: area)
        left.minimumThickness = 400
        let right = side
        right.minimumThickness = PanelController.width
        right.maximumThickness = PanelController.width
        right.canCollapse = false
        // The room comes from the pages, and the window stays as large as the person made it.
        right.collapseBehavior = .preferResizingSiblingsWithFixedSplitView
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
        // Its place beyond the screens is not one to come back to.
        if !Unseen.isOn { window.setFrameAutosaveName(Self.frameName) }

        toolbar.delegate = self
        toolbar.displayMode = .iconOnly
        toolbar.allowsUserCustomization = false
        window.toolbar = toolbar
        window.toolbarStyle = .unified
        window.titlebarAppearsTransparent = true
        window.titlebarSeparatorStyle = .none

        drop.isOpen = { [workspace] in workspace.desk.canAddFiles() }
        drop.canAdd = { [workspace] in workspace.desk.canAdd(path: $0.path) }
        drop.onDrop = { [weak self] in
            self?.workspace.add($0)
            self?.window?.makeKeyAndOrderFront(nil)
        }
        desk.onChooseFiles = { [weak self] in self?.addFiles(nil) }
        grid.onAddFiles = { [weak self] in self?.addFiles(nil) }
        workspace.onQuestion = { [weak self] in self?.askPassword() }
        workspace.onPasswordTried = { [weak self] file, isRight in
            if self?.question?.file == file { self?.question?.answered(isRight) }
        }
        // A question may have been waiting for another sheet to go.
        NotificationCenter.default.addObserver(
            self, selector: #selector(sheetEnded), name: NSWindow.didEndSheetNotification, object: window)
        workspace.confirmTyped = { [weak self] in self?.panel.confirmTyped() }
        followSide()
        area.onWidth = { [weak self] in self?.fitToolbar($0) }
        area.editor = { [unowned self] in self.editor }
        panel.onEditor = { [weak self] panel in
            panel.onDone = { self?.editor.focusAfterPointer() }
            panel.onTyped = { self?.editor.focus() }
            panel.onBack = { self?.goBack(nil) }
        }
        workspace.onEditorEvent = { [weak self] in self?.answer($0) }
        let skipped = workspace.onSkipped
        workspace.onSkipped = { [weak self] message in
            if self?.area.isEditing == true { self?.editor.tell(message) } else { skipped?(message) }
        }
        window.initialFirstResponder = panel.firstFocus
        workspace.observe { [weak self] in self?.update($0) }
        workspace.onStay = { [weak self] in
            // Not from inside the end of the question.
            DispatchQueue.main.async {
                guard let self, let window = self.window else { return }
                self.signing?.step(aside: false, over: window)
            }
        }
        update([.stage, .files])
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    // MARK: Title and toolbar

    private func update(_ change: Workspace.Change) {
        if change.contains(.question) { askToLeave() }
        showEditor()
        // The document that was to be signed has gone.
        if !area.isEditing, !workspace.desk.isLeaving() { signing?.close() }
        // The file asked about may have left, or opened by itself.
        if let question, workspace.desk.passwordAskedFor() != question.file { question.leave() }
        guard let window, !change.isDisjoint(with: [.stage, .files, .details, .pages, .editor]) else { return }
        // It says what is on the desk: the name of the tool is already in the panel.
        let title = workspace.desk.title()
        if window.title != title.title { window.title = title.title }
        if window.subtitle != title.detail ?? "" { window.subtitle = title.detail ?? "" }
        let isOpen = workspace.desk.canAddFiles()
        search.searchField.isEnabled = isOpen
        add.isEnabled = isOpen
        if change.contains(.stage), workspace.desk.stage() != .tools { search.searchField.stringValue = "" }
    }

    // MARK: The editor of the pages

    /// Less room than this and the panel goes, for the pages. It comes back with a button.
    private static let narrow: CGFloat = 900

    private func showEditor() {
        guard let window else { return }
        let isEditing = area.isEditing
        let isEdited = workspace.desk.hasUnsavedEdits()
        if window.isDocumentEdited != isEdited { window.isDocumentEdited = isEdited }
        guard isEditing != (window.toolbar !== toolbar) else { return }
        window.toolbar = isEditing ? editorBar.toolbar : toolbar
        if isEditing { editorBar.refresh() }
        defer { fitToolbar(area.view.bounds.width) }
        side.canCollapse = isEditing
        side.isCollapsed = isEditing && window.frame.width < Self.narrow
        lastWidth = window.frame.width
        showMenus()
    }

    private var lastWidth: CGFloat = 0

    /// Under this many points, over the pages, the tools do not fit beside the name of the document.
    private static let narrowBar: CGFloat = 640

    private func fitToolbar(_ width: CGFloat) {
        let isNarrow = area.isEditing && width < Self.narrowBar
        let title: NSWindow.TitleVisibility = isNarrow ? .hidden : .visible
        if window?.titleVisibility != title { window?.titleVisibility = title }
        if area.isEditing { editorBar.isNarrow = isNarrow }
    }

    func windowDidResize(_ notification: Notification) {
        guard let width = window?.frame.width, area.isEditing, (width < Self.narrow) != (lastWidth < Self.narrow) else { return }
        lastWidth = width
        side.animator().isCollapsed = width < Self.narrow
    }

    private func showMenus() {
        guard window?.isMainWindow == true || Unseen.isOn else { return }
        MainMenu.show(for: area.isEditing ? workspace.canvas : nil)
    }

    func windowDidBecomeMain(_ notification: Notification) { showMenus() }

    /// What was in the hand is put down where it was.
    func windowDidResignKey(_ notification: Notification) {
        guard area.isEditing else { return }
        editor.canvas.giveUp()
        workspace.confirmTyped()
        editor.canvas.confirmText()
        editor.canvas.wakeCaret()
    }

    func windowDidBecomeKey(_ notification: Notification) { if area.isEditing { editor.canvas.wakeCaret() } }

    private var sideFollowing: NSKeyValueObservation?

    /// Hiding the panel with the keyboard in it gives the keyboard to the pages.
    private func followSide() {
        var hadKeyboard = false
        sideFollowing = side.observe(\.isCollapsed, options: [.prior, .new]) { [weak self] side, change in
            MainActor.assumeIsolated {
                guard let self, self.area.isEditing else { return }
                if change.isPrior {
                    var view = self.window?.firstResponder as? NSView
                    // A field that is written in is represented by the editor of the window.
                    if let editor = view as? NSTextView, editor.isFieldEditor { view = editor.delegate as? NSView }
                    hadKeyboard = !side.isCollapsed && view?.isDescendant(of: self.panel.view) == true
                } else if hadKeyboard, side.isCollapsed {
                    self.editor.focus()
                }
            }
        }
    }

    private func answer(_ event: EditorEvent) {
        switch event {
        case .say(let words): announce(words)
        case .tell(let words): editor.tell(words)
        case .chooseImages: editor.canvas.chooseImages()
        case .makeSignature: askSignature()
        case .answer(let answer): editor.canvas.answerLate(answer)
        }
    }

    private(set) var signing: SigningSheet?

    private func askSignature() {
        guard let window else { return }
        signing = SigningSheet.show(workspace, over: window) { [weak self] in
            self?.signing = nil
            self?.editor.focus()
        }
    }

    @objc func runEditorItem(_ sender: NSMenuItem) {
        guard area.isEditing, let command = sender.representedObject as? EditorCommand else { return }
        editor.canvas.run(command)
    }

    @objc func chooseEditorTool(_ sender: NSMenuItem) {
        if area.isEditing { editorBar.chooseTool(sender) }
    }

    /// Asks what the desk wants to know before losing what was added, or stops asking.
    private func askToLeave() {
        let question = workspace.desk.leaveQuestion()
        guard question != leaving?.question else { return }
        if let old = leaving {
            leaving = nil
            window?.endSheet(old.alert.window)
        }
        guard let window, let question else { return }
        // Before anything else, also before a signature that is being made: it comes back if the person stays.
        if let signing, signing.isOn(window) { signing.step(aside: true, over: window) }
        guard window.attachedSheet == nil else { return }
        let alert = NSAlert()
        alert.messageText = question.title
        alert.informativeText = question.detail
        let save = alert.addButton(withTitle: question.save)
        save.isEnabled = question.canSave
        let stay = alert.addButton(withTitle: question.stay)
        stay.keyEquivalent = "\u{1b}"
        let discard = alert.addButton(withTitle: question.discard)
        discard.hasDestructiveAction = true
        discard.keyEquivalent = "d"
        discard.keyEquivalentModifierMask = .command
        leaving = (question, alert)
        window.makeKeyAndOrderFront(nil)
        alert.beginSheetModal(for: window) { [weak self] answer in
            guard let self, self.leaving?.alert === alert else { return }
            self.leaving = nil
            let answers: [NSApplication.ModalResponse: LeaveAnswer] = [
                .alertFirstButtonReturn: .save, .alertThirdButtonReturn: .discard,
            ]
            self.workspace.act { $0.answerLeaving(answer: answers[answer] ?? .stay) }
        }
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
        workspace.act { $0.searchFor(typed: typed) }
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy command: Selector) -> Bool {
        guard control === search.searchField, workspace.desk.stage() == .tools else { return false }
        switch command {
        case #selector(NSResponder.insertNewline(_:)):
            if !workspace.desk.search().isEmpty { panel.chooseFirstTool() }
            return true
        case #selector(NSResponder.moveDown(_:)):
            panel.focusTools()
            return true
        default: return false
        }
    }

    // MARK: Commands

    @objc func addFiles(_ sender: Any?) {
        guard let window, signing == nil, workspace.desk.canAddFiles() else { return }
        let picker = NSOpenPanel()
        picker.allowsMultipleSelection = true
        picker.canChooseDirectories = true
        var types: [UTType] = []
        let kinds = workspace.desk.acceptedKinds()
        if kinds.pdf { types.append(.pdf) }
        if kinds.images { types += [.jpeg, .png, .heic, .heif] }
        let position = grid.insertPosition
        picker.allowedContentTypes = types
        picker.beginSheetModal(for: window) { [weak self] answer in
            if answer == .OK { self?.workspace.add(picker.urls, at: position) }
        }
    }

    /// The passwords that are missing are asked for first.
    @objc func start(_ sender: Any?) {
        guard signing == nil else { return }
        workspace.confirmTyped()
        workspace.act { $0.start() }
    }
    @objc func stop(_ sender: Any?) { workspace.act { $0.stop() } }
    @objc func goBack(_ sender: Any?) {
        guard signing == nil else { return }
        guard area.isEditing else { return workspace.act { $0.goBack() } }
        workspace.confirmTyped()
        // What is in the hand is put down before the pages go.
        editor.canvas.giveUp()
        // From beside a new file there would be a step to where one already is.
        if workspace.desk.stage() == .results { workspace.act { $0.goBack() } }
        workspace.act { $0.goBack() }
    }

    @objc func findTool(_ sender: Any?) { search.beginSearchInteraction() }

    @objc func chooseTool(_ sender: NSMenuItem) {
        guard let id = sender.representedObject as? String else { return }
        workspace.act { $0.choose(tool: id) }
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

    @objc func retryFiles(_ sender: Any?) { workspace.act { $0.retry() } }

    @objc func openDocuments(_ sender: Any?) { desk.openTarget() }
    @objc func revealDocuments(_ sender: Any?) { desk.revealTarget() }
    @objc func moveEarlier(_ sender: Any?) {
        if let pages { pages.perform(.earlier) } else { desk.shiftSelection(later: false) }
    }

    @objc func moveLater(_ sender: Any?) {
        if let pages { pages.perform(.later) } else { desk.shiftSelection(later: true) }
    }

    // The Edit menu, when the keyboard is on something around the pages that has no use for it.
    @objc func copy(_ sender: Any?) { if area.isEditing { editor.canvas.copy(sender) } }
    @objc func cut(_ sender: Any?) { if area.isEditing { editor.canvas.cut(sender) } }
    @objc func paste(_ sender: Any?) { if area.isEditing { editor.canvas.paste(sender) } }
    override func selectAll(_ sender: Any?) { if area.isEditing { editor.canvas.selectAll(sender) } }

    @objc func delete(_ sender: Any?) {
        // Not a document that is out of sight.
        guard !area.isEditing else { return editor.canvas.delete(sender) }
        if let pages { pages.perform(.delete) } else { desk.removeSelection() }
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        // The window waits for the sheet.
        if signing != nil { return false }
        if area.isEditing {
            switch item.action {
            case #selector(runEditorItem):
                guard let command = item.representedObject as? EditorCommand, let now = workspace.canvas.item(command: command)
                else { return false }
                item.state = now.isChecked == true ? .on : .off
                return now.isEnabled
            case #selector(chooseEditorTool):
                let tools = workspace.canvas.tools().flatMap(\.tools)
                item.state = tools.first { $0.tool == item.representedObject as? EditorTool }?.isChosen == true ? .on : .off
                return true
            case #selector(copy(_:)), #selector(cut(_:)), #selector(paste(_:)), #selector(delete(_:)), #selector(selectAll(_:)):
                return editor.canvas.validateMenuItem(item)
            case #selector(moveEarlier), #selector(moveLater): return false
            default: break
            }
        }
        switch item.action {
        case #selector(copy(_:)), #selector(cut(_:)), #selector(paste(_:)), #selector(selectAll(_:)): return false
        case #selector(addFiles): return workspace.desk.canAddFiles()
        case #selector(start): return workspace.desk.canRun()
        case #selector(stop): return workspace.desk.stage() == .running
        case #selector(goBack): return workspace.desk.canGoBack()
        case #selector(findTool): return search.searchField.isEnabled
        case #selector(chooseTool):
            item.state = item.representedObject as? String == workspace.desk.tool()?.id ? .on : .off
            return workspace.desk.canEditFiles()
        case #selector(openDocuments), #selector(revealDocuments): return desk.hasTarget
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

    /// Asks for the password that the desk needs, when nothing else is being asked.
    private func askPassword() {
        guard let window, window.attachedSheet == nil, question == nil,
            let file = workspace.desk.passwordAskedFor().flatMap({ workspace.desk.file(id: $0) })
        else { return }
        question = PasswordSheet.ask(for: file, in: workspace, over: window) { [weak self] in self?.question = nil }
    }

    @objc private func sheetEnded() {
        // Not from inside the end of the other.
        DispatchQueue.main.async { [weak self] in
            self?.askToLeave()
            self?.askPassword()
        }
    }

    // MARK: Closing

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        workspace.confirmTyped()
        let isSigning = window.map { signing?.isOn($0) == true } ?? false
        guard window?.attachedSheet == nil || isSigning || !(workspace.desk.mustAskToClose() || workspace.desk.hasUnsavedEdits()) else {
            return false
        }
        guard workspace.desk.mustAskToClose() else {
            guard workspace.desk.hasUnsavedEdits() else { return true }
            workspace.stop { [weak self] in self?.window?.close() }
            return false
        }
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
        return workspace.undo
    }

    func windowWillClose(_ notification: Notification) {
        signing?.close()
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
    var editor: (() -> EditorController)?
    /// The room for the pages, whenever it changes.
    var onWidth: ((CGFloat) -> Void)?
    private var width: CGFloat = 0
    private var shown: NSViewController?

    init(workspace: Workspace, desk: DeskController, grid: PageGridController) {
        self.workspace = workspace
        self.desk = desk
        self.grid = grid
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    var isShowingPages: Bool { shown === grid }
    var isEditing: Bool { shown is EditorController }

    override func viewDidLayout() {
        super.viewDidLayout()
        guard view.bounds.width != width else { return }
        width = view.bounds.width
        // Not from inside the layout that is going on.
        DispatchQueue.main.async { [weak self] in self.map { $0.onWidth?($0.width) } }
    }

    override func loadView() {
        view = NSView()
        workspace.observe { [weak self] in
            if !$0.isDisjoint(with: [.stage, .files, .details, .options, .pages, .editor]) { self?.update() }
        }
        update()
    }

    private func update() {
        let pages = workspace.desk.pageGrid()
        let editor = workspace.isEditing ? editor?() : nil
        let next: NSViewController = editor ?? (pages != nil ? grid : desk)
        guard next !== shown else { return }
        let window = view.window
        shown?.view.removeFromSuperview()
        shown?.removeFromParent()
        shown = next
        addChild(next)
        next.view.fill(view)
        // Putting a document together is done on the pages: the arrows work at once.
        if pages?.isArranging == true { window?.makeFirstResponder(grid.firstResponder) }
        editor?.focus()
    }
}

#if DEBUG
    extension MainWindowController {
        func rehearsePassword() { workspace.act { $0.askPasswords() } }
        func rehearseOptions() { panel.rehearseOptions() }
        func rehearseDrop() { drop.show(true) }
        var rehearsedGrid: PageGridController { grid }

        func rehearseSearch(_ word: String) {
            search.beginSearchInteraction()
            search.searchField.stringValue = word
            workspace.act { $0.searchFor(typed: word) }
        }
    }
#endif
