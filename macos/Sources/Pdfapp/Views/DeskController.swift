import AppKit
import PdfappCore

/// The left side of the window: the documents, or an invitation to bring some.
///
/// A tool that works on single pages will have its own view in this place: see `MainWindowController`.
@MainActor
final class DeskController: NSViewController, NSCollectionViewDataSource, NSCollectionViewDelegate {
    private let workspace: Workspace
    private let drop: DropHandler
    private let layout = DeskLayout()
    private let scroll = NSScrollView()
    private let collection = DeskCollectionView()
    private let empty: EmptyDeskView
    private let toast = ToastView()
    private let mark = InsertionMark()
    private let roof = RoofView()
    /// The documents in the collection view.
    private var ids: [UInt32] = []
    /// A file removed with the pointer leaves the selection as it is.
    private var isSelectionKept = false

    var onChooseFiles: (() -> Void)?

    init(workspace: Workspace, drop: DropHandler) {
        self.workspace = workspace
        self.drop = drop
        empty = EmptyDeskView()
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override func loadView() {
        let root = DropView(handler: drop)
        root.isHighlightShown = true
        root.color = .desk
        root.onHover = { [weak self] in self?.empty.setOpen($0) }

        collection.collectionViewLayout = layout
        collection.isSelectable = true
        collection.allowsMultipleSelection = true
        collection.allowsEmptySelection = true
        collection.backgroundColors = [.clear]
        collection.delegate = self
        collection.register(DocumentCell.self, forItemWithIdentifier: DocumentCell.identifier)
        collection.registerForDraggedTypes([.deskItem])
        collection.setDraggingSourceOperationMask([.move], forLocal: true)
        collection.setDraggingSourceOperationMask([.copy], forLocal: false)
        collection.setAccessibilityLabel(text("app.desk"))
        collection.keys = self

        collection.dataSource = self
        layout.onChange = { [weak self] in self?.wantPictures() }

        collection.addSubview(mark)
        collection.onDragLeft = { [weak self] in self?.mark.isHidden = true }
        scroll.documentView = collection
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.automaticallyAdjustsContentInsets = false
        scroll.fill(root)
        roof.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(roof)
        NSLayoutConstraint.activate([
            roof.topAnchor.constraint(equalTo: root.topAnchor),
            roof.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            roof.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            roof.bottomAnchor.constraint(equalTo: root.safeAreaLayoutGuide.topAnchor),
        ])
        scroll.contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(
            self, selector: #selector(scrolled), name: NSView.boundsDidChangeNotification, object: scroll.contentView)
        empty.fill(root)
        empty.onChoose = { [weak self] in self?.onChooseFiles?() }

        toast.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(toast)
        NSLayoutConstraint.activate([
            toast.centerXAnchor.constraint(equalTo: root.centerXAnchor),
            toast.bottomAnchor.constraint(equalTo: root.safeAreaLayoutGuide.bottomAnchor, constant: -20),
            toast.widthAnchor.constraint(lessThanOrEqualTo: root.widthAnchor, constant: -40),
        ])
        view = root

        workspace.observe { [weak self] in self?.update($0) }
        workspace.onSkipped = { [weak self] message in
            self?.toast.show(message)
            announce(message)
        }
        reload(animated: false)
    }

    override func viewDidLayout() {
        super.viewDidLayout()
        let top = view.safeAreaInsets.top
        if layout.top != top {
            layout.top = top
            scroll.scrollerInsets = NSEdgeInsets(top: top, left: 0, bottom: 0, right: 0)
            layout.invalidateLayout()
        }
        wantPictures()
    }

    private var desk: Desk { workspace.desk }

    var firstResponder: NSView { collection }

    @objc private func scrolled() {
        roof.isScrolled = scroll.contentView.bounds.minY > 1
        wantPictures()
    }

    // MARK: Pictures

    private func request(_ id: UInt32) -> PreviewRequest {
        let cell = layout.grid.cell
        let side = max(cell.width, cell.height - layout.caption)
        let pixels = previewPixels(longestSide: side * (view.window?.backingScaleFactor ?? 2))
        return PreviewRequest(file: id, page: 0, pixels: pixels)
    }

    /// Asks for the pictures of what is in sight, then of what is just around, in the size they have now.
    private func wantPictures() {
        // The pages of a document may be here instead.
        guard view.window != nil, desk.pageGrid() == nil else { return }
        // A cell filled when the sheets had another size would wait for a picture that nobody asks for any more.
        for path in collection.indexPathsForVisibleItems() {
            guard let id = id(at: path), let cell = collection.item(at: path) as? DocumentCell else { continue }
            if cell.cell.content?.request != request(id) { fill(cell, id: id) }
        }
        let sight = scroll.contentView.bounds
        let around = layout.grid.range(in: sight.insetBy(dx: 0, dy: -sight.height * 0.75))
        let places = Range.bySight(layout.grid.range(in: sight), around: around)
        workspace.pictures.want(places.filter(ids.indices.contains).map { request(ids[$0]) })
    }

    private func showDrawn() {
        for case let item as DocumentCell in collection.visibleItems() {
            if let request = item.cell.content?.request { workspace.showDrawn(request, on: item.cell.page) }
        }
    }

    // MARK: Showing the documents

    private func update(_ change: Workspace.Change) {
        if !change.isDisjoint(with: [.files, .stage]) { reload(animated: view.window != nil) }
        if !change.isDisjoint(with: [.files, .stage, .details]) { fitRows() }
        if !change.isDisjoint(with: [.files, .stage, .details, .options]) {
            // The sheets take their new size before their pictures are asked for.
            collection.layoutSubtreeIfNeeded()
            refresh()
            wantPictures()
        }
        if change.contains(.previews) { showDrawn() }
    }

    private func reload(animated: Bool) {
        let ids = desk.shown()
        empty.isHidden = !ids.isEmpty
        scroll.isHidden = ids.isEmpty
        let kinds = desk.acceptedKinds()
        empty.accepts = (kinds.pdf, kinds.images)
        guard self.ids != ids else { return }
        // Loading again forgets the selection.
        let next = isSelectionKept ? [] : Set(desk.filesToSelect())
        let selected = next.isEmpty ? selection : next
        let spoken = collection.spoken.flatMap { self.ids.indices.contains($0) ? ($0, self.ids[$0]) : nil }
        self.ids = ids
        collection.reloadSoftly(animated)
        restore(selected)
        let first = ids.firstIndex { selected.contains($0) }
        collection.speakAgain(first, instead: spoken.map { ids.firstIndex(of: $1) ?? $0 })
    }

    func collectionView(_ view: NSCollectionView, numberOfItemsInSection section: Int) -> Int { ids.count }

    func collectionView(_ view: NSCollectionView, itemForRepresentedObjectAt path: IndexPath) -> NSCollectionViewItem {
        let cell = view.makeItem(withIdentifier: DocumentCell.identifier, for: path)
        fill(cell as? DocumentCell, id: ids[path.item])
        return cell
    }

    private func id(at path: IndexPath) -> UInt32? { ids.indices.contains(path.item) ? ids[path.item] : nil }

    private func restore(_ selected: Set<UInt32>) {
        let paths = Set(ids.indices.filter { selected.contains(ids[$0]) }.map { IndexPath(item: $0, section: 0) })
        if collection.selectionIndexPaths != paths { collection.selectionIndexPaths = paths }
    }

    private func fitRows() {
        // A file not known yet counts as a portrait page, the most common.
        let limits = DeskGrid.aspects
        let tallest = min(max(desk.tallestFile() ?? limits.upperBound, limits.lowerBound), limits.upperBound)
        guard tallest != layout.aspect else { return }
        layout.aspect = tallest
        layout.invalidateLayout()
    }

    private func refresh() {
        for path in collection.indexPathsForVisibleItems() {
            guard let id = id(at: path) else { continue }
            fill(collection.item(at: path) as? DocumentCell, id: id)
        }
    }

    private func fill(_ cell: DocumentCell?, id: UInt32) {
        guard let cell, let file = desk.file(id: id) else { return }
        var content = DocumentCellView.Content(file: file, request: request(id))
        if desk.canEditFiles() {
            content.remove = { [weak self] in self?.removeInPlace(id) }
            content.unlock = { [weak self] in self?.workspace.act { $0.askPassword(file: id) } }
            content.actions = actions(for: file)
        }
        cell.show(content, image: workspace.pictures.image(content.request))
    }

    private func actions(for file: DeskFile) -> [NSAccessibilityCustomAction] {
        func action(_ key: String, _ run: @escaping () -> Void) -> NSAccessibilityCustomAction {
            NSAccessibilityCustomAction(name: text(key)) { [weak self] in
                guard let self else { return false }
                // The keyboard goes where VoiceOver is.
                self.collection.window?.makeFirstResponder(self.collection)
                run()
                return true
            }
        }
        var actions = [action("app.action.remove") { [weak self] in self?.remove([file.id]) }]
        if file.state == .failed {
            actions.append(action("app.action.retry") { [workspace] in workspace.act { $0.retryFile(id: file.id) } })
        }
        if desk.canOrderFiles() {
            actions.append(action("app.action.earlier") { [weak self] in self?.shift([file.id], later: false) })
            actions.append(action("app.action.later") { [weak self] in self?.shift([file.id], later: true) })
        }
        return actions
    }

    // MARK: Selection

    var selection: Set<UInt32> {
        Set(collection.selectionIndexPaths.compactMap(id))
    }

    /// What the menu commands work on: the selected documents, or the only one there is.
    var target: [DeskFile] {
        let ids = selection
        let shown = desk.shown()
        let chosen = ids.isEmpty && shown.count == 1 ? shown : shown.filter(ids.contains)
        return chosen.compactMap { desk.file(id: $0) }
    }

    var hasTarget: Bool { !collection.selectionIndexPaths.isEmpty || desk.shown().count == 1 }

    var canRemove: Bool { desk.canEditFiles() && !collection.selectionIndexPaths.isEmpty }

    func removeSelection() {
        if canRemove { remove(selection) }
    }

    /// Removes some files and goes on from the one that takes their place.
    private func remove(_ ids: Set<UInt32>) {
        workspace.act { $0.remove(ids: Array(ids)) }
        if let next = desk.filesToSelect().first, let index = self.ids.firstIndex(of: next) { select(index) }
    }

    /// With the pointer: it is not going through the files, and what is selected has nothing to do with it.
    private func removeInPlace(_ id: UInt32) {
        isSelectionKept = true
        workspace.act { $0.remove(ids: [id]) }
        isSelectionKept = false
    }

    var canShift: Bool { desk.canOrderFiles() && !collection.selectionIndexPaths.isEmpty }

    func shiftSelection(later: Bool) { if canShift { shift(selection, later: later) } }

    private func shift(_ ids: Set<UInt32>, later: Bool) {
        let said = workspace.act { $0.shift(ids: Array(ids), later: later) }
        guard let said, let index = self.ids.firstIndex(where: ids.contains) else { return }
        collection.speak(index)
        announce(said)
    }

    private func select(_ index: Int) {
        guard index >= 0, index < ids.count else { return }
        let path = IndexPath(item: index, section: 0)
        collection.selectionIndexPaths = [path]
        collection.scrollToItems(at: [path], scrollPosition: .nearestHorizontalEdge)
        collection.speak(index)
    }

    func openTarget() { target.forEach { NSWorkspace.shared.open($0.url) } }

    func revealTarget() {
        let urls = target.map(\.url)
        if !urls.isEmpty { NSWorkspace.shared.activateFileViewerSelecting(urls) }
    }

    // MARK: Dragging the documents

    func collectionView(_ view: NSCollectionView, pasteboardWriterForItemAt path: IndexPath)
        -> NSPasteboardWriting?
    {
        guard let id = id(at: path), let file = desk.file(id: id) else { return nil }
        if desk.stage() == .results { return file.url as NSURL }
        guard desk.canOrderFiles() else { return nil }
        let writer = NSPasteboardItem()
        writer.setString(String(id), forType: .deskItem)
        return writer
    }

    func collectionView(
        _ view: NSCollectionView, validateDrop info: NSDraggingInfo,
        proposedIndexPath path: AutoreleasingUnsafeMutablePointer<NSIndexPath>,
        dropOperation operation: UnsafeMutablePointer<NSCollectionView.DropOperation>
    ) -> NSDragOperation {
        guard info.draggingSource as? NSCollectionView === view, desk.canOrderFiles() else { return [] }
        operation.pointee = .before
        let point = view.convert(info.draggingLocation, from: nil)
        let gap = layout.grid.gap(at: point)
        path.pointee = NSIndexPath(forItem: gap, inSection: 0)
        mark.show(at: gap, in: layout.grid, offset: 0, caption: layout.caption)
        return .move
    }

    func collectionView(
        _ view: NSCollectionView, acceptDrop info: NSDraggingInfo, indexPath: IndexPath,
        dropOperation: NSCollectionView.DropOperation
    ) -> Bool {
        mark.isHidden = true
        let ids = (info.draggingPasteboard.pasteboardItems ?? [])
            .compactMap { $0.string(forType: .deskItem).flatMap(UInt32.init) }
        workspace.act { $0.moveTo(ids: ids, position: UInt32(indexPath.item)) }
        return !ids.isEmpty
    }
}

extension NSPasteboard.PasteboardType {
    static let deskItem = NSPasteboard.PasteboardType("local.desk-item")
}

// MARK: Keyboard and menus of the documents

@MainActor
protocol DeskKeys: AnyObject {
    func pressed(_ event: NSEvent) -> Bool
    func menu(for path: IndexPath?) -> NSMenu?
    func doubleClicked(_ path: IndexPath)
}

extension DeskController: DeskKeys {
    func pressed(_ event: NSEvent) -> Bool {
        let direction: DeskGrid.Direction
        switch event.specialKey {
        case .leftArrow: direction = .left
        case .rightArrow: direction = .right
        case .upArrow: direction = .up
        case .downArrow: direction = .down
        case .delete, .deleteForward, .backspace:
            guard canRemove else { return false }
            removeSelection()
            return true
        default: return false
        }
        let paths = collection.selectionIndexPaths.map(\.item)
        guard let last = event.isForward ? paths.max() : paths.min() else {
            select(0)
            return true
        }
        let next = layout.grid.neighbour(of: last, direction)
        if event.modifierFlags.contains(.shift) {
            collection.selectItems(at: [IndexPath(item: next, section: 0)], scrollPosition: .nearestHorizontalEdge)
        } else {
            select(next)
        }
        return true
    }

    func menu(for path: IndexPath?) -> NSMenu? {
        guard let path else { return nil }
        if !collection.selectionIndexPaths.contains(path) { collection.selectionIndexPaths = [path] }
        let menu = NSMenu()
        menu.addItem(withTitle: text("app.menu.open"), action: #selector(MainWindowController.openDocuments), keyEquivalent: "")
        menu.addItem(withTitle: text("app.menu.reveal"), action: #selector(MainWindowController.revealDocuments), keyEquivalent: "")
        if desk.canEditFiles() {
            menu.addItem(.separator())
            if target.contains(where: { $0.state == .failed }) {
                menu.addItem(withTitle: text("app.action.retry"), action: #selector(MainWindowController.retryFiles), keyEquivalent: "")
            }
            if desk.canOrderFiles() {
                menu.addItem(withTitle: text("app.action.earlier"), action: #selector(MainWindowController.moveEarlier), keyEquivalent: "")
                menu.addItem(withTitle: text("app.action.later"), action: #selector(MainWindowController.moveLater), keyEquivalent: "")
            }
            menu.addItem(withTitle: text("app.action.remove"), action: #selector(MainWindowController.delete(_:)), keyEquivalent: "")
        }
        return menu
    }

    func doubleClicked(_ path: IndexPath) {
        guard let id = id(at: path), let file = desk.file(id: id) else { return }
        if file.state == .locked, desk.canEditFiles() {
            workspace.act { $0.askPassword(file: id) }
        } else {
            NSWorkspace.shared.open(file.url)
        }
    }
}

extension NSEvent {
    fileprivate var isForward: Bool { specialKey == .rightArrow || specialKey == .downArrow }
}

final class DeskCollectionView: NSCollectionView {
    weak var keys: DeskKeys?
    /// What was being dragged has left, or has been let go.
    var onDragLeft: (() -> Void)?
    var onMagnify: ((CGFloat) -> Void)?

    /// The place of the item VoiceOver is on. Not its view: loading or scrolling the items gives their views to
    /// others, and the cursor would be found on another item.
    private(set) var spoken: Int?

    override var accessibilityFocusedUIElement: Any? {
        if window?.firstResponder === self, let spoken, spoken < numberOfItems(inSection: 0),
            let view = item(at: IndexPath(item: spoken, section: 0))?.view
        {
            return view
        }
        return super.accessibilityFocusedUIElement
    }

    /// After loading the items again: goes to what is selected, or to the nearest to where it was.
    func speakAgain(_ selected: Int?, instead nearest: Int?) {
        let wasSpeaking = spoken != nil
        spoken = nil
        let last = numberOfItems(inSection: 0) - 1
        guard last >= 0, wasSpeaking || selected != nil, let next = selected ?? nearest else { return }
        speak(min(next, last))
    }

    /// Takes VoiceOver to an item. Only if the person was among the items: not away from a button, for example.
    func speak(_ index: Int) {
        guard window?.firstResponder === self else { return }
        layoutSubtreeIfNeeded()
        guard let view = item(at: IndexPath(item: index, section: 0))?.view else { return }
        spoken = index
        NSAccessibility.post(element: view, notification: .focusedUIElementChanged)
    }
    var onSelectAll: (() -> Void)?
    /// The button of the pointer has gone down (`true`) or up: what is selected meanwhile is one gesture.
    var onGesture: ((Bool) -> Void)?
    /// Whether arriving with the keyboard selects the first document.
    var selectsOnFocus = true

    override func selectAll(_ sender: Any?) {
        if let onSelectAll { onSelectAll() } else { super.selectAll(sender) }
    }

    /// Dragging near the top or the bottom scrolls, faster and faster towards the edge: it is the only way to
    /// take a page from one end of a long document to the other.
    override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation {
        if let clip = enclosingScrollView?.contentView {
            let edge: CGFloat = 48
            let place = clip.convert(sender.draggingLocation, from: nil).y
            let top = clip.bounds.minY + ((collectionViewLayout as? DeskLayout)?.top ?? 0)
            let depth = place < top + edge ? place - top - edge : max(0, place - clip.bounds.maxY + edge)
            let last = max(0, bounds.height - clip.bounds.height)
            let target = min(max(clip.bounds.minY + max(min(depth, edge), -edge) * 0.5, 0), last)
            if depth != 0, target != clip.bounds.minY { scroll(NSPoint(x: clip.bounds.minX, y: target)) }
        }
        return super.draggingUpdated(sender)
    }

    override func draggingExited(_ sender: NSDraggingInfo?) {
        super.draggingExited(sender)
        onDragLeft?()
    }

    override func draggingEnded(_ sender: NSDraggingInfo) {
        super.draggingEnded(sender)
        onDragLeft?()
    }

    override func magnify(with event: NSEvent) {
        if let onMagnify { onMagnify(event.magnification) } else { super.magnify(with: event) }
    }

    override func keyDown(with event: NSEvent) {
        if keys?.pressed(event) != true { super.keyDown(with: event) }
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        keys?.menu(for: indexPathForItem(at: convert(event.locationInWindow, from: nil)))
    }

    override func mouseUp(with event: NSEvent) {
        super.mouseUp(with: event)
        onGesture?(false)
    }

    override func mouseDown(with event: NSEvent) {
        onGesture?(true)
        super.mouseDown(with: event)
        guard event.clickCount == 2,
            let path = indexPathForItem(at: convert(event.locationInWindow, from: nil))
        else { return }
        keys?.doubleClicked(path)
    }

    /// Reaching the documents with the keyboard selects one, or there would be nothing to see.
    override func becomeFirstResponder() -> Bool {
        let accepted = super.becomeFirstResponder()
        if accepted, selectsOnFocus, NSApp.currentEvent?.type == .keyDown, selectionIndexPaths.isEmpty,
            numberOfSections > 0, numberOfItems(inSection: 0) > 0
        {
            selectionIndexPaths = [IndexPath(item: 0, section: 0)]
        }
        return accepted
    }
}

/// A short message that goes away by itself.
final class ToastView: NSView {
    private let label = Label("", font: .systemFont(ofSize: 12, weight: .medium), lines: 4)
    private var hiding: DispatchWorkItem?
    private let seconds: TimeInterval

    init(seconds: TimeInterval = 4) {
        self.seconds = seconds
        super.init(frame: .zero)
        let background = NSVisualEffectView()
        background.material = .popover
        background.state = .active
        background.wantsLayer = true
        background.layer?.cornerRadius = 10
        background.layer?.cornerCurve = .continuous
        background.layer?.masksToBounds = true
        background.fill(self)
        label.alignment = .center
        // The width it had when it was empty would divide the words letter by letter.
        label.followsWidth = false
        label.setContentHuggingPriority(.defaultHigh, for: .horizontal)
        // Less than what keeps a window as large as it is.
        label.setContentCompressionResistancePriority(.init(490), for: .horizontal)
        label.fill(self, insets: NSEdgeInsets(top: 9, left: 14, bottom: 9, right: 14))
        alphaValue = 0
        isHidden = true
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override func layout() {
        fitLabel()
        super.layout()
    }

    /// As wide as a line that is easy to read, or as the view behind allows.
    private func fitLabel() {
        let room = min(460, (superview?.bounds.width ?? 460) - 40) - 28
        if label.preferredMaxLayoutWidth != room { label.preferredMaxLayoutWidth = max(80, room) }
    }

    func show(_ message: String) {
        label.stringValue = message
        fitLabel()
        isHidden = false
        Motion.animate { animator().alphaValue = 1 }
        hiding?.cancel()
        let work = DispatchWorkItem { [weak self] in
            Motion.animate(0.2, { self?.animator().alphaValue = 0 }, then: { self?.isHidden = true })
        }
        hiding = work
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds, execute: work)
    }
}
