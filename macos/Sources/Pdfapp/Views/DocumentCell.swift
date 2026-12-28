import AppKit
import PdfappCore

/// A document on the desk: its first page, its name and what is known of it.
final class DocumentCell: NSCollectionViewItem {
    static let identifier = NSUserInterfaceItemIdentifier("document")

    private var cell: DocumentCellView { view as! DocumentCellView }

    override func loadView() { view = DocumentCellView() }

    override var isSelected: Bool { didSet { cell.isSelected = isSelected } }

    override var highlightState: NSCollectionViewItem.HighlightState {
        didSet { cell.isSelected = isSelected || highlightState == .forSelection }
    }

    /// The sheet alone: the standard picture would leave out what is drawn by layers.
    override var draggingImageComponents: [NSDraggingImageComponent] {
        let component = NSDraggingImageComponent(key: .icon)
        component.contents = cell.page.picture()
        component.frame = view.convert(cell.page.sheetFrame, from: cell.page)
        return [component]
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        cell.reset()
    }

    func show(_ content: DocumentCellView.Content, thumbnails: Thumbnails) {
        cell.show(content, thumbnails: thumbnails)
    }
}

final class DocumentCellView: NSView {
    struct Content {
        let item: DocumentItem
        /// From 1, when the order matters.
        var number: Int?
        var angle = 0
        /// Whether to tell that it is signed or damaged: of a result it would say nothing true.
        var isMarked = true
        var remove: (() -> Void)?
        var unlock: (() -> Void)?
        var actions: [NSAccessibilityCustomAction] = []
    }

    let page = PageView()
    private let name = NSTextField(labelWithString: "")
    private let caption = NSTextField(wrappingLabelWithString: "")
    private let number = NumberBadge()
    private let warning = symbolView(
        "exclamationmark.triangle.fill", size: 15, weight: .medium, color: .systemOrange)
    private let signature = SignatureBadge()
    private let removeButton = NSButton()
    private let unlockButton = NSButton()

    private var content: Content?
    private var loading: Operation?
    private var loaded: (id: UUID, version: Int, pixels: UInt32)?

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        layer?.cornerRadius = 10
        layer?.cornerCurve = .continuous

        name.font = .systemFont(ofSize: NSFont.systemFontSize, weight: .medium)
        name.alignment = .center
        name.maximumNumberOfLines = 2
        name.lineBreakMode = .byWordWrapping
        name.cell?.wraps = true
        name.cell?.truncatesLastVisibleLine = true
        caption.font = .caption
        caption.textColor = .secondaryLabelColor
        caption.alignment = .center
        caption.maximumNumberOfLines = 2
        caption.cell?.truncatesLastVisibleLine = true
        caption.isSelectable = false

        let cross = NSImage(systemSymbolName: "xmark.circle.fill", accessibilityDescription: nil)?
            .withSymbolConfiguration(
                .init(pointSize: 16, weight: .medium).applying(
                    .init(paletteColors: [.white, NSColor(white: 0.2, alpha: 0.75)])))
        removeButton.image = cross
        removeButton.isBordered = false
        removeButton.isHidden = true
        removeButton.toolTip = text("app.action.remove")
        removeButton.setAccessibilityLabel(text("app.action.remove"))

        unlockButton.title = text("app.action.enter-password")
        unlockButton.bezelStyle = .push
        unlockButton.controlSize = .small
        unlockButton.isHidden = true

        for view in [page, name, caption, number, warning, signature, removeButton, unlockButton] { addSubview(view) }
        reset()
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var isFlipped: Bool { true }
    override var wantsUpdateLayer: Bool { true }

    var isSelected = false {
        didSet {
            needsDisplay = true
            setAccessibilitySelected(isSelected)
        }
    }

    override func updateLayer() {
        let color = NSColor.controlAccentColor.withAlphaComponent(0.16)
        layer?.backgroundColor = isSelected ? color.cgColor : nil
    }

    func reset() {
        loading?.cancel()
        loading = nil
        loaded = nil
        content = nil
        page.image = nil
        page.setAngle(0, animated: false)
        removeButton.isHidden = true
    }

    func show(_ content: Content, thumbnails: Thumbnails) {
        let isSame = self.content?.item.id == content.item.id
        self.content = content
        let item = content.item

        name.stringValue = item.name
        name.toolTip = item.url.path
        let mark = content.isMarked ? item.mark : nil
        caption.stringValue = item.jobFailure ?? [item.caption, mark].compactMap { $0 }.joined(separator: "\n")
        caption.toolTip = caption.stringValue
        number.number = content.number

        var isBad = item.jobFailure != nil
        var isLocked = false
        switch item.state {
        case .failed:
            isBad = true
            page.setSymbol("doc.questionmark")
        case .locked:
            isLocked = true
            page.setSymbol("lock.fill")
        case .checking, .pdf, .image:
            page.setSymbol(nil)
        }
        let document = content.isMarked ? item.document : nil
        warning.isHidden = !isBad && document?.damaged != true
        signature.isHidden = document?.signed != true
        page.pageSize = item.firstPage.map { CGSize(width: CGFloat($0.width), height: CGFloat($0.height)) }
        page.setAngle(content.angle, animated: isSame)
        unlockButton.isHidden = !isLocked || content.unlock == nil
        unlockButton.onAction { content.unlock?() }
        removeButton.onAction { content.remove?() }
        if content.remove == nil { removeButton.isHidden = true }

        let position = content.number.map { "\($0). " } ?? ""
        let words = caption.stringValue.replacingOccurrences(of: "\n", with: ", ")
        setAccessibilityLabel("\(position)\(item.name), \(words)")
        setAccessibilityCustomActions(content.actions)

        loadImage(thumbnails)
        needsLayout = true
    }

    private func loadImage(_ thumbnails: Thumbnails) {
        guard let item = content?.item, item.firstPage != nil else { return }
        let length = max(bounds.width, bounds.height - DeskGrid.captionHeight) * (window?.backingScaleFactor ?? 2)
        let pixels = Thumbnails.pixels(for: length)
        guard bounds.width > 1, loaded?.id != item.id || loaded?.version != item.version || loaded?.pixels != pixels else { return }
        loaded = (item.id, item.version, pixels)
        loading?.cancel()
        loading = thumbnails.image(of: item, length: length) { [weak self] image in
            guard let self, self.content?.item.id == item.id else { return }
            let isFirst = self.page.image == nil
            self.page.image = image
            guard isFirst, !Motion.isReduced else { return }
            let fade = CATransition()
            fade.type = .fade
            fade.duration = 0.15
            self.page.layer?.add(fade, forKey: "appear")
        }
    }

    /// The window has become larger: the image may need more pixels.
    func resized(_ thumbnails: Thumbnails) { loadImage(thumbnails) }

    override func layout() {
        super.layout()
        let padding = DeskGrid.padding
        let textTop = bounds.height - DeskGrid.captionHeight
        let width = bounds.width - 2 * padding
        page.frame = CGRect(x: padding, y: padding, width: width, height: textTop - padding - 4)
        page.layoutSubtreeIfNeeded()
        let room = CGRect(x: 0, y: 0, width: bounds.width - 8, height: 100)
        let nameHeight = min(name.cell?.cellSize(forBounds: room).height ?? 17, 34)
        name.frame = CGRect(x: 4, y: textTop + 4, width: room.width, height: nameHeight)
        let captionTop = textTop + 5 + nameHeight
        if unlockButton.isHidden {
            caption.frame = CGRect(x: 4, y: captionTop, width: room.width, height: 30)
        } else {
            caption.frame = CGRect(x: 4, y: captionTop, width: room.width, height: 15)
            let size = unlockButton.fittingSize
            let buttonWidth = min(size.width, bounds.width - 8)
            unlockButton.frame = CGRect(
                x: (bounds.width - buttonWidth) / 2, y: captionTop + 17, width: buttonWidth, height: size.height)
        }

        // The badges sit on the corners of the sheet, whose shape changes with the document.
        let sheet = convert(page.sheetFrame, from: page)
        number.frame = CGRect(x: sheet.minX - 9, y: sheet.minY - 9, width: number.fittingWidth, height: 22)
        removeButton.frame = CGRect(x: sheet.maxX - 12, y: sheet.minY - 10, width: 22, height: 22)
        warning.frame = CGRect(x: sheet.maxX - 13, y: sheet.maxY - 14, width: 22, height: 20)
        signature.frame = CGRect(x: sheet.minX - 9, y: sheet.maxY - 15, width: 28, height: 22)
    }

    // MARK: The button to remove, shown under the pointer

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(
            NSTrackingArea(
                rect: .zero, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    override func mouseEntered(with event: NSEvent) { removeButton.isHidden = content?.remove == nil }
    override func mouseExited(with event: NSEvent) { removeButton.isHidden = true }
}

/// The sign of a signed document.
private final class SignatureBadge: NSView {
    private let symbol = symbolView("signature", size: 12, weight: .semibold, color: .white)

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = 11
        symbol.fill(self)
        setAccessibilityElement(false)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var wantsUpdateLayer: Bool { true }
    override func updateLayer() { layer?.backgroundColor = NSColor.controlAccentColor.cgColor }
}

/// The place of a document in the result.
private final class NumberBadge: NSView {
    private let label = NSTextField(labelWithString: "")

    var number: Int? {
        didSet {
            isHidden = number == nil
            label.stringValue = number.map(String.init) ?? ""
            needsLayout = true
        }
    }

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = 11
        label.font = .monospacedDigitSystemFont(ofSize: 11, weight: .semibold)
        label.alignment = .center
        addSubview(label)
        setAccessibilityElement(false)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    var fittingWidth: CGFloat { max(22, label.fittingSize.width + 5) }

    override var wantsUpdateLayer: Bool { true }

    override func updateLayer() {
        layer?.backgroundColor = NSColor.controlAccentColor.cgColor
        label.textColor = .white
    }

    override func layout() {
        super.layout()
        let height = label.fittingSize.height
        label.frame = CGRect(x: 0, y: (bounds.height - height) / 2, width: bounds.width, height: height)
    }
}
