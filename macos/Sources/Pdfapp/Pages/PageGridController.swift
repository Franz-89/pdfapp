import AppKit
import PdfappCore

/// The pages, one by one: to put a document together, or to choose some for a tool that takes a range.
@MainActor
final class PageGridController: NSViewController, NSCollectionViewDataSource, NSCollectionViewDelegate {
    private let workspace: Workspace
    private let drop: DropHandler
    private let layout = DeskLayout()
    private let scroll = NSScrollView()
    private let collection = DeskCollectionView()
    private let mark = InsertionMark()
    private let bar = PageGridBar()
    private let roof = RoofView()
    /// What is in the collection view. A tile says which page it is, and not only its place: what is chosen is always
    /// what is seen.
    private var tiles: [PageTile] = []
    /// Which document the pages are of, to tell when it is another one.
    private var set: PageSet?
    /// Where a selection made with Shift starts, and where it has arrived.
    private var anchor = 0
    private var focus = 0
    /// A click or a rectangle that selects is going on.
    private var isInGesture = false

    var onAddFiles: (() -> Void)?

    private static let sides: ClosedRange<CGFloat> = 84...420
    private static let usualSide: CGFloat = 122
    private static let sideName = "page-width"

    init(workspace: Workspace, drop: DropHandler) {
        self.workspace = workspace
        self.drop = drop
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    private var desk: Desk { workspace.desk }
    /// The pages can be selected now, and not only looked at as during a job.
    private var isOpen: Bool { desk.pageGrid()?.isOpen ?? false }
    /// A document is being put together.
    private var isArranging: Bool { desk.pageGrid()?.isArranging ?? false }

    override func loadView() {
        let root = DropView(handler: drop)
        root.isHighlightShown = true
        root.color = .desk

        let saved = CGFloat(UserDefaults.standard.double(forKey: Self.sideName))
        layout.side = Self.sides.contains(saved) ? saved : Self.usualSide
        layout.caption = PageCellView.captionHeight
        layout.shift = -DeskGrid.padding
        collection.collectionViewLayout = layout
        collection.isSelectable = true
        collection.allowsMultipleSelection = true
        collection.allowsEmptySelection = true
        collection.backgroundColors = [.clear]
        collection.delegate = self
        collection.keys = self
        collection.register(PageCell.self, forItemWithIdentifier: PageCell.identifier)
        collection.registerForDraggedTypes([.gridPage, .fileURL])
        collection.setDraggingSourceOperationMask([.move, .copy], forLocal: true)
        collection.setDraggingSourceOperationMask([], forLocal: false)
        collection.setAccessibilityLabel(text("app.group.pages"))
        collection.onDragLeft = { [weak self] in self?.mark.isHidden = true }
        collection.selectsOnFocus = false
        collection.onSelectAll = { [weak self] in self?.selectAllPages() }
        collection.onMagnify = { [weak self] in self?.zoom(by: 1 + $0) }
        collection.addSubview(mark)

        collection.dataSource = self
        layout.onChange = { [weak self] in self?.wantPreviews() }

        scroll.documentView = collection
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.automaticallyAdjustsContentInsets = false
        scroll.contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(
            self, selector: #selector(scrolled), name: NSView.boundsDidChangeNotification, object: scroll.contentView)
        for view in [scroll, bar, roof] as [NSView] {
            view.translatesAutoresizingMaskIntoConstraints = false
            root.addSubview(view)
        }
        NSLayoutConstraint.activate([
            scroll.topAnchor.constraint(equalTo: root.topAnchor),
            scroll.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            scroll.bottomAnchor.constraint(equalTo: bar.topAnchor),
            roof.topAnchor.constraint(equalTo: root.topAnchor),
            roof.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            roof.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            roof.bottomAnchor.constraint(equalTo: root.safeAreaLayoutGuide.topAnchor),
            bar.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            bar.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            bar.bottomAnchor.constraint(equalTo: root.bottomAnchor),
            bar.heightAnchor.constraint(equalToConstant: 38),
        ])
        bar.slider.minValue = Self.sides.lowerBound
        bar.slider.maxValue = Self.sides.upperBound
        bar.slider.doubleValue = layout.side ?? Self.usualSide
        bar.slider.onAction { [weak self] in self?.zoom(to: self?.bar.slider.doubleValue ?? Self.usualSide) }
        bar.onRemove = { [workspace] in workspace.act { $0.remove(ids: $0.shown()) } }
        view = root

        collection.onGesture = { [weak self] begins in
            guard let self else { return }
            // All that one click or one rectangle chooses is one change.
            self.desk.endSweep()
            self.isInGesture = begins
        }
        workspace.observe { [weak self] in self?.update($0) }
        reload(showing: [])
    }

    override func viewDidLayout() {
        super.viewDidLayout()
        let top = view.safeAreaInsets.top
        if layout.top != top {
            layout.top = top
            scroll.scrollerInsets = NSEdgeInsets(top: top, left: 0, bottom: 0, right: 0)
            layout.invalidateLayout()
        }
        wantPreviews()
    }

    var firstResponder: NSView { collection }

    // MARK: Showing the pages

    private func update(_ change: Workspace.Change) {
        guard desk.pageGrid() != nil else { return }
        if change.contains(.pages) {
            reload(showing: Set(desk.touchedPages()))
        } else if !change.isDisjoint(with: [.stage, .files, .options, .details]) {
            reload(showing: [])
        }
        if change.contains(.previews) { showDrawn() }
    }

    /// `touched` are the pages that have just moved or been made, to bring in sight.
    private func reload(showing touched: Set<UInt32>) {
        let set = desk.pageGrid()?.set
        let isAnother = set != self.set
        self.set = set
        let tiles = desk.pageTiles()
        let isReloaded = tiles != self.tiles
        let spoken = collection.spoken.flatMap { self.tiles.indices.contains($0) ? ($0, self.tiles[$0]) : nil }
        if isReloaded {
            self.tiles = tiles
            collection.reloadSoftly(!isAnother)
        }
        // The sheets take their new size before their pictures are asked for.
        fitRows()
        collection.layoutSubtreeIfNeeded()
        let chosen = Set(desk.pagesToSelect())
        select(IndexSet(tiles.indices.filter { chosen.contains(tiles[$0].id) }))
        if let first = tiles.firstIndex(where: { touched.contains($0.id) }) {
            anchor = first
            focus = first
            reveal(first)
            collection.speakAgain(first, instead: nil)
        } else if isReloaded {
            let first = collection.selectionIndexPaths.map(\.item).min()
            collection.speakAgain(first, instead: spoken.map { tiles.firstIndex(of: $1) ?? $0 })
        }
        refresh()
        wantPreviews()
    }

    func collectionView(_ view: NSCollectionView, numberOfItemsInSection section: Int) -> Int { tiles.count }

    func collectionView(_ view: NSCollectionView, itemForRepresentedObjectAt path: IndexPath) -> NSCollectionViewItem {
        let cell = view.makeItem(withIdentifier: PageCell.identifier, for: path)
        fill(cell as? PageCell, at: path.item)
        return cell
    }

    private func tile(at path: IndexPath) -> PageTile? { tiles.indices.contains(path.item) ? tiles[path.item] : nil }

    /// Rows only as high as the tallest page.
    private func fitRows() {
        let limits = DeskGrid.aspects
        let aspect = desk.tallestPage().map { max($0, limits.lowerBound) } ?? limits.upperBound
        guard aspect != layout.aspect else { return }
        layout.aspect = aspect
        layout.invalidateLayout()
    }

    private func refresh() {
        for path in collection.indexPathsForVisibleItems() {
            fill(collection.item(at: path) as? PageCell, at: path.item)
        }
        workspace.pageSelectionChanged()
        let grid = desk.pageGrid()
        var name: String?
        if case .chosen(let file) = grid?.set { name = desk.file(id: file)?.displayName }
        bar.show(
            count: tiles.count, chosen: grid?.isChosenByHand == true ? collection.selectionIndexPaths.count : 0, file: name,
            canRemove: desk.canEditFiles())
    }

    private func request(_ tile: PageTile) -> PreviewRequest {
        let side = max(layout.grid.cell.width, layout.grid.cell.height - layout.caption)
        let pixels = previewPixels(longestSide: side * (view.window?.backingScaleFactor ?? 2))
        return PreviewRequest(file: tile.file, page: tile.page, pixels: pixels)
    }

    private func fill(_ cell: PageCell?, at index: Int) {
        guard let cell, let page = desk.page(index: UInt32(index)) else { return }
        var content = PageCellView.Content(page: page, request: request(page.tile))
        let number = page.tile.page
        content.toggleCut = { [weak self] in self?.workspace.act { _ = $0.toggleCut(page: number) } }
        content.actions = actions(for: page)
        cell.pageView.isSelected = cell.isSelected && desk.pageGrid()?.isSplitting != true
        cell.pageView.show(content, image: workspace.pictures.image(content.request))
    }

    private func actions(for page: DeskPage) -> [NSAccessibilityCustomAction] {
        if let cut = page.cut, cut.canChange {
            let number = page.tile.page
            return [
                NSAccessibilityCustomAction(name: text(cut.isMade ? "app.pages.join" : "app.pages.cut")) { [weak self] in
                    self?.workspace.act { _ = $0.toggleCut(page: number) }
                    return true
                }
            ]
        }
        guard isArranging, isOpen else { return [] }
        // Weak: a cell may stay, out of sight, longer than the document.
        func action(_ key: String, _ command: PageCommand) -> NSAccessibilityCustomAction {
            NSAccessibilityCustomAction(name: text(key)) { [weak self] in
                guard let self else { return false }
                // The keyboard goes where VoiceOver is.
                self.collection.window?.makeFirstResponder(self.collection)
                self.perform(command, on: [page.tile.id])
                return true
            }
        }
        return [
            action("app.pages.rotate-left", .rotateLeft),
            action("app.pages.rotate-right", .rotateRight),
            action("app.action.earlier", .earlier),
            action("app.action.later", .later),
            action("app.pages.duplicate", .duplicate),
            action("app.pages.delete", .delete),
        ]
    }

    // MARK: Previews

    @objc private func scrolled() {
        roof.isScrolled = scroll.contentView.bounds.minY > 1
        wantPreviews()
    }

    /// Asks for the pages in sight, then for those just below and above.
    private func wantPreviews() {
        guard view.window != nil, desk.pageGrid() != nil, !tiles.isEmpty else { return }
        // A cell filled when the sheets had another size would wait for a picture that nobody asks for any more.
        for path in collection.indexPathsForVisibleItems() {
            guard let tile = tile(at: path), let cell = collection.item(at: path) as? PageCell else { continue }
            if cell.pageView.content?.request != request(tile) { fill(cell, at: path.item) }
        }
        let sight = scroll.contentView.bounds
        let around = layout.grid.range(in: sight.insetBy(dx: 0, dy: -sight.height * 0.75))
        let places = Range.bySight(layout.grid.range(in: sight), around: around)
        workspace.pictures.want(places.filter(tiles.indices.contains).map { request(tiles[$0]) })
    }

    private func showDrawn() {
        for case let cell as PageCell in collection.visibleItems() {
            if let request = cell.pageView.content?.request { workspace.showDrawn(request, on: cell.pageView.sheet) }
        }
    }

    // MARK: Zoom

    func zoom(by factor: CGFloat) { zoom(to: (layout.side ?? Self.usualSide) * factor) }

    private func zoom(to side: CGFloat) {
        let side = min(max(side, Self.sides.lowerBound), Self.sides.upperBound).rounded()
        guard side != layout.side else { return }
        // What is in the middle stays in the middle.
        let sight = scroll.contentView.bounds
        let centre = layout.grid.range(in: CGRect(x: 0, y: sight.midY, width: 1, height: 1)).first
        layout.side = side
        layout.invalidateLayout()
        collection.layoutSubtreeIfNeeded()
        if let centre {
            let target = layout.grid.frame(centre).midY - sight.height / 2
            let last = max(0, layout.grid.contentSize.height - sight.height)
            collection.scroll(NSPoint(x: 0, y: min(max(target, 0), last)))
        }
        bar.slider.doubleValue = side
        UserDefaults.standard.set(Double(side), forKey: Self.sideName)
        refresh()
        wantPreviews()
    }

    // MARK: Selection

    private var selectedTiles: [PageTile] {
        collection.selectionIndexPaths.compactMap(tile)
    }

    private var selectedIDs: Set<UInt32> { Set(selectedTiles.map(\.id)) }

    private var selectedPositions: [Int] { collection.selectionIndexPaths.map(\.item).sorted() }

    private func select(_ positions: IndexSet) {
        let paths = Set(positions.map { IndexPath(item: $0, section: 0) })
        if collection.selectionIndexPaths != paths { collection.selectionIndexPaths = paths }
    }

    /// The person has selected something: the tool that takes a range follows.
    private func selectionChanged() {
        if isOpen {
            let tiles = selectedTiles
            let (isArranging, isInGesture) = (isArranging, isInGesture)
            workspace.act { desk in
                if isArranging {
                    desk.selectPages(ids: tiles.map(\.id))
                } else {
                    desk.choosePages(chosen: tiles.map(\.page), isSweep: isInGesture)
                }
            }
        }
        refresh()
    }

    func collectionView(_ view: NSCollectionView, didSelectItemsAt paths: Set<IndexPath>) {
        focus = paths.map(\.item).max() ?? focus
        if NSApp.currentEvent?.modifierFlags.contains(.shift) != true { anchor = focus }
        selectionChanged()
    }

    func collectionView(_ view: NSCollectionView, didDeselectItemsAt paths: Set<IndexPath>) { selectionChanged() }

    func collectionView(_ view: NSCollectionView, shouldSelectItemsAt paths: Set<IndexPath>) -> Set<IndexPath> {
        isOpen ? paths : []
    }

    func selectAllPages() {
        guard isOpen else { return }
        select(IndexSet(tiles.indices))
        selectionChanged()
    }

    private func reveal(_ index: Int) {
        guard tiles.indices.contains(index) else { return }
        // Clear of the toolbar, which covers the top.
        let frame = layout.grid.frame(index)
        let sight = scroll.contentView.bounds
        var y = sight.minY
        if frame.minY - layout.top - 8 < sight.minY { y = frame.minY - layout.top - 8 }
        if frame.maxY + 8 > sight.maxY { y = frame.maxY + 8 - sight.height }
        guard y != sight.minY else { return }
        let last = max(0, layout.grid.contentSize.height - sight.height)
        collection.scroll(NSPoint(x: 0, y: min(max(y, 0), last)))
    }

    private func go(to index: Int, extending: Bool) {
        guard !tiles.isEmpty else { return }
        focus = min(max(index, 0), tiles.count - 1)
        if !extending { anchor = focus }
        select(IndexSet(integersIn: min(anchor, focus)...max(anchor, focus)))
        reveal(focus)
        selectionChanged()
        collection.speak(focus)
    }

    // MARK: Commands

    func can(_ command: PageCommand) -> Bool {
        desk.canDoWithPages(command: command, hasSelection: !collection.selectionIndexPaths.isEmpty)
    }

    func perform(_ command: PageCommand) {
        if can(command) { perform(command, on: selectedIDs) }
    }

    private func perform(_ command: PageCommand, on ids: Set<UInt32>) {
        if command == .insert { return onAddFiles?() ?? () }
        let first = tiles.firstIndex { ids.contains($0.id) } ?? 0
        let said = workspace.act { $0.doWithPages(command: command, ids: Array(ids)) }
        guard let said else { return }
        switch command {
        case .delete:
            // Going on deleting must not need a new selection.
            if !tiles.isEmpty { go(to: first, extending: false) }
            announce(said)
        case .earlier, .later: tellPosition(said, of: ids)
        default: announce(said)
        }
    }

    /// Where new pages go: after those selected, or at the end.
    var insertPosition: Int? { desk.insertPosition(selected: Array(selectedIDs)).map(Int.init) }

    private func shift(_ ids: Set<UInt32>, by offset: Int) {
        tellPosition(workspace.act { $0.shiftPages(ids: Array(ids), by: Int32(clamping: offset)) }, of: ids)
    }

    private func tellPosition(_ said: String?, of ids: Set<UInt32>) {
        if let said { announce("\(counted("app.pages", ids.count)): \(said)") }
    }

    // MARK: Dragging

    func collectionView(_ view: NSCollectionView, pasteboardWriterForItemAt path: IndexPath)
        -> NSPasteboardWriting?
    {
        guard isArranging, isOpen, let id = tile(at: path)?.id else { return nil }
        let writer = NSPasteboardItem()
        writer.setString(String(id), forType: .gridPage)
        return writer
    }

    func collectionView(
        _ view: NSCollectionView, draggingSession session: NSDraggingSession, willBeginAt point: NSPoint,
        forItemsAt paths: Set<IndexPath>
    ) { lift(paths) }

    func collectionView(
        _ view: NSCollectionView, draggingSession session: NSDraggingSession, endedAt point: NSPoint,
        dragOperation operation: NSDragOperation
    ) {
        lift([])
        mark.isHidden = true
    }

    private func lift(_ paths: Set<IndexPath>) {
        for path in collection.indexPathsForVisibleItems() {
            (collection.item(at: path) as? PageCell)?.pageView.isLifted = paths.contains(path)
        }
    }

    func collectionView(
        _ view: NSCollectionView, validateDrop info: NSDraggingInfo,
        proposedIndexPath path: AutoreleasingUnsafeMutablePointer<NSIndexPath>,
        dropOperation operation: UnsafeMutablePointer<NSCollectionView.DropOperation>
    ) -> NSDragOperation {
        guard desk.stage() == .options else { return [] }
        let isOurs = info.draggingSource as? NSCollectionView === view
        if !isOurs, !drop.accepts(info) { return [] }
        // Files for a tool that takes a range are other documents: they have no place among the pages.
        guard isArranging else { return isOurs ? [] : .copy }
        let gap = layout.grid.gap(at: view.convert(info.draggingLocation, from: nil))
        operation.pointee = .before
        path.pointee = NSIndexPath(forItem: gap, inSection: 0)
        mark.show(at: gap, in: layout.grid, offset: DeskGrid.padding, caption: layout.caption)
        if !isOurs { return .copy }
        // With Option the system offers only to copy.
        return info.draggingSourceOperationMask == .copy ? .copy : .move
    }

    func collectionView(
        _ view: NSCollectionView, acceptDrop info: NSDraggingInfo, indexPath: IndexPath,
        dropOperation: NSCollectionView.DropOperation
    ) -> Bool {
        mark.isHidden = true
        guard info.draggingSource as? NSCollectionView === view else {
            let files = drop.files(info)
            workspace.add(files, at: isArranging ? indexPath.item : nil)
            return !files.isEmpty
        }
        let ids = (info.draggingPasteboard.pasteboardItems ?? [])
            .compactMap { $0.string(forType: .gridPage).flatMap(UInt32.init) }
        guard isArranging, !ids.isEmpty else { return false }
        let position = UInt32(indexPath.item)
        if info.draggingSourceOperationMask == .copy {
            workspace.act { $0.copyPages(ids: ids, position: position) }
        } else {
            tellPosition(workspace.act { $0.movePages(ids: ids, position: position) }, of: Set(ids))
        }
        return true
    }

    #if DEBUG
        /// As while some pages are being dragged.
        func rehearseDrag(_ first: Int, _ last: Int, to gap: Int) {
            select(IndexSet(integersIn: first...last))
            lift(collection.selectionIndexPaths)
            mark.show(at: gap, in: layout.grid, offset: DeskGrid.padding, caption: layout.caption)
        }

        func rehearseSelection(_ first: Int, _ last: Int) {
            anchor = first
            go(to: last, extending: true)
        }

        func rehearseScroll(to index: Int) { reveal(index) }
        func rehearseZoom(_ side: CGFloat) { zoom(to: side) }
    #endif
}

extension NSPasteboard.PasteboardType {
    static let gridPage = NSPasteboard.PasteboardType("local.grid-page")
}

// MARK: Keyboard and menu

extension PageGridController: DeskKeys {
    func pressed(_ event: NSEvent) -> Bool {
        let isExtending = event.modifierFlags.contains(.shift)
        if event.characters == " " {
            guard isOpen, !tiles.isEmpty else { return false }
            let chosen = IndexSet(selectedPositions)
            select(chosen.contains(focus) ? chosen.subtracting([focus]) : chosen.union([focus]))
            selectionChanged()
            return true
        }
        let row = layout.grid.columns
        let screen = max(1, Int((scroll.contentView.bounds.height - layout.top) / layout.grid.cell.height)) * row
        let step: Int
        switch event.specialKey {
        case .leftArrow: step = -1
        case .rightArrow: step = 1
        case .upArrow: step = -row
        case .downArrow: step = row
        case .pageUp: step = -screen
        case .pageDown: step = screen
        case .home: step = -tiles.count
        case .end: step = tiles.count
        case .delete, .deleteForward, .backspace:
            guard can(.delete) else { return false }
            perform(.delete)
            return true
        default: return false
        }
        guard isOpen else { return false }
        if event.modifierFlags.contains(.option), isArranging {
            shift(selectedIDs, by: step)
            return true
        }
        if collection.selectionIndexPaths.isEmpty, abs(step) <= row {
            go(to: focus, extending: false)
            return true
        }
        // A line up or down that does not exist is not a jump to the first or the last page.
        let target = focus + step
        let isInside = tiles.indices.contains(target)
        if !isInside, abs(step) == row, row > 1 { return true }
        go(to: target, extending: isExtending)
        return true
    }

    func menu(for path: IndexPath?) -> NSMenu? {
        guard let path, desk.stage() == .options else { return nil }
        if isArranging, !collection.selectionIndexPaths.contains(path) {
            go(to: path.item, extending: false)
        }
        let menu = NSMenu()
        func add(_ key: String, _ action: Selector) { menu.addItem(withTitle: text(key), action: action, keyEquivalent: "") }
        if isArranging {
            add("app.pages.rotate-left", #selector(MainWindowController.rotatePagesLeft))
            add("app.pages.rotate-right", #selector(MainWindowController.rotatePagesRight))
            menu.addItem(.separator())
            add("app.action.earlier", #selector(MainWindowController.moveEarlier))
            add("app.action.later", #selector(MainWindowController.moveLater))
            add("app.pages.duplicate", #selector(MainWindowController.duplicatePages))
            add("app.pages.insert", #selector(MainWindowController.addFiles))
            menu.addItem(.separator())
            add("app.pages.delete", #selector(MainWindowController.delete(_:)))
        } else if desk.pageGrid()?.isSplitting == true {
            add("app.pages.divide", #selector(MainWindowController.dividePages))
        } else {
            return nil
        }
        return menu
    }

    func doubleClicked(_ path: IndexPath) {}
}

/// Under the pages: how many there are, and how large they are shown.
final class PageGridBar: NSView {
    let slider = NSSlider()
    private let label = Label("", font: .systemFont(ofSize: 12), color: .secondaryLabelColor, lines: 1)
    private let remove = NSButton()
    private let line = NSBox()
    var onRemove: (() -> Void)?

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        line.boxType = .separator
        remove.image = NSImage(systemSymbolName: "xmark.circle.fill", accessibilityDescription: nil)
        remove.isBordered = false
        remove.contentTintColor = .tertiaryLabelColor
        remove.toolTip = text("app.pages.remove-file")
        remove.setAccessibilityLabel(text("app.pages.remove-file"))
        remove.onAction { [weak self] in self?.onRemove?() }
        slider.controlSize = .small
        slider.setAccessibilityLabel(text("app.pages.zoom"))
        slider.widthAnchor.constraint(equalToConstant: 110).isActive = true
        let small = symbolView("photo", size: 9, color: .tertiaryLabelColor)
        let large = symbolView("photo", size: 14, color: .tertiaryLabelColor)
        let sizes = NSStackView(views: [small, slider, large])
        sizes.spacing = 6
        for view in [line, remove, label, sizes] as [NSView] {
            view.translatesAutoresizingMaskIntoConstraints = false
            addSubview(view)
        }
        NSLayoutConstraint.activate([
            line.topAnchor.constraint(equalTo: topAnchor),
            line.leadingAnchor.constraint(equalTo: leadingAnchor),
            line.trailingAnchor.constraint(equalTo: trailingAnchor),
            label.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 18),
            label.centerYAnchor.constraint(equalTo: centerYAnchor),
            remove.leadingAnchor.constraint(equalTo: label.trailingAnchor, constant: 6),
            remove.centerYAnchor.constraint(equalTo: centerYAnchor),
            remove.trailingAnchor.constraint(lessThanOrEqualTo: sizes.leadingAnchor, constant: -16),
            sizes.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -16),
            sizes.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
        label.setContentHuggingPriority(.defaultHigh, for: .horizontal)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var wantsUpdateLayer: Bool { true }
    override func updateLayer() { layer?.backgroundColor = NSColor.desk.cgColor }

    func show(count: Int, chosen: Int, file: String?, canRemove: Bool) {
        let pages =
            chosen == 0
            ? counted("app.pages", count) : text(
                chosen == 1 ? "app.pages.chosen.one" : "app.pages.chosen.many", chosen.formatted(), count.formatted())
        label.stringValue = [file, pages].compactMap { $0 }.joined(separator: " · ")
        remove.isHidden = file == nil || !canRemove
    }
}
