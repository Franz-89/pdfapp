import CoreGraphics
import CoreText
import Foundation
import PdfappCore

/// Paints the pages with what was added to them, as `pdfapp_desk::editor` says: the picture of the page, the
/// objects, what the annotations tint, and what is above it all.
///
/// Everything meets in one picture in sRGB, where the engine mixes the colours too. Layers of Core Animation mix
/// them in the colours of the screen: a highlight over something blue would not be what is saved.
@MainActor
final class Painter {
    nonisolated static let colors = CGColorSpace(name: CGColorSpace.sRGB)!

    #if DEBUG
        /// Paints what the annotations tint as if it covered: for the test that looks whether the tests would see it.
        nonisolated(unsafe) static var isFaulty = false
    #else
        nonisolated static let isFaulty = false
    #endif

    private let canvas: Canvas
    /// Behind the letters selected.
    var selectedText = CGColor(srgbRed: 0.7, green: 0.84, blue: 1, alpha: 1)
    private var pictures: [UInt64: Kept<PaintedPicture>] = [:]
    private var looks: [UInt64: Kept<PaintedLook>] = [:]
    private var images: [UInt32: Kept<CGImage>] = [:]
    private var glyphs: [Glyph: CGPath] = [:]
    private var file: UInt32?

    private struct Kept<Thing> {
        let thing: Thing
        var isUsed: TimeInterval
    }

    private struct Glyph: Hashable {
        let font: EditorFont
        let glyph: UInt16
    }

    init(_ canvas: Canvas) { self.canvas = canvas }

    /// Something that no frame has had for a while is let go.
    func sweep() {
        let limit = ProcessInfo.processInfo.systemUptime - 2
        pictures = pictures.filter { $0.value.isUsed > limit }
        looks = looks.filter { $0.value.isUsed > limit }
        last = last.filter { looks[$0.value] != nil }
        // An image of the document in the hand has another number each time that it is drawn sharper. The looks keep
        // their own.
        images = images.filter { $0.value.isUsed > limit }
        // The numbers of the images are those of one document.
        if canvas.file() != file {
            file = canvas.file()
            images = [:]
        }
    }

    /// Of the text being written.
    var writtenColor: CGColor { canvas.writtenColor()?.cgColor ?? .black }

    /// How many pictures and shapes are kept.
    var kept: Int { pictures.count + looks.count + images.count }

    var keptImages: Int { images.count }

    func clear() {
        pictures = [:]
        looks = [:]
        last = [:]
        images = [:]
    }

    // MARK: What the numbers stand for

    func picture(_ id: UInt64) -> PaintedPicture? {
        let now = ProcessInfo.processInfo.systemUptime
        if pictures[id] != nil {
            pictures[id]!.isUsed = now
            return pictures[id]!.thing
        }
        guard let picture = canvas.picture(id: id), let made = PaintedPicture(picture) else { return nil }
        pictures[id] = Kept(thing: made, isUsed: now)
        return made
    }

    /// The last look of each object on the pages.
    private var last: [UInt64: UInt64] = [:]

    /// `object` is the one it is of, on the pages.
    func look(_ id: UInt64, of object: UInt64? = nil) -> PaintedLook? {
        defer { if let object { last[object] = id } }
        let now = ProcessInfo.processInfo.systemUptime
        if looks[id] != nil {
            looks[id]!.isUsed = now
            return looks[id]!.thing
        }
        // A transparent line that is being drawn: its paths are thousands of points, and only the last ones are new.
        if let object, let before = last[object], case .group(let kept, _)? = looks[before]?.thing.draws.first?.what,
            let longer = canvas.longerLook(id: id, before: before), longer.kept <= kept.count
        {
            let draws = kept.prefix(Int(longer.kept)) + longer.draws.compactMap(prepare)
            let whole = PaintedLook.Draw(.group(Array(draws), opacity: CGFloat(longer.opacity)))
            let made = PaintedLook(draws: [whole], bounds: longer.bounds?.cgRect ?? .null)
            looks[id] = Kept(thing: made, isUsed: now)
            return made
        }
        guard let look = canvas.look(id: id) else { return nil }
        return keep(look, as: id, now)
    }

    private func keep(_ look: EditorLook, as id: UInt64, _ now: TimeInterval) -> PaintedLook {
        let made = painted(look)
        looks[id] = Kept(thing: made, isUsed: now)
        return made
    }

    /// `picture` is in the place of any image in it, for what is not on a page.
    func painted(_ look: EditorLook, picture: CGImage? = nil) -> PaintedLook {
        substitute = picture
        defer { substitute = nil }
        return PaintedLook(draws: look.draws.compactMap(prepare), bounds: look.bounds?.cgRect ?? .null)
    }

    private var substitute: CGImage?

    private func prepare(_ draw: EditorDraw) -> PaintedLook.Draw? {
        switch draw {
        case .fill(let path, let paint):
            return .init(.fill(path.cgPath, PaintedLook.Paint(paint)))
        case .stroke(let path, let paint, let width, let hasRoundEnds, let hasRoundCorners):
            return .init(
                .stroke(
                    path.cgPath, PaintedLook.Paint(paint), width: width, cap: hasRoundEnds ? .round : .butt,
                    join: hasRoundCorners ? .round : .miter))
        case .glyphs(let font, let size, let glyphs, let toPage, let paint):
            // One shape for the whole line: where letters meet, a transparent colour is not darker.
            let line = CGMutablePath()
            for glyph in glyphs {
                let place = CGAffineTransform(translationX: glyph.at.x, y: glyph.at.y).scaledBy(x: size, y: size)
                line.addPath(outline(Glyph(font: font, glyph: glyph.glyph)), transform: place.concatenating(toPage.cgAffine))
            }
            return .init(.fill(line, PaintedLook.Paint(paint)))
        case .image(let number, let toPage, let opacity):
            guard let image = substitute ?? image(number) else { return nil }
            return .init(.image(image, toPage.cgAffine, opacity: CGFloat(opacity)))
        case .group(let draws, let opacity):
            return .init(.group(draws.compactMap(prepare), opacity: CGFloat(opacity)))
        }
    }

    private func image(_ number: UInt32) -> CGImage? {
        let now = ProcessInfo.processInfo.systemUptime
        if images[number] != nil {
            images[number]!.isUsed = now
            return images[number]!.thing
        }
        guard let image = canvas.image(image: number)?.image(isOpaque: false) else { return nil }
        images[number] = Kept(thing: image, isUsed: now)
        return image
    }

    private func outline(_ glyph: Glyph) -> CGPath {
        if let known = glyphs[glyph] { return known }
        let path = glyphOutline(font: glyph.font, glyph: glyph.glyph).cgPath
        glyphs[glyph] = path
        return path
    }
}

/// The pixels of a tile of a page. Plain ones are a colour and no picture.
enum PaintedPicture {
    case plain(CGColor)
    case image(CGImage)

    init?(_ picture: Picture) {
        guard let pixels = UnsafePointer<UInt8>(bitPattern: UInt(picture.address())) else { return nil }
        let count = Int(picture.width()) * Int(picture.height())
        if count == 1 {
            let parts = (0..<4).map { CGFloat(pixels[$0]) / 255 }
            self = .plain(CGColor(srgbRed: parts[0], green: parts[1], blue: parts[2], alpha: parts[3]))
            return
        }
        // Core Graphics is much quicker with a picture that says it has no transparency, as most have none.
        let isOpaque = !stride(from: 3, to: count * 4, by: 4).contains { pixels[$0] != 255 }
        if let image = picture.image(isOpaque: isOpaque) {
            self = .image(image)
        } else {
            return nil
        }
    }

    /// Draws the part `from` of the picture over `to`, where y goes down.
    func paint(from: CGRect, to: CGRect, multiplies: Bool, in context: CGContext) {
        context.saveGState()
        defer { context.restoreGState() }
        if multiplies, !Painter.isFaulty { context.setBlendMode(.multiply) }
        // Two tiles beside each other would both be faint on the pixel they share.
        context.setShouldAntialias(false)
        switch self {
        case .plain(let color):
            context.setFillColor(color)
            context.fill(to)
        case .image(let image):
            let (x, y) = (to.width / from.width, to.height / from.height)
            guard x.isFinite, y.isFinite else { return }
            let isExact = abs(x - 1) < 1e-6 && abs(y - 1) < 1e-6
            context.interpolationQuality = isExact ? .none : .low
            context.clip(to: to)
            context.translateBy(x: to.minX - from.minX * x, y: to.minY + (CGFloat(image.height) - from.minY) * y)
            context.scaleBy(x: x, y: -y)
            context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        }
    }
}

/// What was added, with the paths of Core Graphics, in points of its page.
final class PaintedLook {
    struct Paint {
        let color: CGColor
        let multiplies: Bool

        init(_ paint: EditorPaint) {
            color = paint.color.cgColor.copy(alpha: CGFloat(paint.opacity)) ?? paint.color.cgColor
            multiplies = paint.multiplies
        }
    }

    enum What {
        case fill(CGPath, Paint)
        case stroke(CGPath, Paint, width: CGFloat, cap: CGLineCap, join: CGLineJoin)
        case image(CGImage, CGAffineTransform, opacity: CGFloat)
        case group([Draw], opacity: CGFloat)
    }

    struct Draw {
        let what: What
        /// All that it paints is inside.
        let bounds: CGRect

        init(_ what: What) {
            self.what = what
            switch what {
            case .fill(let path, _): bounds = path.boundingBoxOfPath
            case .stroke(let path, _, let width, _, let join):
                // A sharp corner goes out by up to ten times half the width.
                let reach = join == .round ? width : width * 6
                bounds = path.boundingBoxOfPath.insetBy(dx: -reach, dy: -reach)
            case .image(_, let toPage, _): bounds = CGRect(x: 0, y: 0, width: 1, height: 1).applying(toPage)
            case .group(let draws, _): bounds = draws.reduce(.null) { $0.union($1.bounds) }
            }
        }
    }

    let draws: [Draw]
    let bounds: CGRect
    /// Making a photo smaller well takes time.
    let hasImage: Bool

    init(draws: [Draw], bounds: CGRect) {
        self.draws = draws
        self.bounds = bounds
        hasImage = draws.contains { draw in
            if case .image = draw.what { true } else { false }
        }
    }

    /// In a context where a unit is a point of the page and y goes down. `isQuick` is for something in the hand, which is
    /// painted again when it is let go. A draw that is out of all the places `only` is left out, because a long line is many of
    /// them: the context is to be cut by those places.
    func paint(in context: CGContext, isQuick: Bool = false, only: [CGRect]? = nil) {
        Self.paint(draws, in: context, isQuick: isQuick, only: only)
    }

    /// The programs that show a PDF paint every pixel that an upright picture touches, and do not soften its sides.
    private static func coverWholePixels(_ context: CGContext) {
        let now = context.ctm
        let isUpright = (abs(now.b) < 1e-6 && abs(now.c) < 1e-6) || (abs(now.a) < 1e-6 && abs(now.d) < 1e-6)
        let place = CGRect(x: 0, y: 0, width: 1, height: 1).applying(now)
        // A side that is on a pixel but for the rounding does not take the next.
        let whole = place.insetBy(dx: min(1e-3, place.width / 4), dy: min(1e-3, place.height / 4)).integral
        guard isUpright, place.width > 0, place.height > 0 else { return }
        let grown = CGAffineTransform(translationX: -place.minX, y: -place.minY)
            .concatenating(CGAffineTransform(scaleX: whole.width / place.width, y: whole.height / place.height))
            .concatenating(CGAffineTransform(translationX: whole.minX, y: whole.minY))
        context.concatenate(now.concatenating(grown).concatenating(now.inverted()))
    }

    private static func paint(_ draws: [Draw], in context: CGContext, isQuick: Bool, only: [CGRect]?) {
        for draw in draws {
            if let only, !only.contains(where: draw.bounds.intersects) { continue }
            context.saveGState()
            switch draw.what {
            case .fill(let path, let paint):
                context.setBlendMode(paint.multiplies && !Painter.isFaulty ? .multiply : .normal)
                context.setFillColor(paint.color)
                context.addPath(path)
                context.fillPath(using: .winding)
            case .stroke(let path, let paint, let width, let cap, let join):
                context.setBlendMode(paint.multiplies && !Painter.isFaulty ? .multiply : .normal)
                context.setStrokeColor(paint.color)
                context.setLineWidth(width)
                context.setLineCap(cap)
                context.setLineJoin(join)
                context.setMiterLimit(10)
                context.addPath(path)
                context.strokePath()
            case .image(let image, let toPage, let opacity):
                context.setAlpha(opacity)
                context.interpolationQuality = isQuick ? .low : .high
                context.concatenate(toPage)
                coverWholePixels(context)
                context.translateBy(x: 0, y: 1)
                context.scaleBy(x: 1, y: -1)
                context.draw(image, in: CGRect(x: 0, y: 0, width: 1, height: 1))
            case .group(let draws, let opacity):
                context.setAlpha(opacity)
                context.beginTransparencyLayer(auxiliaryInfo: nil)
                context.setAlpha(1)
                paint(draws, in: context, isQuick: isQuick, only: only)
                context.endTransparencyLayer()
            }
            context.restoreGState()
        }
    }
}

// MARK: The numbers of the bridge, as Core Graphics wants them

extension EditorPoint {
    init(_ point: CGPoint) { self.init(x: point.x, y: point.y) }
    var cgPoint: CGPoint { CGPoint(x: x, y: y) }
}

extension EditorRect {
    var cgRect: CGRect { CGRect(x: left, y: top, width: right - left, height: bottom - top) }
}

extension EditorQuad {
    var points: [CGPoint] { [one, two, three, four].map(\.cgPoint) }
}

extension EditorMatrix {
    var cgAffine: CGAffineTransform { CGAffineTransform(a: a, b: b, c: c, d: d, tx: e, ty: f) }
}

extension EditorColor {
    var cgColor: CGColor {
        CGColor(srgbRed: CGFloat(red) / 255, green: CGFloat(green) / 255, blue: CGFloat(blue) / 255, alpha: 1)
    }
}

extension EditorPath {
    var cgPath: CGPath {
        numbers.withUnsafeBytes { cgPath($0) }
    }

    private func cgPath(_ numbers: UnsafeRawBufferPointer) -> CGPath {
        let path = CGMutablePath()
        var next = 0
        func point() -> CGPoint {
            next += 16
            return CGPoint(
                x: numbers.loadUnaligned(fromByteOffset: next - 16, as: Double.self),
                y: numbers.loadUnaligned(fromByteOffset: next - 8, as: Double.self))
        }
        for piece in pieces {
            switch piece {
            case UInt8(ascii: "m"): path.move(to: point())
            case UInt8(ascii: "l"): path.addLine(to: point())
            case UInt8(ascii: "c"):
                let (one, two) = (point(), point())
                path.addCurve(to: point(), control1: one, control2: two)
            default: path.closeSubpath()
            }
        }
        return path
    }
}
