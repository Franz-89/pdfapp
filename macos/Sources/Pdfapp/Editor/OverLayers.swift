import AppKit
import PdfappCore

/// What is over the pages and is not in the file: what is selected, its handles, the guides. In the accent colour.
@MainActor
final class OverLayers {
    let layer = CALayer()
    private let sweep = CAShapeLayer()
    private let outlines = CAShapeLayer()
    private let guides = CAShapeLayer()
    private let handles = CAShapeLayer()
    private let turning = CAShapeLayer()
    private var shown: [EditorOver] = []
    /// Something held over the pages would take the place of what is selected.
    var isTaken = false {
        didSet { if isTaken != oldValue { showTaken() } }
    }

    init() {
        layer.anchorPoint = .zero
        for shape in [sweep, outlines, guides, handles, turning] {
            shape.anchorPoint = .zero
            shape.fillColor = nil
            shape.lineWidth = 1
            layer.addSublayer(shape)
        }
        for shape in [handles, turning] { shape.lineWidth = 1.5 }
    }

    func colour(_ accent: CGColor, pixels: CGFloat) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        for shape in [sweep, outlines, guides, handles, turning] {
            shape.strokeColor = accent
            shape.contentsScale = pixels
        }
        sweep.fillColor = accent.copy(alpha: 0.15)
        handles.fillColor = .white
        turning.fillColor = accent
        self.accent = accent
        showTaken()
        guides.lineWidth = 1 / pixels
        CATransaction.commit()
    }

    private var accent: CGColor?

    private func showTaken() {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        outlines.lineWidth = isTaken ? 4 : 1
        outlines.fillColor = isTaken ? accent?.copy(alpha: 0.25) : nil
        CATransaction.commit()
    }

    func show(_ over: [EditorOver]) {
        guard over != shown else { return }
        shown = over
        let paths = (0..<5).map { _ in CGMutablePath() }
        let (sweep, outlines, guides, handles, turning) = (paths[0], paths[1], paths[2], paths[3], paths[4])
        for one in over {
            switch one {
            case .outline(let quad):
                outlines.addLines(between: quad.points)
                outlines.closeSubpath()
            case .around(let place): outlines.addRect(place.cgRect)
            case .handle(let at, let turns):
                (turns ? turning : handles).addEllipse(in: CGRect(x: at.x - 4, y: at.y - 4, width: 8, height: 8))
            case .guide(let line): guides.addLines(between: [line.from.cgPoint, line.to.cgPoint])
            case .sweep(let place): sweep.addRect(place.cgRect)
            }
        }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        for (shape, path) in zip([self.sweep, self.outlines, self.guides, self.handles, self.turning], paths) {
            shape.path = path.isEmpty ? nil : path
        }
        CATransaction.commit()
    }
}
