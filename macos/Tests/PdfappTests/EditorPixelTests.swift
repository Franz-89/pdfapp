import AppKit
import PdfappCore
import XCTest

@testable import Pdfapp

/// A picture whose pixels can be read.
final class Painted {
    let width: Int
    let height: Int
    let context: CGContext

    init(width: Int, height: Int) {
        self.width = width
        self.height = height
        context = CGContext(
            data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4, space: Painter.colors,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        context.interpolationQuality = .none
    }

    private var bytes: UnsafeMutablePointer<UInt8> { context.data!.assumingMemoryBound(to: UInt8.self) }

    subscript(x: Int, y: Int) -> [Int] {
        let first = (y * width + x) * 4
        return (0..<3).map { Int(bytes[first + $0]) }
    }

    /// How far a colour can be from those within a pixel: every program softens the edges in its own way.
    private static let tolerance = 24

    /// How many pixels have a colour that the other picture does not have there nor within `reach` pixels.
    func strangers(in other: Painted, reach: Int = 1) -> Int {
        guard width == other.width, height == other.height else { return .max }
        var count = 0
        for y in 0..<height {
            for x in 0..<width {
                let first = (y * width + x) * 4
                if (0..<3).allSatisfy({ abs(Int(bytes[first + $0]) - Int(other.bytes[first + $0])) <= Self.tolerance }) { continue }
                var (least, most) = ([255, 255, 255], [0, 0, 0])
                for row in max(0, y - reach)...min(height - 1, y + reach) {
                    for column in max(0, x - reach)...min(width - 1, x + reach) {
                        for part in 0..<3 {
                            let value = Int(other.bytes[(row * width + column) * 4 + part])
                            least[part] = min(least[part], value)
                            most[part] = max(most[part], value)
                        }
                    }
                }
                let isThere = (0..<3).allSatisfy {
                    let value = Int(bytes[first + $0])
                    return value >= least[$0] - Self.tolerance && value <= most[$0] + Self.tolerance
                }
                if !isThere { count += 1 }
            }
        }
        return count
    }

    func write(_ name: String) {
        guard let folder = ProcessInfo.processInfo.environment["PDFAPP_EDITOR_PICTURES"], let image = context.makeImage() else { return }
        let data = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])
        try? data?.write(to: URL(fileURLWithPath: folder).appendingPathComponent(name + ".png"))
    }
}

/// What is seen is what is saved: the pixels of the app beside those of the saved file, drawn by the engine.
@MainActor
final class EditorPixelTests: EditorTestCase {
    /// Edits a document, saves it, and opens what was saved in the same window size at the same zoom.
    private func compare(
        _ name: String, page: UInt32, zooms: [EditorCommand], reach: Int = 1, most: Int = 0, line: UInt = #line, _ edit: () throws -> Void
    ) throws {
        try open(try contract("\(name).pdf"))
        canvas.run(.fitPage)
        workspace.edit { $0.goTo(page: page) }
        settleSharp()
        try edit()
        canvas.run(.escape)
        var seen: [Painted] = []
        for zoom in zooms {
            // What fits depends on the page in sight.
            workspace.edit { $0.goTo(page: page) }
            canvas.run(zoom)
            workspace.edit { $0.goTo(page: page) }
            settleSharp()
            seen.append(try painted(page))
        }
        let saved = try save()
        controller.window?.orderOut(nil)
        try open(saved)
        for (index, zoom) in zooms.enumerated() {
            // What fits depends on the page in sight.
            workspace.edit { $0.goTo(page: page) }
            canvas.run(zoom)
            workspace.edit { $0.goTo(page: page) }
            settleSharp()
            let real = try painted(page)
            seen[index].write("\(name)-\(page)-\(index)-app")
            real.write("\(name)-\(page)-\(index)-saved")
            XCTAssertLessThanOrEqual(seen[index].strangers(in: real, reach: reach), most, "\(name), \(zoom): the app shows what is not saved", line: line)
            XCTAssertLessThanOrEqual(real.strangers(in: seen[index], reach: reach), most, "\(name), \(zoom): something saved is not shown", line: line)
        }
    }

    /// Where there are no words: two soft edges of different things, one over the other, make colours that are in
    /// neither picture.
    private static let empty = [CGPoint(x: 70, y: 500), CGPoint(x: 70, y: 290)]

    /// PDFium puts the letters, and the sides of a picture, on whole pixels: they can be one further.
    private static let rounded = 2

    /// In a picture of a million pixels: the very corners of what is turned, and where a soft edge crosses a letter.
    private static let corners = 8

    /// The comparison sees what a person would.
    func testSomethingOutOfPlaceIsFound() throws {
        try open(try contract())
        canvas.run(.fitPage)
        choose(.text)
        try click(0, CGPoint(x: 90, y: 500))
        canvas.insertText("Mario", replacementRange: Self.nowhere)
        canvas.run(.escape)
        settleSharp()
        let before = try painted(0)
        XCTAssertEqual(before.strangers(in: try painted(0)), 0)
        canvas.run(.nudge(x: 2, y: 0))
        settleSharp()
        XCTAssertGreaterThan(before.strangers(in: try painted(0), reach: Self.rounded), 20)
    }

    private static let zooms: [EditorCommand] = [.fitPage, .zoom(zoom: 1.5)]

    /// Over words, over the blue box, under what tints and under what covers.
    private func shapes(_ page: Int) throws {
        for (tool, place) in [
            (EditorTool.rectangle, CGRect(x: 80, y: 70, width: 120, height: 90)),
            (.ellipse, CGRect(x: 230, y: 90, width: 150, height: 60)),
            (.line, CGRect(x: 90, y: 200, width: 200, height: 70)),
            (.arrow, CGRect(x: 60, y: 300, width: 180, height: 90)),
            (.rectangle, CGRect(x: 280, y: 410, width: 70, height: 60)),
        ] {
            try make(tool, page, from: place.origin, to: CGPoint(x: place.maxX, y: place.maxY))
        }
    }

    func testShapes() throws { try compare("shapes", page: 0, zooms: Self.zooms) { try shapes(0) } }
    func testShapesOnATurnedPage() throws { try compare("turned", page: 1, zooms: Self.zooms) { try shapes(1) } }

    func testText() throws {
        for page in [0, 1] {
            try compare("text", page: UInt32(page), zooms: Self.zooms, reach: Self.rounded, most: Self.corners) {
                choose(.text)
                try click(page, Self.empty[page])
                canvas.insertText("Mario Rossi, città: perché no?\nIl 30/12/2026 — €1.250,00 αβγ", replacementRange: Self.nowhere)
                workspace.edit { $0.change(change: .textSize(points: 22)) }
                workspace.edit { $0.change(change: .color(color: EditorColor(red: 20, green: 60, blue: 180))) }
                canvas.run(.escape)
                // Half transparent and turned: where the letters meet it is not darker.
                choose(.text)
                let second = CGPoint(x: Self.empty[page].x, y: Self.empty[page].y + 130)
                try drag(page, from: second, to: CGPoint(x: second.x + 240, y: second.y + 30))
                canvas.insertText("Approved W̃ and signed", replacementRange: Self.nowhere)
                for change: EditorChange in [.font(family: .serif), .bold(isOn: true), .italic(isOn: true), .textSize(points: 30), .opacity(part: 0.5)] {
                    workspace.edit { $0.change(change: change) }
                }
                canvas.run(.escape)
                canvas.run(.turn(degrees: 20))
            }
            controller.window?.orderOut(nil)
        }
    }

    private static let nowhere = NSRange(location: NSNotFound, length: 0)

    /// Four colours in the corners, to see which way it stands, and a part that is transparent.
    private func picture() throws -> URL {
        let url = folder.appendingPathComponent("picture.png")
        let context = try XCTUnwrap(
            CGContext(
                data: nil, width: 240, height: 160, bitsPerComponent: 8, bytesPerRow: 0, space: Painter.colors,
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        for (index, color) in [CGColor(srgbRed: 0.8, green: 0.1, blue: 0.1, alpha: 1), CGColor(srgbRed: 0.1, green: 0.6, blue: 0.2, alpha: 1),
            CGColor(srgbRed: 0.1, green: 0.2, blue: 0.8, alpha: 1), CGColor(srgbRed: 1, green: 0.8, blue: 0, alpha: 0.5)].enumerated()
        {
            context.setFillColor(color)
            context.fill(CGRect(x: index % 2 * 120, y: index / 2 * 80, width: 120, height: 80))
        }
        let image = NSBitmapImageRep(cgImage: try XCTUnwrap(context.makeImage()))
        try XCTUnwrap(image.representation(using: .png, properties: [:])).write(to: url)
        return url
    }

    func testImages() throws {
        for page in [0, 1] {
            let url = try picture()
            try compare("images", page: UInt32(page), zooms: Self.zooms, reach: Self.rounded, most: Self.corners) {
                let board = NSPasteboard(name: .init("pdfapp-drop-\(getpid())"))
                board.clearContents()
                board.writeObjects([url as NSURL])
                let at = canvas.convert(try place(page, Self.empty[page].x + 130, Self.empty[page].y + 100), from: nil)
                XCTAssertTrue(canvas.drop(board, at: EditorPoint(at)))
                settle { self.objects.count == 1 }
                canvas.run(.turn(degrees: 10))
                workspace.edit { $0.change(change: .opacity(part: 0.7)) }
            }
            controller.window?.orderOut(nil)
        }
    }

    func testDrawingByHand() throws {
        for page in [0, 1] {
            try compare("ink", page: UInt32(page), zooms: Self.zooms) {
                let from = Self.empty[page]
                choose(.ink)
                workspace.edit { $0.change(change: .width(points: 6)) }
                workspace.edit { $0.change(change: .opacity(part: 0.5)) }
                try draw(page, Self.wave(from: CGPoint(x: from.x, y: from.y + 60), width: 250, height: 90))
                try draw(page, Self.wave(from: CGPoint(x: from.x, y: from.y + 160), width: 200, height: 20, times: 9))
                try click(page, CGPoint(x: from.x + 280, y: from.y + 60))
            }
            controller.window?.orderOut(nil)
        }
    }

    /// Over the words, which stay black; over the blue box, where the colours are multiplied; and one over the other.
    func testHighlighting() throws {
        for page in [0, 1] {
            try compare("highlight", page: UInt32(page), zooms: Self.zooms, most: Self.corners) {
                choose(.highlight)
                // Portrait: the words go across. Turned: they go down.
                let (start, end) = page == 0
                    ? (CGPoint(x: 80, y: 150), CGPoint(x: 200, y: 200)) : (CGPoint(x: 640, y: 80), CGPoint(x: 590, y: 200))
                try drag(page, from: start, to: end)
                XCTAssertEqual(objects.count, 1)
                // No words here: a rectangle.
                let box = page == 0 ? CGRect(x: 100, y: 430, width: 220, height: 60) : CGRect(x: 380, y: 180, width: 50, height: 150)
                try drag(page, from: box.origin, to: CGPoint(x: box.maxX, y: box.maxY))
                try drag(page, from: CGPoint(x: box.minX + 10, y: box.minY + 10), to: CGPoint(x: box.maxX + 30, y: box.maxY + 30))
                XCTAssertGreaterThanOrEqual(objects.count, 2)
            }
            controller.window?.orderOut(nil)
        }
    }

    func testColoursAndTransparency() throws {
        try compare("colours", page: 0, zooms: Self.zooms) {
            try make(.rectangle, from: CGPoint(x: 70, y: 80), to: CGPoint(x: 300, y: 460))
            for change: EditorChange in [
                .fill(color: EditorColor(red: 255, green: 230, blue: 0)), .border(color: EditorColor(red: 20, green: 120, blue: 40)),
                .width(points: 9), .opacity(part: 0.5),
            ] {
                workspace.edit { $0.change(change: change) }
            }
            canvas.run(.turn(degrees: 15))
        }
    }
}
