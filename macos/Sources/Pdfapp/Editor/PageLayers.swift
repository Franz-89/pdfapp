import AppKit
import PdfappCore

/// The sheets on screen. Each is a grid of squares, painted once and then moved by the graphics card: scrolling
/// paints only the squares that come in sight, and a change only the part of them where something is different.
@MainActor
final class PageLayers {
    /// As large as the pieces that the engine draws, on the same grid.
    static let side = 512

    let layer = CALayer()
    private let painter: Painter
    private var sheets: [UInt32: Sheet] = [:]
    private let surfaces = Surface.Pool()
    /// How many squares were painted by the last `show`.
    private(set) var painted = 0
    /// How many pixels, in all of them.
    private(set) var paintedPixels = 0
    /// The number of the last frame shown.
    private var last: UInt64?
    private var lastHand: Hand?

    /// What the app paints in its own way, and the editor does not count among the changes.
    private struct Hand: Equatable {
        let objects: [UInt64]
        let selected: CGColor
        let written: CGColor?
    }

    init(_ painter: Painter) {
        self.painter = painter
        layer.anchorPoint = .zero
    }

    /// Shows the pages of a frame. While the person is zooming, `isStretching`, what is already painted is made
    /// larger or smaller as it is, unless it would be too rough.
    func show(_ frame: EditorFrame, screen: CGSize, pixels: CGFloat, isStretching: Bool) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }

        let hand = Hand(
            objects: frame.inHand, selected: painter.selectedText, written: frame.isWriting ? painter.writtenColor : nil)
        // The changes are from the frame asked for before: that has to be the one that is shown.
        let changes = last.map { $0 + 1 } == frame.number && hand == lastHand ? frame.changes?.map(\.cgRect) : nil
        (last, lastHand) = (frame.number, hand)
        let there = Set(frame.pages.map(\.page))
        for (page, sheet) in sheets where !there.contains(page) {
            sheet.leave(surfaces)
            sheets[page] = nil
        }
        var work: [Work] = []
        for page in frame.pages {
            let sheet = sheets[page.page] ?? Sheet(in: layer)
            sheets[page.page] = sheet
            work += sheet.show(
                page, screen: CGRect(origin: .zero, size: screen), pixels: pixels, painter: painter, surfaces: surfaces,
                isStretching: isStretching && !frame.isDragging, inHand: frame.inHand, number: frame.number, changes: changes)
        }
        painted = work.count
        paintedPixels = work.reduce(0) { $0 + $1.pixels }
        for one in work where !one.isPlain { one.surface = surfaces.take(width: Int(one.place.width), height: Int(one.place.height)) }
        // The squares do not depend on each other.
        if work.count > 1 {
            DispatchQueue.concurrentPerform(iterations: work.count) { work[$0].paint() }
        } else {
            work.first?.paint()
        }
        for one in work { surfaces.leave(one.square.show(one)) }
    }

    func clear() {
        sheets.values.forEach { $0.leave(surfaces) }
        sheets = [:]
        last = nil
        surfaces.clear()
    }

    /// What is painted of a page, for the tests: its size in pixels, and each square with the place that its layer has
    /// on the page, in parts of it.
    func squares(of page: UInt32) -> (size: CGSize, squares: [(place: CGRect, color: CGColor, picture: CGImage?)])? {
        guard let sheet = sheets[page] else { return nil }
        let whole = sheet.layer.bounds.size
        let squares = sheet.squares.values.map { square in
            let there = square.layer.convert(square.layer.bounds, to: sheet.layer)
            let place = there.applying(CGAffineTransform(scaleX: 1 / whole.width, y: 1 / whole.height))
            return (place, square.color, square.surface?.image)
        }
        return (sheet.size, squares)
    }
}

/// Something to paint on a page, in pixels of the page. Those with the same number look the same.
private struct Stroke {
    enum Number: Equatable {
        case piece(UInt64, from: CGRect, to: [Int], multiplies: Bool)
        case object(UInt64, CGPoint, isQuick: Bool)
        case shape([CGPoint], CGColor)
        case letters(String, CGColor, CGAffineTransform)
    }

    enum What {
        case piece(PaintedPicture, from: CGRect, to: CGRect, multiplies: Bool)
        case object(PaintedLook, CGAffineTransform, isQuick: Bool)
        case shape(CGPath, CGColor)
        case letters(CTLine, CGAffineTransform)
    }

    let number: Number
    let what: What
    let bounds: CGRect

    /// The whole square of this colour, when it is only that.
    func plain(over place: CGRect) -> CGColor? {
        guard case .piece(.plain(let color), _, let to, false) = what, to.contains(place), color.alpha == 1 else { return nil }
        return color
    }

    /// Only what is in some places, by which the context is cut.
    func paint(in context: CGContext, only: [CGRect]) {
        switch what {
        case .piece(let picture, let from, let to, let multiplies):
            picture.paint(from: from, to: to, multiplies: multiplies, in: context)
        case .object(let look, let place, let isQuick):
            context.saveGState()
            context.concatenate(place)
            // With the soft pixels at the edges.
            let toPage = place.inverted()
            look.paint(in: context, isQuick: isQuick, only: only.map { $0.insetBy(dx: -1, dy: -1).applying(toPage) })
            context.restoreGState()
        case .shape(let path, let color):
            context.setFillColor(color)
            context.addPath(path)
            context.fillPath()
        case .letters(let line, let place):
            context.saveGState()
            context.concatenate(place)
            context.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
            context.textPosition = .zero
            CTLineDraw(line, context)
            context.restoreGState()
        }
    }
}

/// A square to paint, on any thread.
private final class Work: @unchecked Sendable {
    let square: Square
    let place: CGRect
    let strokes: [Stroke]
    /// Where, on whole pixels, when the rest of the square is as it was.
    let parts: [CGRect]?
    private let before: Surface?
    /// What it is painted on, when it is not all of one colour.
    var surface: Surface?
    let color: CGColor?
    var isPlain: Bool { color != nil }
    var pixels: Int { isPlain ? 0 : (parts ?? [place]).reduce(0) { $0 + Int($1.width * $1.height) } }

    init(_ square: Square, place: CGRect, strokes: [Stroke], parts: [CGRect]?) {
        self.square = square
        self.place = place
        self.parts = parts
        before = parts == nil ? nil : square.surface
        self.strokes = strokes
        color = strokes.isEmpty ? .white : strokes.count == 1 ? strokes[0].plain(over: place) : nil
    }

    func paint() {
        surface?.paint(over: before) { context in
            // From here a unit is a pixel of the page and y goes down.
            context.translateBy(x: 0, y: place.height)
            context.scaleBy(x: 1, y: -1)
            context.translateBy(x: -place.minX, y: -place.minY)
            let places = parts ?? [place]
            if parts != nil { context.clip(to: places) }
            context.setFillColor(.white)
            context.fill(places)
            for stroke in strokes where places.contains(where: stroke.bounds.intersects) { stroke.paint(in: context, only: places) }
        }
    }
}

private final class Square {
    let layer = CALayer()
    var numbers: [Stroke.Number]?
    /// The last frame in which it was as it had to be.
    var frame: UInt64 = 0
    private(set) var surface: Surface?
    private(set) var color = CGColor.white

    init() {
        layer.anchorPoint = .zero
        layer.isOpaque = true
        layer.contentsGravity = .resize
    }

    /// Gives back what it showed before.
    func show(_ work: Work) -> Surface? {
        let before = surface
        surface = work.surface
        color = work.color ?? .white
        layer.contents = surface?.contents
        layer.backgroundColor = color
        return before
    }
}

@MainActor
private final class Sheet {
    struct Place: Hashable {
        let column: Int
        let row: Int
    }

    let layer = CALayer()
    /// The squares, in points of the window at the zoom at which they were painted.
    private let grid = CALayer()
    private(set) var squares: [Place: Square] = [:]
    /// Of the page, in the pixels in which it is painted.
    private(set) var size = CGSize.zero

    init(in parent: CALayer) {
        layer.anchorPoint = .zero
        layer.masksToBounds = true
        layer.backgroundColor = .white
        grid.anchorPoint = .zero
        layer.addSublayer(grid)
        parent.addSublayer(layer)
    }

    func leave(_ surfaces: Surface.Pool) {
        layer.removeFromSuperlayer()
        squares.values.forEach { surfaces.leave($0.surface) }
        squares = [:]
    }

    func place(of square: Place) -> CGRect {
        let side = CGFloat(PageLayers.side)
        let (x, y) = (CGFloat(square.column) * side, CGFloat(square.row) * side)
        return CGRect(x: x, y: y, width: min(side, size.width - x), height: min(side, size.height - y))
    }

    func show(
        _ page: EditorPage, screen: CGRect, pixels: CGFloat, painter: Painter, surfaces: Surface.Pool, isStretching: Bool, inHand: [UInt64],
        number: UInt64, changes: [CGRect]?
    ) -> [Work] {
        let place = page.place.cgRect
        let exact = CGSize(width: (place.width * pixels).rounded(), height: (place.height * pixels).rounded())
        let ratio = exact.width / max(size.width, 1)
        let isKept = isStretching && size != .zero && (0.5...3).contains(ratio)
        // Under the fingers a rougher picture is enough: it has to be there at the next frame.
        let part = isStretching && size != .zero ? 0.6 : 1
        let now = CGSize(width: max(1, (exact.width * part).rounded()), height: max(1, (exact.height * part).rounded()))
        if !isKept, now != size {
            for square in squares.values {
                square.layer.removeFromSuperlayer()
                surfaces.leave(square.surface)
            }
            squares = [:]
            size = now
        }
        layer.position = place.origin
        layer.bounds = CGRect(origin: .zero, size: place.size)
        let scale = CGPoint(x: size.width / place.width, y: size.height / place.height)
        grid.transform = CATransform3DMakeScale(pixels / scale.x, pixels / scale.y, 1)

        // The squares in sight.
        let seen = place.intersection(screen).offsetBy(dx: -place.minX, dy: -place.minY)
        guard !seen.isEmpty else { return [] }
        let side = CGFloat(PageLayers.side)
        let last = Place(column: Int((size.width - 1) / side), row: Int((size.height - 1) / side))
        func range(_ from: CGFloat, _ to: CGFloat, _ last: Int) -> ClosedRange<Int> {
            let first = min(max(Int(from / side), 0), last)
            return first...min(max(Int((to - 0.01) / side), first), last)
        }
        let columns = range(seen.minX * scale.x, seen.maxX * scale.x, last.column)
        let rows = range(seen.minY * scale.y, seen.maxY * scale.y, last.row)
        // Those just out of sight stay: a hand that scrolls goes back and forth.
        for (place, square) in squares
        where place.column < columns.lowerBound - 1 || place.column > columns.upperBound + 1
            || place.row < rows.lowerBound - 1 || place.row > rows.upperBound + 1
        {
            square.layer.removeFromSuperlayer()
            surfaces.leave(square.surface)
            squares[place] = nil
        }

        let strokes = strokes(of: page, scale: scale, pixels: pixels, painter: painter, inHand: inHand)
        // On whole pixels of the page, and a little larger for the soft edges.
        let changes = changes?.map { change in
            let onPage = change.offsetBy(dx: -place.minX, dy: -place.minY)
            return onPage.applying(CGAffineTransform(scaleX: scale.x, y: scale.y)).insetBy(dx: -2, dy: -2).integral
        }
        var work: [Work] = []
        for row in rows {
            for column in columns {
                let key = Place(column: column, row: row)
                if isKept, squares[key] != nil { continue }
                let place = self.place(of: key)
                let here = strokes.filter { $0.bounds.intersects(place) }
                let square = squares[key] ?? Square()
                let numbers = here.map(\.number)
                let wasRight = square.frame + 1 == number
                square.frame = number
                guard square.numbers != numbers else { continue }
                square.numbers = numbers
                var parts: [CGRect]?
                if wasRight, square.surface != nil, let changes {
                    var there: [CGRect] = []
                    // Where the end of a line was is mostly where it is now.
                    for part in changes.map({ $0.intersection(place) }) where !part.isEmpty && !there.contains(where: { $0.contains(part) }) {
                        there.removeAll { part.contains($0) }
                        there.append(part)
                    }
                    // A long line is one thing in all the squares that it goes through, and changes only in the last.
                    if there.isEmpty { continue }
                    parts = there
                }
                if squares[key] == nil {
                    squares[key] = square
                    grid.addSublayer(square.layer)
                    square.layer.position = CGPoint(x: place.minX / pixels, y: place.minY / pixels)
                    square.layer.bounds = CGRect(x: 0, y: 0, width: place.width / pixels, height: place.height / pixels)
                }
                work.append(Work(square, place: place, strokes: here, parts: parts))
            }
        }
        return work
    }

    private func shape(_ path: CGPath, _ color: CGColor) -> Stroke {
        var points: [CGPoint] = []
        path.applyWithBlock { points.append($0.pointee.type == .closeSubpath ? .zero : $0.pointee.points[0]) }
        return Stroke(
            number: .shape(points, color), what: .shape(path, color), bounds: path.boundingBoxOfPath.insetBy(dx: -2, dy: -2))
    }

    /// Letters that the fonts of the editor do not have, with one of the system that does, as long as they are composed.
    private func letters(
        _ text: String, _ size: CGFloat, _ color: CGColor, _ toPixels: CGAffineTransform, _ at: CGPoint, _ width: CGFloat
    ) -> Stroke {
        let words = NSAttributedString(
            string: text,
            attributes: [.font: NSFont.systemFont(ofSize: size), .foregroundColor: NSColor(cgColor: color) ?? .black])
        let line = CTLineCreateWithAttributedString(words)
        let needed = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
        let narrower = needed > width && needed > 0 ? width / needed : 1
        let place = CGAffineTransform(scaleX: narrower, y: 1)
            .concatenating(CGAffineTransform(translationX: at.x, y: at.y)).concatenating(toPixels)
        let room = CGRect(x: -size, y: -size * 2, width: needed + size * 2, height: size * 3)
        return Stroke(number: .letters(text, color, place), what: .letters(line, place), bounds: room.applying(place))
    }

    private func strokes(of page: EditorPage, scale: CGPoint, pixels: CGFloat, painter: Painter, inHand: [UInt64]) -> [Stroke] {
        let toWindow = page.toWindow.cgAffine
        // From the window to the pixels of the page.
        let local = CGAffineTransform(translationX: -CGFloat(page.place.left), y: -CGFloat(page.place.top))
            .concatenating(CGAffineTransform(scaleX: scale.x, y: scale.y))
        let toPixels = CGAffineTransform(
            scaleX: toWindow.a * scale.x, y: toWindow.d * scale.y)
        return page.marks.compactMap { mark in
            switch mark {
            case .piece(let id, let from, let to, let multiplies):
                guard let picture = painter.picture(id) else { return nil }
                let to = to.cgRect.applying(local).onPixels
                let sides = [to.minX, to.minY, to.maxX, to.maxY].map { Int(($0 * 16).rounded()) }
                return Stroke(
                    number: .piece(id, from: from.cgRect, to: sides, multiplies: multiplies),
                    what: .piece(picture, from: from.cgRect, to: to, multiplies: multiplies), bounds: to)
            case .object(let object, let id, let by):
                guard let look = painter.look(id, of: object), !look.bounds.isNull else { return nil }
                let place = CGAffineTransform(translationX: by.x, y: by.y).concatenating(toPixels)
                let isQuick = look.hasImage && inHand.contains(object)
                return Stroke(
                    number: .object(id, by.cgPoint, isQuick: isQuick), what: .object(look, place, isQuick: isQuick),
                    bounds: look.bounds.applying(place).insetBy(dx: -2, dy: -2))
            case .selectedText(let quads):
                let path = CGMutablePath()
                for quad in quads {
                    path.addLines(between: quad.points.map { $0.applying(local) })
                    path.closeSubpath()
                }
                return shape(path, painter.selectedText)
            case .underline(let lines):
                let path = CGMutablePath()
                for line in lines { path.addLines(between: [line.from, line.to].map { $0.cgPoint.applying(local) }) }
                let wide = path.copy(strokingWithWidth: pixels, lineCap: .butt, lineJoin: .miter, miterLimit: 10)
                return shape(wide, painter.writtenColor)
            case .letters(let text, let size, let color, let toWindow, let at, let width):
                return letters(text, size, color.cgColor, toWindow.cgAffine.concatenating(local), at.cgPoint, width)
            // It blinks, and is a layer of its own.
            case .caret: return nil
            }
        }
    }
}

extension CGRect {
    /// A side that is on a pixel but for the rounding is exactly there.
    fileprivate var onPixels: CGRect {
        func near(_ x: CGFloat) -> CGFloat { abs(x - x.rounded()) < 1e-3 ? x.rounded() : x }
        let (left, top) = (near(minX), near(minY))
        return CGRect(x: left, y: top, width: near(maxX) - left, height: near(maxY) - top)
    }
}
