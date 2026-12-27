import AppKit

/// What happens to the files dropped on the window, wherever they are dropped.
@MainActor
final class DropHandler {
    var canAdd: ((URL) -> Bool)?
    var isOpen: (() -> Bool)?
    var onDrop: (([URL]) -> Void)?
    fileprivate let views = NSHashTable<DropView>.weakObjects()

    func show(_ isOver: Bool) {
        views.allObjects.forEach { $0.setHighlighted(isOver) }
    }

    func files(_ info: NSDraggingInfo) -> [URL] {
        // The results of this very window are not new files.
        if info.draggingSource is DeskCollectionView { return [] }
        let options: [NSPasteboard.ReadingOptionKey: Any] = [.urlReadingFileURLsOnly: true]
        let urls = info.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: options)
        return urls as? [URL] ?? []
    }

    /// The answer for the drag in progress: it is asked again at every movement of the pointer.
    private var answer: (drag: Int, isAccepted: Bool)?

    func accepts(_ info: NSDraggingInfo) -> Bool {
        guard isOpen?() ?? false else { return false }
        if let answer, answer.drag == info.draggingSequenceNumber { return answer.isAccepted }
        let isAccepted = files(info).contains { $0.hasDirectoryPath || canAdd?($0) ?? false }
        answer = (info.draggingSequenceNumber, isAccepted)
        return isAccepted
    }
}

/// Behind the title of the window, so that what scrolls does not end up under the words.
final class RoofView: NSView {
    private let line = CALayer()

    var isScrolled = false { didSet { if isScrolled != oldValue { needsDisplay = true } } }

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        layer?.addSublayer(line)
        setAccessibilityElement(false)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var wantsUpdateLayer: Bool { true }

    override func updateLayer() {
        layer?.backgroundColor = NSColor.desk.cgColor
        line.backgroundColor = isScrolled ? NSColor.separatorColor.cgColor : nil
    }

    override func layout() {
        super.layout()
        line.frame = CGRect(x: 0, y: 0, width: bounds.width, height: 1)
    }

    /// The window can still be moved by its title.
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

/// A side of the window that takes files. Both sides light up together, because it makes no difference.
final class DropView: NSView {
    private let handler: DropHandler
    private let frameLayer = CAShapeLayer()

    var color = NSColor.clear

    /// Draws the frame around itself while files are over the window.
    var isHighlightShown = false
    var onHover: ((Bool) -> Void)?

    init(handler: DropHandler) {
        self.handler = handler
        super.init(frame: .zero)
        wantsLayer = true
        registerForDraggedTypes([.fileURL])
        handler.views.add(self)
        frameLayer.opacity = 0
        frameLayer.zPosition = 10
        frameLayer.fillColor = nil
        frameLayer.lineWidth = 3
        layer?.addSublayer(frameLayer)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var wantsUpdateLayer: Bool { true }
    override func updateLayer() { layer?.backgroundColor = color.cgColor }

    fileprivate func setHighlighted(_ isOver: Bool) {
        onHover?(isOver)
        guard isHighlightShown else { return }
        effectiveAppearance.performAsCurrentDrawingAppearance {
            frameLayer.strokeColor = NSColor.controlAccentColor.cgColor
        }
        let rect = safeAreaRect.insetBy(dx: 10, dy: 10)
        frameLayer.frame = bounds
        frameLayer.path = CGPath(roundedRect: rect, cornerWidth: 14, cornerHeight: 14, transform: nil)
        CATransaction.begin()
        CATransaction.setDisableActions(Motion.isReduced)
        CATransaction.setAnimationDuration(0.15)
        frameLayer.opacity = isOver ? 1 : 0
        CATransaction.commit()
    }

    override func draggingEntered(_ info: NSDraggingInfo) -> NSDragOperation {
        let accepted = handler.accepts(info)
        handler.show(accepted)
        return accepted ? .copy : []
    }

    override func draggingUpdated(_ info: NSDraggingInfo) -> NSDragOperation {
        handler.accepts(info) ? .copy : []
    }

    override func draggingExited(_ info: NSDraggingInfo?) { handler.show(false) }
    override func draggingEnded(_ info: NSDraggingInfo) { handler.show(false) }

    override func performDragOperation(_ info: NSDraggingInfo) -> Bool {
        let files = handler.files(info)
        handler.show(false)
        guard !files.isEmpty else { return false }
        handler.onDrop?(files)
        return true
    }
}
