import AppKit
import PdfappCore

/// The first page of a document as a sheet of paper, in the largest size that fits.
final class PageView: NSView {
    private let sheet = CALayer()
    private let symbol = CALayer()
    private var symbolName: String?

    var image: NSImage? { didSet { needsLayout = true } }
    /// Of the page, to have the right shape before the image is ready. A4 when it is not known.
    var pageSize: CGSize? { didSet { if pageSize != oldValue { needsLayout = true } } }
    /// Clockwise degrees: shows the effect of a rotation before doing it.
    private(set) var angle = 0

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        layer?.masksToBounds = false
        sheet.contentsGravity = .resizeAspectFill
        sheet.minificationFilter = .trilinear
        sheet.shadowOffset = CGSize(width: 0, height: -1)
        sheet.shadowRadius = 5
        sheet.borderWidth = 0.5
        layer?.addSublayer(sheet)
        symbol.contentsGravity = .center
        layer?.addSublayer(symbol)
        setAccessibilityElement(false)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var wantsUpdateLayer: Bool { true }

    /// The place of the sheet, after its rotation.
    var sheetFrame: CGRect { sheet.frame }

    func setAngle(_ angle: Int, animated: Bool) {
        guard angle != self.angle else { return }
        self.angle = angle
        arrange(animated: animated && !Motion.isReduced)
    }

    /// A symbol in the middle of an empty sheet, such as a lock.
    func setSymbol(_ name: String?) {
        guard name != symbolName else { return }
        symbolName = name
        needsLayout = true
        needsDisplay = true
    }

    override func updateLayer() {
        let isDark = effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
        sheet.backgroundColor = CGColor(gray: isDark ? 0.9 : 1, alpha: 1)
        sheet.borderColor = CGColor(gray: 0, alpha: isDark ? 0 : 0.14)
        sheet.shadowOpacity = isDark ? 0.5 : 0.16
        let configuration = NSImage.SymbolConfiguration(pointSize: 26, weight: .regular)
            .applying(.init(paletteColors: [NSColor(white: 0.55, alpha: 1)]))
        let picture = symbolName.flatMap {
            NSImage(systemSymbolName: $0, accessibilityDescription: nil)?.withSymbolConfiguration(configuration)
        }
        symbol.contentsScale = window?.backingScaleFactor ?? 2
        symbol.contents = picture?.layerContents(forContentsScale: symbol.contentsScale)
    }

    override func layout() {
        super.layout()
        arrange(animated: false)
    }

    private func arrange(animated: Bool) {
        let page = pageSize ?? CGSize(width: 595, height: 842)
        let isTurned = angle % 180 != 0
        let shown = isTurned ? CGSize(width: page.height, height: page.width) : page
        let scale = min(bounds.width / max(shown.width, 1), bounds.height / max(shown.height, 1))
        let size = CGSize(
            width: max(8, (page.width * scale).rounded()), height: max(8, (page.height * scale).rounded()))

        CATransaction.begin()
        CATransaction.setDisableActions(!animated)
        CATransaction.setAnimationDuration(0.25)
        sheet.bounds = CGRect(origin: .zero, size: size)
        // Standing on the bottom of its space, near its name.
        sheet.position = CGPoint(x: bounds.midX, y: shown.height * scale / 2)
        sheet.transform = CATransform3DMakeRotation(-CGFloat(angle) * .pi / 180, 0, 0, 1)
        sheet.shadowPath = CGPath(rect: sheet.bounds, transform: nil)
        sheet.contentsScale = window?.backingScaleFactor ?? 2
        sheet.contents = image
        symbol.bounds = CGRect(x: 0, y: 0, width: 60, height: 60)
        symbol.position = sheet.position
        CATransaction.commit()
    }
}
