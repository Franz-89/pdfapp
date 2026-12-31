import AppKit
import PdfappCore

/// The pages in small, beside the large ones: to go through the document.
@MainActor
final class ThumbnailsController: NSViewController, NSTableViewDataSource, NSTableViewDelegate {
    static let width: CGFloat = 172
    static let sheet: CGFloat = 140
    /// Around the sheet, with its number below.
    private static let caption: CGFloat = 40
    private static let tallest: CGFloat = 280

    private let workspace: Workspace
    private let painter: Painter
    private let table = ThumbnailTable()
    private let scroll = NSScrollView()
    private var file: UInt32?
    private var count = 0
    /// The page in sight is being marked: nobody has chosen it here.
    private var isFollowing = false
    /// The document may have been opened again, with pages of other sizes.
    var isOld = false
    /// The person has finished here.
    var onDone: (() -> Void)?
    var onEscape: (() -> Void)?

    init(workspace: Workspace, painter: Painter) {
        self.workspace = workspace
        self.painter = painter
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override func loadView() {
        table.addTableColumn(NSTableColumn(identifier: .init("page")))
        table.headerView = nil
        table.style = .plain
        table.backgroundColor = .clear
        table.intercellSpacing = .zero
        table.selectionHighlightStyle = .none
        table.allowsEmptySelection = true
        table.dataSource = self
        table.delegate = self
        // Also a click on the page that is already marked.
        table.target = self
        table.action = #selector(clicked)
        table.onPointer = { [weak self] in self?.onEscape?() }
        table.onEscape = { [weak self] in self?.onEscape?() }
        table.setAccessibilityLabel(text("app.editor.pages"))
        scroll.documentView = table
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.automaticallyAdjustsContentInsets = false
        scroll.contentInsets = NSEdgeInsets(top: 8, left: 0, bottom: 8, right: 0)
        scroll.contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(
            self, selector: #selector(wantPictures), name: NSView.boundsDidChangeNotification, object: scroll.contentView)
        view = scroll
    }

    override func viewDidLayout() {
        super.viewDidLayout()
        wantPictures()
    }

    private func size(_ page: Int) -> CGSize {
        let size = workspace.canvas.pageSize(page: UInt32(page))?.cgSize ?? CGSize(width: 595, height: 842)
        let scale = min(Self.sheet / max(size.width, 1), Self.tallest / max(size.height, 1))
        return CGSize(width: size.width * scale, height: size.height * scale)
    }

    /// Without `added` what is on the pages is not painted again: a long text is not done for every letter.
    func refresh(current: Int, added: Bool = true) {
        let (file, count) = (workspace.canvas.file(), Int(workspace.canvas.pageCount()))
        if isOld || file != self.file || count != self.count {
            (self.file, self.count, isOld) = (file, count, false)
            table.reloadData()
        }
        if current != table.selectedRow, current < count {
            isFollowing = true
            table.selectRowIndexes([current], byExtendingSelection: false)
            isFollowing = false
            table.scrollRowToVisible(current)
        }
        if added { eachInSight { self.fill($1, $0) } }
        wantPictures()
    }

    private func eachInSight(_ run: (Int, ThumbnailCell) -> Void) {
        table.enumerateAvailableRowViews { row, index in
            if let cell = row.view(atColumn: 0) as? ThumbnailCell { run(index, cell) }
        }
    }

    // MARK: The table

    func numberOfRows(in table: NSTableView) -> Int { count }
    func tableView(_ table: NSTableView, heightOfRow row: Int) -> CGFloat { size(row).height + Self.caption }

    func tableView(_ table: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        let identifier = NSUserInterfaceItemIdentifier("thumbnail")
        let cell = table.makeView(withIdentifier: identifier, owner: nil) as? ThumbnailCell ?? ThumbnailCell()
        cell.identifier = identifier
        fill(cell, row)
        return cell
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        eachInSight { $1.isChosen = table.isRowSelected($0) }
        guard !isFollowing, table.selectedRow >= 0 else { return }
        let page = UInt32(table.selectedRow)
        workspace.edit { $0.goTo(page: page) }
        onDone?()
    }

    @objc private func clicked() { onDone?() }

    func clear() {
        (file, count) = (nil, 0)
        table.reloadData()
    }

    private func request(_ page: Int) -> PreviewRequest {
        let size = size(page)
        let pixels = previewPixels(longestSide: max(size.width, size.height) * (view.window?.backingScaleFactor ?? 2))
        return PreviewRequest(file: file ?? 0, page: UInt32(page), pixels: pixels)
    }

    private func fill(_ cell: ThumbnailCell, _ page: Int) {
        cell.isChosen = table.isRowSelected(page)
        cell.setAccessibilityLabel(text("app.editor.page-of", number(page + 1), number(count)))
        let whole = workspace.canvas.pageSize(page: UInt32(page))?.cgSize
        let pixels = size(page).width * (view.window?.backingScaleFactor ?? 2) / max(whole?.width ?? 595, 1)
        let marks = workspace.canvas.marksOn(page: UInt32(page), pixelsInAPoint: pixels).compactMap { mark -> ThumbnailCell.Added? in
            guard case .object(_, let id, let by) = mark, let look = painter.look(id) else { return nil }
            return ThumbnailCell.Added(id: id, by: by, look: look)
        }
        cell.show(
            number(page + 1), size: size(page), page: whole,
            image: workspace.pictures.image(request(page)), added: marks)
    }

    /// The numbers of what is painted over the small picture of a page in sight, for the tests.
    func addedForTests(_ page: Int) -> [UInt64]? {
        var found: [UInt64]?
        eachInSight { if $0 == page { found = $1.shown } }
        return found
    }

    // MARK: Pictures

    @objc private func wantPictures() {
        guard view.window != nil, workspace.isEditing, count > 0 else { return }
        let sight = table.rows(in: scroll.contentView.bounds)
        let seen = sight.location..<(sight.location + sight.length)
        let around = max(0, seen.lowerBound - 4)..<min(count, seen.upperBound + 6)
        workspace.pictures.want(Range.bySight(seen, around: around).filter { $0 < count }.map(request))
    }

    func showDrawn() {
        eachInSight { page, cell in
            if workspace.drawn.contains(.init(file: file ?? 0, page: UInt32(page))) { fill(cell, page) }
        }
    }
}

/// The keyboard comes here with the keyboard only. A click chooses a page and leaves the keys where they were: AppKit
/// would take them after telling which page it is, and what is selected on the pages could not be moved nor deleted.
private final class ThumbnailTable: NSTableView {
    var onEscape: (() -> Void)?
    var onPointer: (() -> Void)?

    private var isPointer: Bool {
        switch NSApp.currentEvent?.type {
        case .leftMouseDown, .leftMouseUp, .leftMouseDragged, .rightMouseDown, .rightMouseUp, .pressure: true
        default: false
        }
    }

    override var acceptsFirstResponder: Bool { !isPointer && super.acceptsFirstResponder }

    /// Also when it is given the keyboard without being asked whether it wants it.
    override func becomeFirstResponder() -> Bool {
        if isPointer { DispatchQueue.main.async { [weak self] in self?.onPointer?() } }
        return super.becomeFirstResponder()
    }

    override func keyDown(with event: NSEvent) {
        if event.keyCode == 53, let onEscape { onEscape() } else { super.keyDown(with: event) }
    }
}

/// A page in small: what is added to it is there too.
private final class ThumbnailCell: NSView {
    struct Added: Equatable {
        let id: UInt64
        let by: EditorPoint
        let look: PaintedLook

        static func == (one: Added, other: Added) -> Bool { one.id == other.id && one.by == other.by }
    }

    private let sheet = CALayer()
    private let ring = CALayer()
    private let label = NSTextField(labelWithString: "")
    private let pill = NSView()
    private var image: CGImage?
    private var added: [Added] = []
    var shown: [UInt64] { added.map(\.id) }
    private var page = CGSize.zero
    private var size = CGSize.zero

    var isChosen = false { didSet { if isChosen != oldValue { needsDisplay = true } } }

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        ring.cornerRadius = 4
        sheet.borderWidth = 0.5
        sheet.contentsGravity = .resize
        layer?.addSublayer(ring)
        layer?.addSublayer(sheet)
        pill.wantsLayer = true
        pill.layer?.cornerRadius = 8
        addSubview(pill)
        label.font = .monospacedDigitSystemFont(ofSize: 11, weight: .medium)
        label.alignment = .center
        addSubview(label)
        setAccessibilityElement(true)
        setAccessibilityRole(.cell)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var isFlipped: Bool { true }
    override var wantsUpdateLayer: Bool { true }

    func show(_ number: String, size: CGSize, page: CGSize?, image: CGImage?, added: [Added]) {
        label.stringValue = number
        let page = page ?? size
        let isSame = image === self.image && added == self.added && size == self.size && page == self.page
        guard !isSame else { return }
        (self.size, self.page, self.image, self.added) = (size, page, image, added)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        sheet.contents = added.isEmpty ? image : painted()
        CATransaction.commit()
        needsLayout = true
    }

    private func painted() -> CGImage? {
        let pixels = window?.backingScaleFactor ?? 2
        let (width, height) = (Int((size.width * pixels).rounded()), Int((size.height * pixels).rounded()))
        guard width > 0, height > 0,
            let context = CGContext(
                data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0, space: Painter.colors,
                bitmapInfo: CGImageAlphaInfo.noneSkipFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)
        else { return image }
        let whole = CGRect(x: 0, y: 0, width: width, height: height)
        context.setFillColor(.white)
        context.fill(whole)
        if let image { context.draw(image, in: whole) }
        context.translateBy(x: 0, y: whole.height)
        context.scaleBy(x: whole.width / page.width, y: -whole.height / page.height)
        for one in added {
            context.saveGState()
            context.translateBy(x: one.by.x, y: one.by.y)
            one.look.paint(in: context)
            context.restoreGState()
        }
        return context.makeImage()
    }

    override func updateLayer() {
        ring.borderWidth = isChosen ? 2.5 : 0
        ring.borderColor = NSColor.controlAccentColor.cgColor
        sheet.backgroundColor = .white
        sheet.borderColor = CGColor(gray: 0, alpha: 0.16)
        pill.layer?.backgroundColor = isChosen ? NSColor.controlAccentColor.cgColor : nil
        label.textColor = isChosen ? .alternateSelectedControlTextColor : .secondaryLabelColor
    }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        sheet.frame = CGRect(x: ((bounds.width - size.width) / 2).rounded(), y: 8, width: size.width, height: size.height)
        ring.frame = sheet.frame.insetBy(dx: -4.5, dy: -4.5)
        CATransaction.commit()
        let width = max(24, label.intrinsicContentSize.width + 12)
        pill.frame = NSRect(x: (bounds.width - width) / 2, y: sheet.frame.maxY + 9, width: width, height: 16)
        label.frame = pill.frame.offsetBy(dx: 0, dy: 1)
    }
}
