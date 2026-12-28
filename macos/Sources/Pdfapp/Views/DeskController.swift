import AppKit
import PdfappCore

/// The left side of the window: the documents, or an invitation to bring some.
///
/// A tool that works on single pages will have its own view in this place: see `MainWindowController`.
@MainActor
final class DeskController: NSViewController, NSCollectionViewDataSource, NSCollectionViewDelegate {
    private let workspace: Workspace
    private let thumbnails: Thumbnails
    private let drop: DropHandler
    private let layout = DeskLayout()
    private let scroll = NSScrollView()
    private let collection = DeskCollectionView()
    private let empty: EmptyDeskView
    private let toast = ToastView()
    private let mark = InsertionMark()
    private let roof = RoofView()
    /// The documents in the collection view.
    private var ids: [UUID] = []

    /// Asks for the password of a file.
    var onUnlock: ((DocumentItem) -> Void)?
    var onChooseFiles: (() -> Void)?

    init(workspace: Workspace, thumbnails: Thumbnails, drop: DropHandler) {
        self.workspace = workspace
        self.thumbnails = thumbnails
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
        for case let cell as DocumentCell in collection.visibleItems() {
            (cell.view as? DocumentCellView)?.resized(thumbnails)
        }
    }

    var firstResponder: NSView { collection }

    @objc private func scrolled() { roof.isScrolled = scroll.contentView.bounds.minY > 1 }

    // MARK: Showing the documents

    private func update(_ change: Workspace.Change) {
        if !change.isDisjoint(with: [.files, .stage]) { reload(animated: view.window != nil) }
        if !change.isDisjoint(with: [.files, .stage, .details]) { fitRows() }
        if !change.isDisjoint(with: [.files, .stage, .details, .options]) { refresh() }
    }

    private func reload(animated: Bool) {
        let ids = workspace.shown.map(\.id)
        empty.isHidden = !ids.isEmpty
        scroll.isHidden = ids.isEmpty
        empty.accepts = workspace.tool.map { ($0.acceptsPdf, $0.acceptsImages) } ?? (true, true)
        guard self.ids != ids else { return }
        // Loading again forgets the selection.
        let selected = workspace.returned.isEmpty ? selection : workspace.returned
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

    private func id(at path: IndexPath) -> UUID? { ids.indices.contains(path.item) ? ids[path.item] : nil }

    private func restore(_ selected: Set<UUID>) {
        let paths = Set(ids.indices.filter { selected.contains(ids[$0]) }.map { IndexPath(item: $0, section: 0) })
        if collection.selectionIndexPaths != paths { collection.selectionIndexPaths = paths }
    }

    private func fitRows() {
        // A file not known yet counts as a portrait page, the most common.
        let aspects = workspace.shown.map { item in
            item.firstPage.map { CGFloat($0.height / max($0.width, 1)) } ?? DeskGrid.aspects.upperBound
        }
        let limits = DeskGrid.aspects
        let tallest = min(max(aspects.max() ?? limits.upperBound, limits.lowerBound), limits.upperBound)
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

    private func fill(_ cell: DocumentCell?, id: UUID) {
        guard let cell, let index = workspace.shown.firstIndex(where: { $0.id == id }) else { return }
        let item = workspace.shown[index]
        let isEditable = canEdit
        var content = DocumentCellView.Content(item: item)
        content.isMarked = workspace.stage != .results
        content.number = isEditable && isOrdered && workspace.files.count > 1 ? index + 1 : nil
        content.angle = workspace.previewAngle(of: item)
        if isEditable {
            content.remove = { [weak self] in self?.workspace.remove([id]) }
            content.unlock = { [weak self] in self?.onUnlock?(item) }
            content.actions = actions(for: item, at: index)
        }
        cell.show(content, thumbnails: thumbnails)
    }

    private func actions(for item: DocumentItem, at index: Int) -> [NSAccessibilityCustomAction] {
        func action(_ key: String, _ run: @escaping () -> Void) -> NSAccessibilityCustomAction {
            NSAccessibilityCustomAction(name: text(key)) { [weak self] in
                guard let self else { return false }
                // The keyboard goes where VoiceOver is.
                self.collection.window?.makeFirstResponder(self.collection)
                run()
                return true
            }
        }
        var actions = [action("app.action.remove") { [weak self] in self?.remove([item.id]) }]
        if item.isFailed { actions.append(action("app.action.retry") { [workspace] in workspace.retry { $0 === item } }) }
        if isOrdered {
            actions.append(action("app.action.earlier") { [weak self] in self?.shift([item.id], by: -1) })
            actions.append(action("app.action.later") { [weak self] in self?.shift([item.id], by: 1) })
        }
        return actions
    }

    private var canEdit: Bool { workspace.stage == .tools || workspace.stage == .options }

    /// The files make one result, so their order can be changed.
    private var isOrdered: Bool { workspace.tool?.together ?? false }

    // MARK: Selection

    var selection: Set<UUID> {
        Set(collection.selectionIndexPaths.compactMap(id))
    }

    private var selectedItems: [DocumentItem] {
        let ids = selection
        return workspace.shown.filter { ids.contains($0.id) }
    }

    /// What the menu commands work on: the selected documents, or the only one there is.
    var target: [DocumentItem] {
        selectedItems.isEmpty && workspace.shown.count == 1 ? workspace.shown : selectedItems
    }

    var canRemove: Bool { canEdit && !selection.isEmpty }

    func removeSelection() {
        if canRemove { remove(selection) }
    }

    /// Removes some files and goes on from the one that takes their place.
    private func remove(_ ids: Set<UUID>) {
        let first = self.ids.firstIndex { ids.contains($0) } ?? 0
        workspace.remove(ids)
        select(min(first, workspace.shown.count - 1))
    }

    var canShift: Bool { canEdit && isOrdered && !selection.isEmpty }

    func shiftSelection(by offset: Int) { if canShift { shift(selection, by: offset) } }

    private func shift(_ ids: Set<UUID>, by offset: Int) {
        let places = workspace.files.indices.filter { ids.contains(workspace.files[$0].id) }
        guard let first = places.first, let last = places.last else { return }
        workspace.move(ids, to: offset < 0 ? max(0, first - 1) : min(workspace.files.count, last + 2))
        if let index = workspace.files.firstIndex(where: { ids.contains($0.id) }) {
            collection.speak(index)
            announce(text("app.announce.position", (index + 1).formatted(), workspace.files.count.formatted()))
        }
    }

    private func select(_ index: Int) {
        guard index >= 0, index < workspace.shown.count else { return }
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
        guard let id = id(at: path),
            let item = workspace.shown.first(where: { $0.id == id })
        else { return nil }
        if workspace.stage == .results { return item.url as NSURL }
        guard canEdit, isOrdered else { return nil }
        let writer = NSPasteboardItem()
        writer.setString(id.uuidString, forType: .deskItem)
        return writer
    }

    func collectionView(
        _ view: NSCollectionView, validateDrop info: NSDraggingInfo,
        proposedIndexPath path: AutoreleasingUnsafeMutablePointer<NSIndexPath>,
        dropOperation operation: UnsafeMutablePointer<NSCollectionView.DropOperation>
    ) -> NSDragOperation {
        guard info.draggingSource as? NSCollectionView === view, canEdit, isOrdered else { return [] }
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
            .compactMap { $0.string(forType: .deskItem).flatMap(UUID.init) }
        workspace.move(Set(ids), to: indexPath.item)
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
        if canEdit {
            menu.addItem(.separator())
            if target.contains(where: \.isFailed) {
                menu.addItem(withTitle: text("app.action.retry"), action: #selector(MainWindowController.retryFiles), keyEquivalent: "")
            }
            if isOrdered {
                menu.addItem(withTitle: text("app.action.earlier"), action: #selector(MainWindowController.moveEarlier), keyEquivalent: "")
                menu.addItem(withTitle: text("app.action.later"), action: #selector(MainWindowController.moveLater), keyEquivalent: "")
            }
            menu.addItem(withTitle: text("app.action.remove"), action: #selector(MainWindowController.delete(_:)), keyEquivalent: "")
        }
        return menu
    }

    func doubleClicked(_ path: IndexPath) {
        guard let id = id(at: path),
            let item = workspace.shown.first(where: { $0.id == id })
        else { return }
        if item.state == .locked, canEdit { onUnlock?(item) } else { NSWorkspace.shared.open(item.url) }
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
    private let label = Label("", font: .systemFont(ofSize: 12, weight: .medium), lines: 2)
    private var hiding: DispatchWorkItem?

    init() {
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
        label.setContentHuggingPriority(.defaultHigh, for: .horizontal)
        label.fill(self, insets: NSEdgeInsets(top: 9, left: 14, bottom: 9, right: 14))
        alphaValue = 0
        isHidden = true
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    func show(_ message: String) {
        label.stringValue = message
        isHidden = false
        Motion.animate { animator().alphaValue = 1 }
        hiding?.cancel()
        let work = DispatchWorkItem { [weak self] in
            Motion.animate(0.2, { self?.animator().alphaValue = 0 }, then: { self?.isHidden = true })
        }
        hiding = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 4, execute: work)
    }
}
