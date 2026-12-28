import AppKit
import PdfappCore

/// A page in the grid: its sheet, its number and where it comes from.
final class PageCell: NSCollectionViewItem {
    static let identifier = NSUserInterfaceItemIdentifier("page")

    var pageView: PageCellView { view as! PageCellView }

    override func loadView() { view = PageCellView() }

    override var isSelected: Bool { didSet { pageView.isSelected = isSelected } }

    override var highlightState: NSCollectionViewItem.HighlightState {
        didSet { pageView.isSelected = isSelected || highlightState == .forSelection }
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        pageView.reset()
    }

    /// The sheet alone: the standard picture would leave out what is drawn by layers.
    override var draggingImageComponents: [NSDraggingImageComponent] {
        let component = NSDraggingImageComponent(key: .icon)
        component.contents = pageView.sheet.picture()
        component.frame = view.convert(pageView.sheet.sheetFrame, from: pageView.sheet)
        return [component]
    }
}

final class PageCellView: NSView {
    struct Content {
        var key: PagePreviews.Key
        var size: CGSize?
        /// The place in the document, from 1.
        var number: Int
        /// Where it comes from, or in which file it goes.
        var detail: String?
        /// Tells the files apart at a glance.
        var tint: NSColor?
        var angle = 0
        /// Not in the result.
        var isLeftOut = false
        /// The document is cut before this page. `nil` when it cannot be.
        var cut: (isCut: Bool, toggle: () -> Void)?
        var label = ""
        var actions: [NSAccessibilityCustomAction] = []
    }

    /// Room for the two lines under the sheet.
    static let captionHeight: CGFloat = 42

    let sheet = PageView()
    private let number = NumberPill()
    private let detail = NSTextField(labelWithString: "")
    private let dot = NSView()
    private let cut = CutButton()
    private(set) var content: Content?

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        detail.font = .caption
        detail.textColor = .secondaryLabelColor
        detail.lineBreakMode = .byTruncatingMiddle
        dot.wantsLayer = true
        dot.layer?.cornerRadius = 3
        for view in [sheet, number, detail, dot, cut] { addSubview(view) }
        cut.isHidden = true
        setAccessibilityElement(true)
        setAccessibilityRole(.cell)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var isFlipped: Bool { true }

    var isSelected = false {
        didSet {
            sheet.isRinged = isSelected
            number.isSelected = isSelected
            setAccessibilitySelected(isSelected)
        }
    }

    /// Being dragged to another place.
    var isLifted = false { didSet { alpha() } }

    private func alpha() {
        sheet.alphaValue = isLifted ? 0.35 : content?.isLeftOut == true ? 0.4 : 1
        detail.alphaValue = isLifted ? 0.35 : 1
    }

    func reset() {
        content = nil
        sheet.image = nil
        sheet.setAngle(0, animated: false)
        isLifted = false
        cut.isHidden = true
    }

    func show(_ next: Content, image: CGImage?) {
        let isSame = content?.key.file == next.key.file && content?.key.page == next.key.page
            && content?.key.version == next.key.version
        content = next
        sheet.pageSize = next.size
        if sheet.image !== image { sheet.image = image }
        sheet.setAngle(next.angle, animated: isSame)
        number.text = next.number.formatted(.number.grouping(.never))
        detail.stringValue = next.detail ?? ""
        detail.isHidden = next.detail == nil
        dot.isHidden = next.tint == nil || next.detail == nil
        dot.layer?.backgroundColor = next.tint?.cgColor
        cut.isCut = next.cut?.isCut ?? false
        cut.isHidden = next.cut == nil || !(cut.isCut || isHovered)
        cut.onAction { next.cut?.toggle() }
        setAccessibilityLabel(next.label)
        setAccessibilityCustomActions(next.actions)
        alpha()
        needsLayout = true
    }

    /// The page has just been drawn.
    func received(_ image: CGImage) {
        let isFirst = sheet.image == nil
        sheet.image = image
        guard isFirst, !Motion.isReduced else { return }
        let fade = CATransition()
        fade.type = .fade
        fade.duration = 0.12
        sheet.layer?.add(fade, forKey: "appear")
    }

    override func layout() {
        super.layout()
        let padding = DeskGrid.padding
        // All the space between two pages is on the left of the second one, with the mark of the cut inside.
        let textTop = bounds.height - Self.captionHeight
        let width = bounds.width - 2 * padding
        sheet.frame = CGRect(x: 2 * padding, y: padding, width: width, height: textTop - padding - 4)
        sheet.layoutSubtreeIfNeeded()
        let middle = sheet.frame.midX
        let pill = number.fittingWidth
        number.frame = CGRect(x: (middle - pill / 2).rounded(), y: textTop + 3, width: pill, height: 18)
        let room = width - (dot.isHidden ? 0 : 10)
        let wide = min(ceil(detail.fittingSize.width), room)
        let start = (middle - (wide + (dot.isHidden ? 0 : 10)) / 2).rounded()
        dot.frame = CGRect(x: start, y: textTop + 28, width: 6, height: 6)
        detail.frame = CGRect(x: start + (dot.isHidden ? 0 : 10), y: textTop + 23, width: wide, height: 15)
        cut.frame = CGRect(x: 0, y: padding, width: 2 * padding, height: textTop - padding - 4)
    }

    // MARK: The button that cuts, shown under the pointer

    private var isHovered = false {
        didSet { cut.isHidden = content?.cut == nil || !(cut.isCut || isHovered) }
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(
            NSTrackingArea(
                rect: .zero, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    override func mouseEntered(with event: NSEvent) { isHovered = true }
    override func mouseExited(with event: NSEvent) { isHovered = false }
}

/// The number under a page, coloured when the page is selected.
private final class NumberPill: NSView {
    private let label = NSTextField(labelWithString: "")

    var text: String {
        get { label.stringValue }
        set {
            label.stringValue = newValue
            needsLayout = true
        }
    }

    var isSelected = false { didSet { needsDisplay = true } }

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = 9
        label.font = .monospacedDigitSystemFont(ofSize: 12, weight: .medium)
        label.alignment = .center
        addSubview(label)
        setAccessibilityElement(false)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    var fittingWidth: CGFloat { max(26, ceil(label.fittingSize.width) + 10) }

    override var wantsUpdateLayer: Bool { true }

    override func updateLayer() {
        layer?.backgroundColor = isSelected ? NSColor.controlAccentColor.cgColor : nil
        label.textColor = isSelected ? .white : .labelColor
    }

    override func layout() {
        super.layout()
        let height = label.fittingSize.height
        label.frame = CGRect(x: 0, y: ((bounds.height - height) / 2).rounded(), width: bounds.width, height: height)
    }
}

/// The line between two pages where the document is cut. Clicking it cuts, or joins again.
private final class CutButton: NSButton {
    var isCut = false {
        didSet {
            needsDisplay = true
            let name = text(isCut ? "app.pages.join" : "app.pages.cut")
            toolTip = name
            setAccessibilityLabel(name)
        }
    }

    init() {
        super.init(frame: .zero)
        isBordered = false
        title = ""
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override func draw(_ dirtyRect: NSRect) {
        let color = isCut ? NSColor.controlAccentColor : .tertiaryLabelColor
        color.set()
        let line = NSBezierPath()
        line.move(to: NSPoint(x: bounds.midX, y: 2))
        line.line(to: NSPoint(x: bounds.midX, y: bounds.maxY - 2))
        line.lineWidth = 1.5
        line.setLineDash([4, 4], count: 2, phase: 0)
        line.stroke()
        let circle = NSRect(x: bounds.midX - 10, y: bounds.midY - 10, width: 20, height: 20)
        (isCut ? color : NSColor.desk).setFill()
        NSBezierPath(ovalIn: circle).fill()
        let configuration = NSImage.SymbolConfiguration(pointSize: 11, weight: .semibold)
            .applying(.init(paletteColors: [isCut ? .white : .secondaryLabelColor]))
        let image = NSImage(systemSymbolName: "scissors", accessibilityDescription: nil)?
            .withSymbolConfiguration(configuration)
        if let image {
            let size = image.size
            image.draw(in: NSRect(
                x: circle.midX - size.width / 2, y: circle.midY - size.height / 2, width: size.width,
                height: size.height))
        }
    }
}
