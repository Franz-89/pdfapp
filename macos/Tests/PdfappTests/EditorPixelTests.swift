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

    func difference(from other: Painted, exactness: Int = Painted.exactness) -> Difference {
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

    private func compare(_ name: String, page: UInt32, line: UInt = #line, _ edit: () throws -> Void) throws {
        try openLarge(name)
        show(page, dpi: Self.sizes[0])
        try edit()
        while editor.can(command: .escape) { canvas.run(.escape) }
        var (painted, seen): ([Painted], [Painted]) = ([], [])
        for dpi in Self.sizes {
            show(page, dpi: dpi)
            painted.append(try self.painted(page))
            seen.append(try self.seen(page))
        }
        let saved = try save()
        for (index, dpi) in Self.sizes.enumerated() {
            let real = try drawnByTheEngine(saved, dpi: dpi)[Int(page)]
            painted[index].write("\(name)-\(page)-\(dpi)-layers")
            seen[index].write("\(name)-\(page)-\(dpi)-window")
            real.write("\(name)-\(page)-\(dpi)-engine")
            let inLayers = painted[index].difference(from: real)
            XCTAssertTrue(inLayers.isNothing, "\(name), page \(page + 1), \(dpi) dpi, layers: \(inLayers)", line: line)
            let onScreen = seen[index].difference(from: try real.asOnTheScreen(seen[index].screen), exactness: Painted.ofAScreen)
            XCTAssertTrue(onScreen.isNothing, "\(name), page \(page + 1), \(dpi) dpi, window: \(onScreen)", line: line)
        }
        controller.window?.orderOut(nil)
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
        func select() { workspace.edit { _ = $0.focus(id: $0.objects().last!.id) } }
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
}
