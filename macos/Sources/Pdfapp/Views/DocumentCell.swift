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

    func show(_ content: DocumentCellView.Content, image: CGImage?) { cell.show(content, image: image) }

    /// The first page has just been drawn.
    func received(_ image: CGImage) { cell.page.received(image) }
}

final class DocumentCellView: NSView {
    struct Content {
        let file: DeskFile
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
        content = nil
        page.image = nil
        page.setAngle(0, animated: false)
        removeButton.isHidden = true
    }

    func show(_ content: Content, image: CGImage?) {
        let file = content.file
        let isSame = self.content?.file.id == file.id
        self.content = content

        let words = [file.caption, file.mark ?? ""].filter { !$0.isEmpty }
        name.stringValue = file.displayName
        name.toolTip = file.path
        caption.stringValue = words.joined(separator: "\n")
        caption.toolTip = caption.stringValue
        number.number = file.number.map(Int.init)

        switch file.state {
        case .failed: page.setSymbol("doc.questionmark")
        case .locked: page.setSymbol("lock.fill")
        case .checking, .ready: page.setSymbol(nil)
        }
        warning.isHidden = !file.hasWarning
        signature.isHidden = !file.isSigned
        page.pageSize = file.size?.cgSize
        if page.image !== image { page.image = image }
        page.setAngle(Int(file.angle), animated: isSame)
        unlockButton.isHidden = file.state != .locked || content.unlock == nil
        unlockButton.onAction { content.unlock?() }
        removeButton.onAction { content.remove?() }
        if content.remove == nil { removeButton.isHidden = true }

        let position = file.number.map { "\($0). " } ?? ""
        setAccessibilityLabel(position + ([file.displayName] + words).joined(separator: ", "))
        setAccessibilityCustomActions(content.actions)
        needsLayout = true
    }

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
