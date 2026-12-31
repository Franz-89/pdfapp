import AppKit
import PdfappCore
import XCTest

@testable import Pdfapp

/// A picture whose pixels can be read.
final class Painted {
    let width: Int
    let height: Int
    let context: CGContext

    /// The colours of the screen it comes from.
    var screen: CGColorSpace?

    init(width: Int, height: Int) {
        self.width = width
        self.height = height
        context = CGContext(
            data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4, space: Painter.colors,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        context.interpolationQuality = .none
        bytes = context.data!.assumingMemoryBound(to: UInt8.self)
    }

    private let bytes: UnsafeMutablePointer<UInt8>

    subscript(x: Int, y: Int) -> [Int] {
        let first = (y * width + x) * 4
        return (0..<3).map { Int(bytes[first + $0]) }
    }

    /// The largest difference of a colour in the same pixel, and how many are different at all.
    func apart(from other: Painted) -> (most: Int, count: Int) {
        guard width == other.width, height == other.height else { return (255, width * height) }
        var (most, count) = (0, 0)
        for index in 0..<width * height * 4 where bytes[index] != other.bytes[index] {
            most = max(most, abs(Int(bytes[index]) - Int(other.bytes[index])))
            count += 1
        }
        return (most, count)
    }

    /// What is different from the other picture, in two ways, because no single one sees everything.
    struct Difference: CustomStringConvertible {
        /// Pixels with a colour that the other does not have there nor just beside: something is out of place, is
        /// missing, or is too much. The edges are softened by each program in its own way, and so this is not strict on
        /// the colours.
        var strangers = 0
        /// Pixels where both pictures are plain, and of another colour.
        var colours = 0

        var isNothing: Bool { strangers == 0 && colours == 0 }
        var description: String { "\(strangers) out of place, \(colours) of another colour" }
    }

    private static let softness = 24
    /// In levels, of 256: what is further is another colour.
    static let exactness = 2
    /// The same on a screen, which has colours of its own: the screen server and Core Graphics take the dark ones there in
    /// different ways. The exact colours are looked at before.
    static let ofAScreen = 14

    @inline(__always) private func range(_ x: Int, _ y: Int) -> (least: [Int], most: [Int]) {
        var (least, most) = ([255, 255, 255], [0, 0, 0])
        for row in max(0, y - 1)...min(height - 1, y + 1) {
            for column in max(0, x - 1)...min(width - 1, x + 1) {
                let first = (row * width + column) * 4
                for part in 0..<3 {
                    let value = Int(bytes[first + part])
                    least[part] = min(least[part], value)
                    most[part] = max(most[part], value)
                }
            }
        }
        return (least, most)
    }

    /// `apart` are places, in pixels, left out here because they are looked at in another way: see `ink`.
    /// `sides` is where the sides of the highlights are.
    func difference(
        from other: Painted, exactness: Int = Painted.exactness, apart: [CGRect] = [], sides: CGPath? = nil
    ) -> Difference {
        guard width == other.width, height == other.height else { return Difference(strangers: .max, colours: .max) }
        var found = Difference()
        for y in 0..<height {
            for x in 0..<width {
                let first = (y * width + x) * 4
                // One after the other, and not in a list: there are eight million of them.
                let (red, green, blue) = (
                    abs(Int(bytes[first]) - Int(other.bytes[first])), abs(Int(bytes[first + 1]) - Int(other.bytes[first + 1])),
                    abs(Int(bytes[first + 2]) - Int(other.bytes[first + 2]))
                )
                if red <= exactness, green <= exactness, blue <= exactness { continue }
                if apart.contains(where: { $0.contains(CGPoint(x: x, y: y)) }) { continue }
                if let sides, sides.contains(CGPoint(x: CGFloat(x) + 0.5, y: CGFloat(y) + 0.5)) { continue }
                let (mine, theirs) = (range(x, y), other.range(x, y))
                let isPlain = (0..<3).allSatisfy {
                    mine.most[$0] - mine.least[$0] <= exactness && theirs.most[$0] - theirs.least[$0] <= exactness
                }
                if isPlain { found.colours += 1 }
                let isMissing = { (value: Int, there: (least: [Int], most: [Int]), part: Int) in
                    value < there.least[part] - Self.softness || value > there.most[part] + Self.softness
                }
                let isStrange = (0..<3).contains {
                    isMissing(Int(bytes[first + $0]), theirs, $0) || isMissing(Int(other.bytes[first + $0]), mine, $0)
                }
                if isStrange { found.strangers += 1 }
            }
        }
        return found
    }

    /// How much there is on the white paper in a place, for each colour, and where its middle is, in pixels.
    func ink(in place: CGRect) -> (amount: [Double], middle: CGPoint) {
        var (amount, across, down) = ([0.0, 0, 0], 0.0, 0.0)
        let place = place.integral.intersection(CGRect(x: 0, y: 0, width: width, height: height))
        for y in Int(place.minY)..<Int(place.maxY) {
            for x in Int(place.minX)..<Int(place.maxX) {
                let first = (y * width + x) * 4
                for part in 0..<3 {
                    let dark = Double(255 - Int(bytes[first + part]))
                    amount[part] += dark
                    across += dark * Double(x)
                    down += dark * Double(y)
                }
            }
        }
        let all = max(amount.reduce(0, +), 1)
        return (amount, CGPoint(x: across / all, y: down / all))
    }

    /// How far the ink can be from that of another picture.
    struct Limits {
        /// Of its middle, in pixels.
        let aside: Double
        /// A part of its amount.
        let amount: Double

        static let byPDFium = Limits(aside: 1, amount: 0.03)
        static let bySystem = Limits(aside: 0.15, amount: 0.01)
    }

    /// What is wrong with letters or with a picture beside another drawing of them. `nil` when they are the same.
    func fault(beside other: Painted, in place: CGRect, _ limits: Limits) -> String? {
        let (mine, theirs) = (ink(in: place), other.ink(in: place))
        let aside = hypot(mine.middle.x - theirs.middle.x, mine.middle.y - theirs.middle.y)
        let amount = zip(mine.amount, theirs.amount).map { abs($0 - $1) / max($1, 1) }.max()!
        let told = String(format: "%.3f pixels aside, %.2f%% more or less ink", aside, amount * 100)
        if ProcessInfo.processInfo.environment["PDFAPP_EDITOR_PICTURES"] != nil { print("INK", limits.aside, told) }
        return aside > limits.aside || amount > limits.amount ? told : nil
    }

    /// The same colours, taken to a screen and back as those of a window are: a screen does not have all of sRGB, such as
    /// a full green.
    func asOnTheScreen(_ screen: CGColorSpace?) throws -> Painted {
        let there = try XCTUnwrap(
            CGContext(
                data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0, space: try XCTUnwrap(screen),
                bitmapInfo: CGImageAlphaInfo.noneSkipFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue))
        let whole = CGRect(x: 0, y: 0, width: width, height: height)
        there.draw(try XCTUnwrap(context.makeImage()), in: whole)
        let back = Painted(width: width, height: height)
        back.context.draw(try XCTUnwrap(there.makeImage()), in: whole)
        return back
    }

    func write(_ name: String) {
        guard let folder = ProcessInfo.processInfo.environment["PDFAPP_EDITOR_PICTURES"], let image = context.makeImage() else { return }
        let data = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])
        try? data?.write(to: URL(fileURLWithPath: folder).appendingPathComponent(name + ".png"))
    }
}

/// What is seen is what is saved: a page of the editor beside the same page of the saved file, drawn whole by the
/// engine, with nothing of the editor in it. Twice: what is in the layers, with its exact colours, and what the system
/// shows of the window, with every layer in its place.
@MainActor
final class EditorPixelTests: EditorTestCase {
    /// The two that the engine makes images with. In the editor they are the zooms at 104% and 208% on a screen with two
    /// pixels for a point.
    private static let sizes = [150, 300]

    private func show(_ page: UInt32, dpi: Int) {
        workspace.edit { $0.goTo(page: page) }
        canvas.run(.zoom(zoom: Double(dpi) / 72 / Double(canvas.pixels)))
        workspace.edit { $0.goTo(page: page) }
        settleSharp()
    }

    /// Large enough for a whole page in the largest size.
    private func openLarge(_ name: String) throws {
        // On a screen with one pixel for a point, as those of GitHub's machines, it takes twice as many points.
        let points = 2 / (NSScreen.main?.backingScaleFactor ?? 2)
        try open(
            try contract("\(name).pdf"), size: NSSize(width: 1754 * points + 640, height: 1754 * points + 200))
    }

    /// `apart` are places on the page, in points, with letters or pictures: PDFium puts each letter, and the sides of a
    /// picture, on whole pixels, so their edges can be a pixel away from where the file says. There the two are compared
    /// by how much ink of each colour there is, and by where its middle is. And the saved file is drawn by macOS too, which
    /// puts everything where the file says: with that the measure is much finer.
    private func compare(
        _ name: String, page: UInt32, apart: [CGRect] = [], line: UInt = #line, _ edit: () throws -> Void
    ) throws {
        try openLarge(name)
        show(page, dpi: Self.sizes[0])
        try edit()
        while editor.can(command: .escape) { canvas.run(.escape) }
        var (painted, seen): ([Painted], [Painted]) = ([], [])
        var sides: [CGPath?] = []
        for dpi in Self.sizes {
            show(page, dpi: dpi)
            sides.append(sidesOfHighlights(page, dpi: dpi))
            painted.append(try self.painted(page))
            seen.append(try self.seen(page))
        }
        let saved = try save()
        for (index, dpi) in Self.sizes.enumerated() {
            let real = try drawnByTheEngine(saved, dpi: dpi)[Int(page)]
            painted[index].write("\(name)-\(page)-\(dpi)-layers")
            seen[index].write("\(name)-\(page)-\(dpi)-window")
            real.write("\(name)-\(page)-\(dpi)-engine")
            let places = apart.map { $0.applying(CGAffineTransform(scaleX: CGFloat(dpi) / 72, y: CGFloat(dpi) / 72)) }
            if !places.isEmpty {
                let system = try drawnByTheSystem(saved, page: page, dpi: dpi)
                system.write("\(name)-\(page)-\(dpi)-system")
                for (number, place) in places.enumerated() {
                    let at = "\(name) \(number + 1), page \(page + 1), \(dpi) dpi"
                    let byTheEngine = painted[index].fault(beside: real, in: place, .byPDFium)
                    XCTAssertNil(byTheEngine, "\(at), engine: \(byTheEngine ?? "")", line: line)
                    let byTheSystem = painted[index].fault(beside: system, in: place, .bySystem)
                    XCTAssertNil(byTheSystem, "\(at), macOS: \(byTheSystem ?? "")", line: line)
                }
            }
            let inLayers = painted[index].difference(from: real, apart: places, sides: sides[index])
            XCTAssertTrue(inLayers.isNothing, "\(name), page \(page + 1), \(dpi) dpi, layers: \(inLayers)", line: line)
            let onScreen = seen[index].difference(
                from: try real.asOnTheScreen(seen[index].screen), exactness: Painted.ofAScreen, apart: places,
                sides: sides[index])
            XCTAssertTrue(onScreen.isNothing, "\(name), page \(page + 1), \(dpi) dpi, window: \(onScreen)", line: line)
        }
        controller.window?.orderOut(nil)
    }

    /// PDFium takes the sides of an upright rectangle to whole pixels, and Core Graphics softens them. Over a letter the soft
    /// pixel has a colour that is nowhere near it, so a line one pixel wide on each side is left out.
    private func sidesOfHighlights(_ page: UInt32, dpi: Int) -> CGPath? {
        let all = CGMutablePath()
        for case .object(_, let id, let by) in canvas.frameShown?.pages.first(where: { $0.page == page })?.marks ?? [] {
            for case .fill(let path, let paint) in (canvas.painter.look(id)?.draws ?? []).map(\.what) where paint.multiplies {
                all.addPath(
                    path,
                    transform: CGAffineTransform(translationX: by.x, y: by.y)
                        .concatenating(CGAffineTransform(scaleX: CGFloat(dpi) / 72, y: CGFloat(dpi) / 72)))
            }
        }
        return all.isEmpty ? nil : all.copy(strokingWithWidth: 2, lineCap: .square, lineJoin: .miter, miterLimit: 10)
    }

    /// Over words, over the blue box, under what tints and under what covers, on both pages.
    private func shapes(_ page: Int) throws {
        let places: [(EditorTool, CGRect)] = page == 0
            ? [
                (.rectangle, CGRect(x: 80, y: 70, width: 120, height: 90)), (.ellipse, CGRect(x: 230, y: 90, width: 150, height: 60)),
                (.line, CGRect(x: 90, y: 200, width: 200, height: 70)), (.arrow, CGRect(x: 60, y: 300, width: 180, height: 90)),
                (.rectangle, CGRect(x: 280, y: 410, width: 70, height: 60)),
            ]
            : [
                (.rectangle, CGRect(x: 690, y: 70, width: 90, height: 120)), (.ellipse, CGRect(x: 640, y: 230, width: 90, height: 150)),
                (.line, CGRect(x: 90, y: 200, width: 200, height: 70)), (.arrow, CGRect(x: 350, y: 60, width: 180, height: 90)),
                (.rectangle, CGRect(x: 360, y: 280, width: 90, height: 70)),
            ]
        for (tool, place) in places {
            try make(tool, page, from: place.origin, to: CGPoint(x: place.maxX, y: place.maxY))
            // Filled, so that nothing over or under it could be taken for something else.
            if tool == .rectangle { change(.fill(color: Self.yellow)) }
        }
    }

    func testShapes() throws { try compare("shapes", page: 0) { try shapes(0) } }
    func testShapesOnATurnedPage() throws { try compare("turned", page: 1) { try shapes(1) } }

    private static let green = EditorColor(red: 20, green: 120, blue: 40)
    private static let yellow = EditorColor(red: 255, green: 230, blue: 0)

    private func change(_ changes: EditorChange...) {
        for change in changes { workspace.edit { $0.change(change: change) } }
    }

    func testColoursAndTransparency() throws {
        for page in [0, 1] {
            try compare("colours", page: UInt32(page)) {
                let end = page == 0 ? CGPoint(x: 300, y: 460) : CGPoint(x: 520, y: 330)
                try make(.rectangle, page, from: CGPoint(x: 70, y: 80), to: end)
                change(.fill(color: Self.yellow), .border(color: Self.green), .width(points: 9), .opacity(part: 0.5))
                canvas.run(.turn(degrees: 15))
            }
        }
    }

    /// The comparison is worth something only if it sees what is wrong. Each fault is made on purpose, and is the
    /// smallest that has to be noticed.
    func testEveryFaultIsNoticed() throws {
        try openLarge("faults")
        show(0, dpi: 150)
        // Two that overlap, over what the annotations tint.
        try make(.rectangle, from: CGPoint(x: 80, y: 90), to: CGPoint(x: 200, y: 200))
        change(.fill(color: Self.yellow))
        try make(.ellipse, from: CGPoint(x: 150, y: 120), to: CGPoint(x: 300, y: 260))
        change(.fill(color: Self.green))
        let real = try drawnByTheEngine(try save(), dpi: 150)[0]
        workspace.goBack()

        func look() throws -> Painted.Difference {
            // Without the handles, and then with the same thing selected again.
            canvas.run(.escape)
            show(0, dpi: 150)
            return try painted(0).difference(from: real)
        }
        func isWrongOnScreen() throws -> Bool {
            let seen = try seen(0)
            return !seen.difference(from: try real.asOnTheScreen(seen.screen), exactness: Painted.ofAScreen).isNothing
        }
        func select() { workspace.edit { _ = $0.focus(id: $0.objects().added.last!.id) } }
        let undo = try XCTUnwrap(controller.window?.undoManager)
        let before = try look()
        XCTAssertTrue(before.isNothing, "\(before)")

        let pixel = 72.0 / 150
        for (name, fault) in [
            ("a colour three levels away", { self.change(.fill(color: EditorColor(red: 23, green: 120, blue: 40))) }),
            ("two pixels aside", { self.canvas.run(.nudge(x: 2 * pixel, y: 0)) }),
            ("two pixels below", { self.canvas.run(.nudge(x: 0, y: 2 * pixel)) }),
            ("missing", { self.canvas.run(.delete) }),
            ("behind the other", { self.canvas.run(.arrange(order: .back)) }),
        ] as [(String, () -> Void)] {
            select()
            fault()
            XCTAssertFalse(try look().isNothing, "nobody would notice: \(name)")
            // Not that colour, which is within what a screen changes by itself.
            if !name.contains("colour") { XCTAssertTrue(try isWrongOnScreen(), "nobody would notice on the window: \(name)") }
            undo.undo()
            let after = try look()
            XCTAssertTrue(after.isNothing, "\(name) is not undone: \(after)")
        }

        Painter.isFaulty = true
        defer { Painter.isFaulty = false }
        canvas.leave()
        canvas.refresh()
        XCTAssertFalse(try look().isNothing, "nobody would notice that what tints covers")
    }

    // MARK: Text and pictures

    private static let nowhere = NSRange(location: NSNotFound, length: 0)
    /// Two places without words on the first page and on the turned one.
    private static let empty: [[CGRect]] = [
        [CGRect(x: 60, y: 490, width: 420, height: 110), CGRect(x: 60, y: 610, width: 420, height: 200)],
        [CGRect(x: 40, y: 280, width: 330, height: 110), CGRect(x: 40, y: 395, width: 330, height: 190)],
    ]

    private func write(_ text: String, page: Int, at: CGPoint, width: CGFloat) throws {
        choose(.text)
        try drag(page, from: at, to: CGPoint(x: at.x + width, y: at.y + 30))
        canvas.insertText(text, replacementRange: Self.nowhere)
    }

    private func text(on page: Int) throws {
        let (one, other) = (Self.empty[page][0], Self.empty[page][1])
        try write("Mario Rossi, città: perché no?\nIl 30/12/2026 — €1.250,00 αβγ", page: page, at: CGPoint(x: one.minX + 10, y: one.minY + 10), width: 300)
        change(.textSize(points: 20), .color(color: EditorColor(red: 20, green: 60, blue: 180)))
        canvas.run(.escape)
        // Half transparent and turned: where the letters meet it is not darker.
        try write("Approved W̃ and signed", page: page, at: CGPoint(x: other.minX + 30, y: other.minY + 60), width: 240)
        change(.font(family: .serif), .bold(isOn: true), .italic(isOn: true), .textSize(points: 30), .opacity(part: 0.5))
        canvas.run(.escape)
        canvas.run(.turn(degrees: 15))
    }

    func testText() throws {
        for page in [0, 1] {
            try compare("text", page: UInt32(page), apart: Self.empty[page]) { try text(on: page) }
        }
    }

    /// Four colours in the corners, to see which way it stands, and one of them transparent.
    private func picture() throws -> URL {
        let url = folder.appendingPathComponent("picture.png")
        let context = try XCTUnwrap(
            CGContext(
                data: nil, width: 240, height: 160, bitsPerComponent: 8, bytesPerRow: 0, space: Painter.colors,
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        let colours = [
            CGColor(srgbRed: 0.8, green: 0.1, blue: 0.1, alpha: 1), CGColor(srgbRed: 0.1, green: 0.6, blue: 0.2, alpha: 1),
            CGColor(srgbRed: 0.1, green: 0.2, blue: 0.8, alpha: 1), CGColor(srgbRed: 1, green: 0.8, blue: 0, alpha: 0.5),
        ]
        for (index, color) in colours.enumerated() {
            context.setFillColor(color)
            context.fill(CGRect(x: index % 2 * 120, y: index / 2 * 80, width: 120, height: 80))
        }
        let image = NSBitmapImageRep(cgImage: try XCTUnwrap(context.makeImage()))
        try XCTUnwrap(image.representation(using: .png, properties: [:])).write(to: url)
        return url
    }

    private func drop(_ picture: URL, page: Int, at: CGPoint) throws {
        let count = objects.count
        let place = canvas.convert(try place(page, at.x, at.y), from: nil)
        workspace.edit { $0.addImages(paths: [picture.path], at: EditorPoint(place)) }
        settle { self.objects.count == count + 1 }
    }

    func testPictures() throws {
        for page in [0, 1] {
            let picture = try picture()
            let place = Self.empty[page][1]
            try compare("pictures", page: UInt32(page), apart: Self.empty[page]) {
                // Upright, and as high as the place without words.
                let straight = Self.empty[page][0]
                try drop(picture, page: page, at: CGPoint(x: straight.midX, y: straight.midY))
                canvas.run(.grow(x: -100, y: -100))
                // In the hand it is painted in a quicker way, which must not stay.
                let there = try box(objects[0])
                let middle = CGPoint(x: there.midX, y: there.midY)
                try drag(page, from: middle, to: CGPoint(x: middle.x + 12, y: middle.y + 6), .command)
                try drop(picture, page: page, at: CGPoint(x: place.midX, y: place.midY))
                canvas.run(.turn(degrees: 10))
                change(.opacity(part: 0.7))
            }
        }
    }

    /// The smallest faults that have to be noticed in a text and in a picture.
    func testEveryFaultOfATextAndOfAPictureIsNoticed() throws {
        try openLarge("faults-of-text")
        show(0, dpi: 150)
        let places = Self.empty[0].map { $0.applying(CGAffineTransform(scaleX: 150.0 / 72, y: 150.0 / 72)) }
        try write("Mario Rossi, 30/12/2026", page: 0, at: CGPoint(x: 100, y: 520), width: 300)
        change(.textSize(points: 20))
        canvas.run(.escape)
        try drop(try picture(), page: 0, at: CGPoint(x: 270, y: 700))
        let real = try drawnByTheSystem(try save(), page: 0, dpi: 150)
        workspace.goBack()
        func isWrong(_ index: Int) throws -> Bool {
            while editor.can(command: .escape) { canvas.run(.escape) }
            show(0, dpi: 150)
            return try painted(0).fault(beside: real, in: places[index], .bySystem) != nil
        }
        for index in 0..<2 { XCTAssertFalse(try isWrong(index)) }
        let undo = try XCTUnwrap(controller.window?.undoManager)
        let pixel = 72.0 / 150
        for (index, name, fault) in [
            (0, "half a pixel aside", { self.canvas.run(.nudge(x: pixel / 2, y: 0)) }),
            (0, "half a pixel below", { self.canvas.run(.nudge(x: 0, y: pixel / 2)) }),
            (0, "a letter size one point larger", { self.change(.textSize(points: 21)) }),
            (0, "another font", { self.change(.font(family: .serif)) }),
            (0, "a colour a little lighter", { self.change(.color(color: EditorColor(red: 10, green: 10, blue: 10))) }),
            (0, "missing", { self.canvas.run(.delete) }),
            (1, "one pixel aside", { self.canvas.run(.nudge(x: pixel, y: 0)) }),
            (1, "one pixel below", { self.canvas.run(.nudge(x: 0, y: pixel)) }),
            (1, "upside down", { self.canvas.run(.turn(degrees: 180)) }),
            (1, "a little transparent", { self.change(.opacity(part: 0.95)) }),
            (1, "missing", { self.canvas.run(.delete) }),
        ] as [(Int, String, () -> Void)] {
            let objects = editor.objects().added
            let id = try XCTUnwrap(index == 0 ? objects.first : objects.last).id
            workspace.edit { _ = $0.focus(id: id) }
            fault()
            XCTAssertTrue(try isWrong(index), "nobody would notice, in \(index == 0 ? "a text" : "a picture"): \(name)")
            undo.undo()
            XCTAssertFalse(try isWrong(index), "\(name) is not undone")
        }
    }

    // MARK: Ink, highlights, signature

    func testDrawingByHand() throws {
        for page in [0, 1] {
            try compare("ink", page: UInt32(page)) {
                let from = Self.empty[page][0].origin
                choose(.ink)
                change(.width(points: 6), .opacity(part: 0.5))
                try draw(page, Self.wave(from: CGPoint(x: from.x + 10, y: from.y + 50), width: 250, height: 80))
                try draw(page, Self.wave(from: CGPoint(x: from.x + 10, y: from.y + 130), width: 200, height: 20, times: 9))
                try click(page, CGPoint(x: from.x + 290, y: from.y + 60))
            }
        }
    }

    /// Over the words, which stay black; over the blue box, where the colours are multiplied; and one over the other.
    /// What has been painted a part at a time, beside the same frame painted all at once. Core Graphics makes the soft edge
    /// of a straight line up to 15 levels lighter or darker when the line is cut, also out of this app.
    private func isAsWhole(_ step: String, softness: Int = 16, line: UInt = #line) throws {
        let whole = PageLayers(canvas.painter)
        let frame = try XCTUnwrap(canvas.frameShown)
        whole.show(frame, screen: canvas.bounds.size, pixels: canvas.pixels, isStretching: false)
        for page in frame.pages {
            let apart = try painted(page.page).apart(from: try painted(page.page, in: whole))
            XCTAssertLessThanOrEqual(apart.most, softness, "\(step), page \(page.page + 1): \(apart)", line: line)
        }
    }

    /// Over the words, the boxes and itself, over and over.
    private static func scribble(_ step: Int) -> CGPoint {
        let turn = Double(step) * 0.02
        return CGPoint(x: 200 + 130 * sin(turn), y: 200 + 140 * sin(turn * 1.37))
    }

    /// The small parts of a line become a large one now and then, which is not a change to paint: until the pen goes up
    /// the soft edge can be there twice where two of them met. What is missing, or is left from before, is over a hundred.
    private static let whileDrawing = 64

    func testALineIsPaintedOnlyWhereItGrows() throws {
        try open(try contract(), size: NSSize(width: 1100, height: 900))
        try shapes(0)
        settleSharp()
        choose(.ink)
        for opacity in [Float(1), 0.5] {
            change(.width(points: 6), .opacity(part: opacity))
            try send(try mouse(.leftMouseDown, try place(0, Self.scribble(0).x, Self.scribble(0).y)))
            var pixels = 0
            for step in 1...900 {
                try send(try mouse(.leftMouseDragged, try place(0, Self.scribble(step).x, Self.scribble(step).y)))
                pixels += canvas.pages.paintedPixels
                if step % 90 == 0 { try isAsWhole("\(opacity), \(step) points", softness: Self.whileDrawing) }
            }
            XCTAssertLessThan(pixels / 900, PageLayers.side * PageLayers.side / 4, "a movement paints little, and not whole squares")
            try send(try mouse(.leftMouseUp, try place(0, Self.scribble(900).x, Self.scribble(900).y)))
            try isAsWhole("\(opacity), let go")
        }
        controller.window?.undoManager?.undo()
        try isAsWhole("undone")
    }

    /// All the changes are painted in part, and not only the lines.
    func testWhatChangesIsPaintedAsAWhole() throws {
        try open(try contract(), size: NSSize(width: 1100, height: 900))
        settleSharp()
        try drop(try picture(), page: 0, at: CGPoint(x: 220, y: 300))
        try isAsWhole("a picture")
        try send(try mouse(.leftMouseDown, try place(0, 220, 300)))
        for step in 1...6 {
            try send(try mouse(.leftMouseDragged, try place(0, 220 + CGFloat(step) * 7.3, 300 - CGFloat(step) * 11.1)))
            try isAsWhole("dragged \(step)")
        }
        try send(try mouse(.leftMouseUp, try place(0, 264, 233)))
        try isAsWhole("let go, and painted well")
        change(.opacity(part: 0.4))
        try isAsWhole("lighter")
        canvas.run(.turn(degrees: 15))
        try isAsWhole("turned")
        try write("Però, €", page: 0, at: CGPoint(x: 90, y: 120), width: 200)
        workspace.edit { $0.focus(id: $0.objects().added.last!.id) }
        try press(.carriageReturn)
        XCTAssertTrue(editor.isWriting())
        for letter in "abc" { try press(String(letter)); try isAsWhole("writing \(letter)") }
        canvas.selectAll(nil)
        try isAsWhole("selected")
        canvas.setMarkedText("か", selectedRange: NSRange(location: 1, length: 0), replacementRange: NSRange(location: NSNotFound, length: 0))
        try isAsWhole("composing")
        canvas.run(.escape)
        try isAsWhole("written")
        workspace.edit { $0.scrollBy(x: 0, y: 37) }
        try isAsWhole("scrolled")
        controller.window?.undoManager?.undo()
        try isAsWhole("undone")
    }

    private func highlights(_ page: Int) throws {
        choose(.highlight)
        // Where the words are is asked now.
        settle()
        // Portrait: the words go across. Turned: they go down.
        let (start, end) = page == 0
            ? (CGPoint(x: 80, y: 150), CGPoint(x: 200, y: 200)) : (CGPoint(x: 640, y: 80), CGPoint(x: 590, y: 200))
        try drag(page, from: start, to: end)
        // No words here: a rectangle.
        let box = page == 0 ? CGRect(x: 100, y: 430, width: 220, height: 60) : CGRect(x: 380, y: 180, width: 50, height: 150)
        try drag(page, from: box.origin, to: CGPoint(x: box.maxX, y: box.maxY))
        try drag(page, from: CGPoint(x: box.minX + 10, y: box.minY + 10), to: CGPoint(x: box.maxX + 30, y: box.maxY + 30))
        XCTAssertGreaterThanOrEqual(objects.count, 2)
    }

    func testHighlighting() throws {
        for page in [0, 1] { try compare("highlight", page: UInt32(page)) { try highlights(page) } }
    }

    func testASignature() throws {
        try compare("signature", page: 0) {
            let signing = Signing()
            for (index, point) in Self.wave(from: CGPoint(x: 60, y: 90), width: 340, height: 90, times: 5).enumerated() {
                let at = EditorPoint(point)
                if index == 0 { signing.press(at: at) } else { signing.moved(at: at) }
            }
            signing.release()
            workspace.edit { $0.signWithDrawing(signing: signing, remember: false) }
            settle { self.objects.count == 1 }
            try drag(0, from: CGPoint(x: try box(objects[0]).midX, y: try box(objects[0]).midY), to: CGPoint(x: 240, y: 680))
        }
    }

    /// A highlight that covers instead of tinting is the fault that would hide the words of a contract.
    func testAFaultOfAHighlightIsNoticed() throws {
        try openLarge("faults-of-highlight")
        show(0, dpi: 150)
        choose(.highlight)
        // Where the words are is asked now.
        settle()
        // On one line, along words that are on white and on what an annotation tints.
        try drag(0, from: CGPoint(x: 80, y: 95), to: CGPoint(x: 220, y: 95))
        let real = try drawnByTheEngine(try save(), dpi: 150)[0]
        workspace.goBack()
        func look() throws -> Painted.Difference {
            while editor.can(command: .escape) { canvas.run(.escape) }
            show(0, dpi: 150)
            return try painted(0).difference(from: real, sides: sidesOfHighlights(0, dpi: 150))
        }
        let before = try look()
        XCTAssertTrue(before.isNothing, "\(before)")
        workspace.edit { _ = $0.focus(id: $0.objects().added[0].id) }
        canvas.run(.nudge(x: 2 * 72.0 / 150, y: 0))
        XCTAssertFalse(try look().isNothing, "nobody would notice two pixels aside")
        controller.window?.undoManager?.undo()
        Painter.isFaulty = true
        defer { Painter.isFaulty = false }
        canvas.leave()
        canvas.refresh()
        XCTAssertFalse(try look().isNothing, "nobody would notice that it covers the words")
    }
}
