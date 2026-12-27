import AppKit

/// Three sheets of paper, drawn in code: the picture of the empty desk and of the icon of the app.
@MainActor
final class PaperStack: CALayer {
    private let sheets: [CAShapeLayer] = [CAShapeLayer(), CAShapeLayer(), CAShapeLayer()]
    private let fold = CAShapeLayer()
    private let mark = CAShapeLayer()
    private let lines = CAShapeLayer()

    /// From 0, a tidy stack, to 1, the sheets open like a fan to receive the files.
    var openness: CGFloat = 0 { didSet { arrange() } }

    struct Colors {
        var paper: CGColor
        var below: [CGColor]
        var edge: CGColor
        var line: CGColor
        var accent: CGColor
        var shadow: Float
    }

    override init() {
        super.init()
        for sheet in sheets {
            sheet.shadowOffset = CGSize(width: 0, height: -1.5)
            sheet.shadowRadius = 4
            addSublayer(sheet)
        }
        for detail in [lines, mark, fold] {
            detail.fillColor = nil
            detail.lineCap = .round
            sheets[2].addSublayer(detail)
        }
    }

    override init(layer: Any) { super.init(layer: layer) }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    func paint(_ colors: Colors) {
        for (index, sheet) in sheets.enumerated() {
            sheet.fillColor = index == 2 ? colors.paper : colors.below[index]
            sheet.strokeColor = colors.edge
            sheet.shadowColor = .black
            sheet.shadowOpacity = colors.shadow
        }
        lines.strokeColor = colors.line
        mark.strokeColor = colors.accent
        fold.fillColor = colors.below[1]
        fold.strokeColor = colors.edge
    }

    override func layoutSublayers() {
        super.layoutSublayers()
        let height = bounds.height * 0.8
        let size = CGSize(width: height * 0.74, height: height)
        let unit = height / 100
        let corner = 18 * unit

        for (index, sheet) in sheets.enumerated() {
            sheet.bounds = CGRect(origin: .zero, size: size)
            sheet.position = CGPoint(x: bounds.midX, y: bounds.midY)
            sheet.lineWidth = max(0.5, unit * 0.6)
            sheet.path = Self.sheet(size, cut: index == 2 ? corner : 0, radius: 5 * unit)
            sheet.shadowPath = sheet.path
            sheet.shadowRadius = 4 * unit
            sheet.shadowOffset = CGSize(width: 0, height: -1.5 * unit)
        }

        let folded = CGMutablePath()
        folded.move(to: CGPoint(x: size.width - corner, y: size.height))
        folded.addLine(to: CGPoint(x: size.width - corner, y: size.height - corner + 3 * unit))
        folded.addQuadCurve(
            to: CGPoint(x: size.width - corner + 3 * unit, y: size.height - corner),
            control: CGPoint(x: size.width - corner, y: size.height - corner))
        folded.addLine(to: CGPoint(x: size.width, y: size.height - corner))
        folded.closeSubpath()
        fold.path = folded
        fold.lineWidth = max(0.5, unit * 0.6)
        fold.lineJoin = .round

        func strokes(_ rows: [(y: CGFloat, width: CGFloat)]) -> CGPath {
            let path = CGMutablePath()
            for row in rows {
                path.move(to: CGPoint(x: size.width * 0.18, y: size.height * row.y))
                path.addLine(to: CGPoint(x: size.width * (0.18 + row.width), y: size.height * row.y))
            }
            return path
        }
        mark.path = strokes([(0.72, 0.3)])
        mark.lineWidth = 6 * unit
        lines.path = strokes([(0.55, 0.64), (0.42, 0.64), (0.29, 0.42)])
        lines.lineWidth = 4 * unit
        arrange()
    }

    private func arrange() {
        let angles: [CGFloat] = [9 + 9 * openness, -7 - 9 * openness, 0]
        let shift = bounds.height * 0.11 * openness
        for (sheet, (angle, offset)) in zip(sheets, zip(angles, [-shift, shift, 0])) {
            let turned = CATransform3DMakeTranslation(offset, 0, 0)
            sheet.transform = CATransform3DRotate(turned, angle * .pi / 180, 0, 0, 1)
        }
    }

    private static func sheet(_ size: CGSize, cut: CGFloat, radius: CGFloat) -> CGPath {
        let rect = CGRect(origin: .zero, size: size)
        guard cut > 0 else {
            return CGPath(roundedRect: rect, cornerWidth: radius, cornerHeight: radius, transform: nil)
        }
        let path = CGMutablePath()
        path.move(to: CGPoint(x: rect.minX, y: rect.midY))
        path.addArc(
            tangent1End: CGPoint(x: rect.minX, y: rect.maxY), tangent2End: CGPoint(x: rect.midX, y: rect.maxY),
            radius: radius)
        path.addLine(to: CGPoint(x: rect.maxX - cut, y: rect.maxY))
        path.addLine(to: CGPoint(x: rect.maxX, y: rect.maxY - cut))
        path.addArc(
            tangent1End: CGPoint(x: rect.maxX, y: rect.minY), tangent2End: CGPoint(x: rect.midX, y: rect.minY),
            radius: radius)
        path.addArc(
            tangent1End: CGPoint(x: rect.minX, y: rect.minY), tangent2End: CGPoint(x: rect.minX, y: rect.midY),
            radius: radius)
        path.closeSubpath()
        return path
    }
}

/// The stack as a view, with the colours of the current appearance.
final class PaperStackView: NSView {
    private let stack = PaperStack()

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.addSublayer(stack)
        layer?.masksToBounds = false
        setAccessibilityElement(false)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var intrinsicContentSize: NSSize { NSSize(width: 150, height: 150) }

    override var wantsUpdateLayer: Bool { true }

    override func updateLayer() {
        let isDark = effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
        func gray(_ white: CGFloat) -> CGColor { CGColor(gray: white, alpha: 1) }
        stack.paint(
            PaperStack.Colors(
                paper: gray(isDark ? 0.93 : 1), below: [gray(isDark ? 0.62 : 0.93), gray(isDark ? 0.76 : 0.965)],
                edge: CGColor(gray: 0, alpha: isDark ? 0.25 : 0.13), line: gray(isDark ? 0.74 : 0.86),
                accent: NSColor.controlAccentColor.cgColor, shadow: isDark ? 0.35 : 0.1))
    }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        stack.frame = bounds
        stack.layoutIfNeeded()
        CATransaction.commit()
    }

    func setOpen(_ isOpen: Bool) {
        CATransaction.begin()
        CATransaction.setAnimationDuration(0.28)
        CATransaction.setAnimationTimingFunction(CAMediaTimingFunction(controlPoints: 0.2, 0.9, 0.3, 1))
        CATransaction.setDisableActions(Motion.isReduced)
        stack.openness = isOpen ? 1 : 0
        CATransaction.commit()
    }
}

/// The icon of the app, drawn when the app is built.
@MainActor
enum AppIcon {
    static func png(pixels: Int) -> Data? {
        guard
            let context = CGContext(
                data: nil, width: pixels, height: pixels, bitsPerComponent: 8, bytesPerRow: 0,
                space: CGColorSpace(name: CGColorSpace.sRGB)!,
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { return nil }
        let scale = CGFloat(pixels) / 1024
        context.scaleBy(x: scale, y: scale)

        // The shape and the margins of the icons of macOS.
        let tile = CGRect(x: 100, y: 100, width: 824, height: 824)
        context.saveGState()
        context.addPath(CGPath(roundedRect: tile, cornerWidth: 186, cornerHeight: 186, transform: nil))
        context.clip()
        let colors = [
            CGColor(srgbRed: 0.20, green: 0.55, blue: 0.46, alpha: 1),
            CGColor(srgbRed: 0.08, green: 0.33, blue: 0.27, alpha: 1),
        ]
        let gradient = CGGradient(colorsSpace: nil, colors: colors as CFArray, locations: [0, 1])!
        context.drawLinearGradient(
            gradient, start: CGPoint(x: 512, y: tile.maxY), end: CGPoint(x: 512, y: tile.minY), options: [])
        context.restoreGState()

        let stack = PaperStack()
        stack.frame = CGRect(x: 0, y: 0, width: 640, height: 640)
        stack.openness = 0.35
        stack.paint(
            PaperStack.Colors(
                paper: CGColor(gray: 1, alpha: 1),
                below: [
                    CGColor(srgbRed: 0.62, green: 0.80, blue: 0.74, alpha: 1),
                    CGColor(srgbRed: 0.80, green: 0.90, blue: 0.87, alpha: 1),
                ],
                edge: CGColor(gray: 0, alpha: 0.06), line: CGColor(gray: 0.85, alpha: 1),
                accent: CGColor(srgbRed: 0.12, green: 0.44, blue: 0.36, alpha: 1), shadow: 0.2))
        stack.layoutIfNeeded()
        context.translateBy(x: 192, y: 192)
        stack.render(in: context)

        guard let image = context.makeImage() else { return nil }
        return NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])
    }

    /// Writes the images where the asset compiler looks for them.
    static func write(to folder: URL) throws {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var images: [[String: String]] = []
        for points in [16, 32, 128, 256, 512] {
            for scale in [1, 2] {
                let name = "icon-\(points)@\(scale)x.png"
                try png(pixels: points * scale)?.write(to: folder.appendingPathComponent(name))
                images.append([
                    "idiom": "mac", "size": "\(points)x\(points)", "scale": "\(scale)x", "filename": name,
                ])
            }
        }
        let contents: [String: Any] = ["images": images, "info": ["author": "xcode", "version": 1]]
        try JSONSerialization.data(withJSONObject: contents).write(
            to: folder.appendingPathComponent("Contents.json"))
    }
}
