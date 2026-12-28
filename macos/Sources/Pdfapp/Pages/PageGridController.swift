import AppKit
import PdfappCore

/// The pages, one by one: to put a document together, or to choose some for a tool that takes a range.
@MainActor
final class PageGridController: NSViewController, NSCollectionViewDataSource, NSCollectionViewDelegate {
    private let workspace: Workspace
    private let drop: DropHandler
    private let previews: PagePreviews
    private let layout = DeskLayout()
    private let scroll = NSScrollView()
    private let collection = DeskCollectionView()
    private let mark = InsertionMark()
    private let bar = PageGridBar()
    private let roof = RoofView()
    /// What is in the collection view.
    private var tiles: [Tile] = []

    /// The pages shown now, in order.
    private var pages: [GridPage] = []
    /// Where a selection made with Shift starts, and where it has arrived.
    private var anchor = 0
    private var focus = 0
    /// The click or the rectangle going on, if any, and how many there have been.
    private var gesture: Int?
    private var gestures = 0

    var onAddFiles: (() -> Void)?

    private static let sides: ClosedRange<CGFloat> = 84...420
    private static let usualSide: CGFloat = 122
    private static let sideName = "page-width"

    init(workspace: Workspace, drop: DropHandler) {
        self.workspace = workspace
        self.drop = drop
        previews = PagePreviews(service: workspace.service, executor: workspace.executor)
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    private var editor: PageEditor? { workspace.pageEditor }
    private var chooser: PageChooser? { workspace.pageChooser }
    /// During a job the pages can only be looked at.
    private var isOpen: Bool { workspace.stage == .options }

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
        bar.onRemove = { [workspace] in workspace.remove(Set(workspace.files.map(\.id))) }
        view = root

        collection.onGesture = { [weak self] begins in
            guard let self else { return }
            if begins { self.gestures += 1 }
            self.gesture = begins ? self.gestures : nil
        }
        previews.onReady = { [weak self] in self?.drawn($0) }
        workspace.observe { [weak self] in self?.update($0) }
        reload(selecting: nil)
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
        guard editor != nil || chooser != nil else { return }
        if change.contains(.pages), let editor {
            reload(selecting: editor.touched.isEmpty ? nil : editor.touched)
        } else if !change.isDisjoint(with: [.stage, .files, .options, .details]) {
            reload(selecting: nil)
        }
    }

    private func reload(selecting chosen: Set<Int>?) {
        let kept = chosen ?? selectedIDs
        // Always made again: the same file can have its pages in another order, or in another number.
        if let editor {
            pages = editor.pages
        } else if let chooser {
            pages = (0..<chooser.count).map { GridPage(id: $0, source: 0, page: $0) }
        }
        let shown = chooser?.item ?? editor?.sources.first
        let isAnother = shownItem !== shown
        shownItem = shown

        let tiles = pages.compactMap { page in item(page).map { Tile(id: page.id, file: $0.id, page: page.page) } }
        fitRows()
        let isReloaded = tiles != self.tiles
        let spoken = collection.spoken.flatMap { self.tiles.indices.contains($0) ? ($0, self.tiles[$0]) : nil }
        if isReloaded {
            self.tiles = tiles
            collection.reloadSoftly(!isAnother)
        }
        if let chooser {
            select(IndexSet(chooser.selection.pages))
        } else {
            select(IndexSet(pages.indices.filter { kept.contains(pages[$0].id) }))
        }
        if let chosen, let first = pages.firstIndex(where: { chosen.contains($0.id) }) {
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

    private func tile(at path: IndexPath) -> Tile? { tiles.indices.contains(path.item) ? tiles[path.item] : nil }

    /// What a place in the grid stands for. It carries the page itself, and not only a number: what is chosen is
    /// always what is seen.
    private struct Tile: Hashable {
        let id: Int
        let file: UUID
        let page: Int
    }

    /// The document whose pages are shown, to tell when it is another one.
    private weak var shownItem: DocumentItem?

    private func item(_ page: GridPage) -> DocumentItem? {
        if let editor { return editor.sources.indices.contains(page.source) ? editor.sources[page.source] : nil }
        return chooser?.item
    }

    private func size(_ page: GridPage) -> CGSize? {
        guard let sizes = item(page)?.document?.pages, sizes.indices.contains(page.page) else { return nil }
        return CGSize(width: CGFloat(sizes[page.page].width), height: CGFloat(sizes[page.page].height))
    }

    /// Rows only as high as the tallest page.
    private func fitRows() {
        var tallest: CGFloat = 0
        for page in pages {
            guard let size = size(page) else { continue }
            tallest = max(tallest, size.height / max(size.width, 1))
            if tallest >= DeskGrid.aspects.upperBound { break }
        }
        let aspect = tallest == 0 ? DeskGrid.aspects.upperBound : max(tallest, DeskGrid.aspects.lowerBound)
        guard aspect != layout.aspect else { return }
        layout.aspect = aspect
        layout.invalidateLayout()
    }

    private func refresh() {
        for path in collection.indexPathsForVisibleItems() {
            fill(collection.item(at: path) as? PageCell, at: path.item)
        }
        let chosen = collection.selectionIndexPaths.count
        workspace.pageSelectionChanged()
        bar.show(
            count: pages.count, chosen: chooser?.isOpen == false ? 0 : chosen, file: chooser?.item.name,
            canRemove: isOpen)
    }

    private func key(_ page: GridPage) -> PagePreviews.Key? {
        guard let item = item(page) else { return nil }
        let side = max(layout.grid.cell.width, layout.grid.cell.height - layout.caption)
        let pixels = Thumbnails.pixels(for: side * (view.window?.backingScaleFactor ?? 2))
        return PagePreviews.Key(file: item.id, version: item.version, page: page.page, pixels: pixels)
    }

    private func fill(_ cell: PageCell?, at index: Int) {
        guard let cell, pages.indices.contains(index), let key = key(pages[index]) else { return }
        let page = pages[index]
        var content = PageCellView.Content(key: key, size: size(page), number: index + 1)
        if let editor {
            describe(page, at: index, of: editor, in: &content)
        } else if let chooser {
            describe(index, of: chooser, in: &content)
        }
        cell.pageView.isSelected = cell.isSelected && chooser?.isSplitting != true
        cell.pageView.show(content, image: previews.image(key))
    }

    private func describe(
        _ page: GridPage, at index: Int, of editor: PageEditor, in content: inout PageCellView.Content
    ) {
        content.angle = page.rotation
        var words = [text("app.pages.label", (index + 1).formatted())]
        let name = editor.sources[page.source].name
        if editor.isMixed {
            content.detail = "\((name as NSString).deletingPathExtension) · \(page.page + 1)"
            content.tint = Self.tints[page.source % Self.tints.count]
            words.append(text("app.pages.origin", (page.page + 1).formatted(), name))
        } else if page.page != index {
            content.detail = text("app.pages.was", (page.page + 1).formatted(.number.grouping(.never)))
            words.append(text("app.pages.was", (page.page + 1).formatted()))
        }
        if page.rotation != 0 { words.append(text("app.pages.turned", page.rotation.formatted())) }
        content.label = words.joined(separator: ", ")

        guard isOpen else { return }
        // Weak: a cell may stay, out of sight, longer than the document.
        func action(_ key: String, _ command: Command) -> NSAccessibilityCustomAction {
            NSAccessibilityCustomAction(name: text(key)) { [weak self] in
                guard let self else { return false }
                // The keyboard goes where VoiceOver is.
                self.collection.window?.makeFirstResponder(self.collection)
                self.perform(command, on: [page.id])
                return true
            }
        }
        content.actions = [
            action("app.pages.rotate-left", .rotateLeft),
            action("app.pages.rotate-right", .rotateRight),
            action("app.action.earlier", .earlier),
            action("app.action.later", .later),
            action("app.pages.duplicate", .duplicate),
            action("app.pages.delete", .delete),
        ]
    }

    private func describe(_ index: Int, of chooser: PageChooser, in content: inout PageCellView.Content) {
        content.angle = chooser.angle(of: index)
        var words = [text("app.pages.label", (index + 1).formatted())]
        if content.angle != 0 { words.append(text("app.pages.turned", content.angle.formatted())) }
        if chooser.isSplitting {
            let selection = chooser.selection
            if let part = selection.part(of: index) {
                content.detail = text("app.pages.part", (part + 1).formatted())
                content.tint = Self.tints[part % Self.tints.count]
                words.append(text("app.pages.part", (part + 1).formatted()))
            } else if !selection.parts.isEmpty {
                content.isLeftOut = true
                words.append(text("app.pages.left-out"))
            }
            let isCut = selection.isCut(before: index)
            let isInside = selection.parts.isEmpty
                || (selection.part(of: index) != nil && selection.part(of: index - 1) != nil)
            if chooser.isOpen, isOpen, index > 0, isInside {
                content.cut = (isCut, { [weak chooser] in chooser?.toggleCut(before: index) })
                content.actions = [
                    NSAccessibilityCustomAction(name: text(isCut ? "app.pages.join" : "app.pages.cut")) { [weak chooser] in
                        chooser?.toggleCut(before: index)
                        return true
                    }
                ]
            } else if isCut {
                content.cut = (true, {})
            }
        }
        content.label = words.joined(separator: ", ")
    }

    /// To tell apart files that are next to each other, not to say anything by themselves.
    private static let tints: [NSColor] = [
        .systemTeal, .systemOrange, .systemIndigo, .systemPink, .systemBrown, .systemBlue,
    ]

    // MARK: Previews

    @objc private func scrolled() {
        roof.isScrolled = scroll.contentView.bounds.minY > 1
        wantPreviews()
    }

    /// Asks for the pages in sight, then for those just below and above.
    private func wantPreviews() {
        guard view.window != nil, !pages.isEmpty else { return }
        let grid = layout.grid
        let sight = scroll.contentView.bounds
        func add(_ range: Range<Int>, to wanted: inout [(key: PagePreviews.Key, item: DocumentItem)]) {
            for index in range where pages.indices.contains(index) {
                if let key = key(pages[index]), let item = item(pages[index]) { wanted.append((key, item)) }
            }
        }
        var wanted: [(key: PagePreviews.Key, item: DocumentItem)] = []
        let seen = grid.range(in: sight)
        let margin = sight.height * 0.75
        let around = grid.range(in: sight.insetBy(dx: 0, dy: -margin))
        add(seen, to: &wanted)
        if !seen.isEmpty {
            add(seen.upperBound..<max(seen.upperBound, around.upperBound), to: &wanted)
            add(min(around.lowerBound, seen.lowerBound)..<seen.lowerBound, to: &wanted)
        }
        previews.want(wanted)
    }

    private func drawn(_ key: PagePreviews.Key) {
        for path in collection.indexPathsForVisibleItems() {
            guard let cell = collection.item(at: path) as? PageCell, cell.pageView.content?.key == key,
                let image = previews.image(key)
            else { continue }
            cell.pageView.received(image)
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

    private var selectedTiles: [Tile] {
        collection.selectionIndexPaths.compactMap(tile)
    }

    private var selectedIDs: Set<Int> { Set(selectedTiles.map(\.id)) }

    /// The pages of the document, for the tools that take a range.
    private var selectedPages: IndexSet { IndexSet(selectedTiles.map(\.page)) }

    private var selectedPositions: [Int] { collection.selectionIndexPaths.map(\.item).sorted() }

    private func select(_ positions: IndexSet) {
        let paths = Set(positions.map { IndexPath(item: $0, section: 0) })
        if collection.selectionIndexPaths != paths { collection.selectionIndexPaths = paths }
    }

    /// The person has selected something: the tool that takes a range follows.
    private func selectionChanged() {
        if let chooser, isOpen, chooser.isOpen { chooser.choose(selectedPages, gesture: gesture) }
        refresh()
    }

    func collectionView(_ view: NSCollectionView, didSelectItemsAt paths: Set<IndexPath>) {
        focus = paths.map(\.item).max() ?? focus
        if NSApp.currentEvent?.modifierFlags.contains(.shift) != true { anchor = focus }
        selectionChanged()
    }

    func collectionView(_ view: NSCollectionView, didDeselectItemsAt paths: Set<IndexPath>) { selectionChanged() }

    func collectionView(_ view: NSCollectionView, shouldSelectItemsAt paths: Set<IndexPath>) -> Set<IndexPath> {
        chooser?.isOpen == false || !isOpen ? [] : paths
    }

    func selectAllPages() {
        guard isOpen, chooser?.isOpen != false else { return }
        select(IndexSet(pages.indices))
        selectionChanged()
    }

    private func reveal(_ index: Int) {
        guard pages.indices.contains(index) else { return }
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
        guard !pages.isEmpty else { return }
        focus = min(max(index, 0), pages.count - 1)
        if !extending { anchor = focus }
        select(IndexSet(integersIn: min(anchor, focus)...max(anchor, focus)))
        reveal(focus)
        selectionChanged()
        collection.speak(focus)
    }

    // MARK: Commands

    enum Command { case rotateLeft, rotateRight, duplicate, delete, reset, earlier, later, divide, insert }

    func can(_ command: Command) -> Bool {
        guard isOpen else { return false }
        let hasSelection = !collection.selectionIndexPaths.isEmpty
        switch command {
        case .rotateLeft, .rotateRight, .duplicate, .delete, .earlier, .later: return editor != nil && hasSelection
        case .insert: return editor != nil
        case .reset: return editor?.edits.isChanged ?? false
        case .divide: return chooser?.isSplitting == true && chooser?.isOpen == true && hasSelection
        }
    }

    func perform(_ command: Command) {
        if can(command) { perform(command, on: selectedIDs) }
    }

    private func perform(_ command: Command, on ids: Set<Int>) {
        guard isOpen else { return }
        let count = counted("app.pages", ids.count)
        switch command {
        case .rotateLeft, .rotateRight:
            editor?.rotate(ids, by: command == .rotateLeft ? -90 : 90)
            announce("\(count), \(text(command == .rotateLeft ? "app.pages.rotate-left" : "app.pages.rotate-right"))")
        case .duplicate:
            editor?.duplicate(ids)
            announce("\(text("app.pages.duplicate")), \(count)")
        case .delete:
            let first = pages.firstIndex { ids.contains($0.id) } ?? 0
            editor?.remove(ids)
            // Going on deleting must not need a new selection.
            if !pages.isEmpty { go(to: first, extending: false) }
            announce("\(text("app.pages.delete")), \(count)")
        case .reset: editor?.reset()
        case .earlier: shift(ids, by: -1)
        case .later: shift(ids, by: 1)
        case .divide: chooser?.divide(around: selectedPages)
        case .insert: onAddFiles?()
        }
    }

    /// Where new pages go: after those selected, or at the end.
    var insertPosition: Int? { editor == nil ? nil : selectedPositions.last.map { $0 + 1 } }

    private func shift(_ ids: Set<Int>, by offset: Int) {
        let places = pages.indices.filter { ids.contains(pages[$0].id) }
        guard let editor, let first = places.first, let last = places.last else { return }
        editor.move(ids, to: offset < 0 ? max(0, first + offset) : min(pages.count, last + 1 + offset))
        tellPosition(of: ids)
    }

    private func tellPosition(of ids: Set<Int>) {
        guard let first = pages.firstIndex(where: { ids.contains($0.id) }) else { return }
        let place = text("app.announce.position", (first + 1).formatted(), pages.count.formatted())
        announce("\(counted("app.pages", ids.count)): \(place)")
    }

    // MARK: Dragging

    func collectionView(_ view: NSCollectionView, pasteboardWriterForItemAt path: IndexPath)
        -> NSPasteboardWriting?
    {
        guard editor != nil, isOpen, let id = tile(at: path)?.id else { return nil }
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
        guard isOpen else { return [] }
        let isOurs = info.draggingSource as? NSCollectionView === view
        if !isOurs, !drop.accepts(info) { return [] }
        // Files for a tool that takes a range are other documents: they have no place among the pages.
        guard editor != nil else { return isOurs ? [] : .copy }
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
            workspace.add(files, at: editor == nil ? nil : indexPath.item)
            return !files.isEmpty
        }
        let ids = Set(
            (info.draggingPasteboard.pasteboardItems ?? []).compactMap { $0.string(forType: .gridPage).flatMap(Int.init) })
        guard let editor, !ids.isEmpty else { return false }
        if info.draggingSourceOperationMask == .copy {
            editor.duplicate(ids, at: indexPath.item)
        } else {
            editor.move(ids, to: indexPath.item)
            tellPosition(of: ids)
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
        var isDrawn: Bool { previews.isIdle }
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
            guard isOpen, !pages.isEmpty, chooser?.isOpen != false else { return false }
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
        case .home: step = -pages.count
        case .end: step = pages.count
        case .delete, .deleteForward, .backspace:
            guard can(.delete) else { return false }
            perform(.delete)
            return true
        default: return false
        }
        guard isOpen, chooser?.isOpen != false else { return false }
        if event.modifierFlags.contains(.option), editor != nil {
            shift(selectedIDs, by: step)
            return true
        }
        if collection.selectionIndexPaths.isEmpty, abs(step) <= row {
            go(to: focus, extending: false)
            return true
        }
        // A line up or down that does not exist is not a jump to the first or the last page.
        let target = focus + step
        let isInside = pages.indices.contains(target)
        if !isInside, abs(step) == row, row > 1 { return true }
        go(to: target, extending: isExtending)
        return true
    }

    func menu(for path: IndexPath?) -> NSMenu? {
        guard let path, isOpen else { return nil }
        if editor != nil, !collection.selectionIndexPaths.contains(path) {
            go(to: path.item, extending: false)
        }
        let menu = NSMenu()
        func add(_ key: String, _ action: Selector) { menu.addItem(withTitle: text(key), action: action, keyEquivalent: "") }
        if editor != nil {
            add("app.pages.rotate-left", #selector(MainWindowController.rotatePagesLeft))
            add("app.pages.rotate-right", #selector(MainWindowController.rotatePagesRight))
            menu.addItem(.separator())
            add("app.action.earlier", #selector(MainWindowController.moveEarlier))
            add("app.action.later", #selector(MainWindowController.moveLater))
            add("app.pages.duplicate", #selector(MainWindowController.duplicatePages))
            add("app.pages.insert", #selector(MainWindowController.addFiles))
            menu.addItem(.separator())
            add("app.pages.delete", #selector(MainWindowController.delete(_:)))
        } else if chooser?.isSplitting == true {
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
