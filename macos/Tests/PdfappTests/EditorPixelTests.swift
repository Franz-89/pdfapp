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

    /// How many pixels have a colour that the other picture does not have there nor just beside.
    func strangers(in other: Painted) -> Int {
        guard width == other.width, height == other.height else { return .max }
        var count = 0
        for y in 0..<height {
            for x in 0..<width {
                let first = (y * width + x) * 4
                if (0..<3).allSatisfy({ abs(Int(bytes[first + $0]) - Int(other.bytes[first + $0])) <= Self.tolerance }) { continue }
                var (least, most) = ([255, 255, 255], [0, 0, 0])
                for row in max(0, y - 1)...min(height - 1, y + 1) {
                    for column in max(0, x - 1)...min(width - 1, x + 1) {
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
        _ name: String, page: UInt32, zooms: [EditorCommand], line: UInt = #line, _ edit: () throws -> Void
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
            XCTAssertEqual(seen[index].strangers(in: real), 0, "\(name), \(zoom): the app shows what is not saved", line: line)
            XCTAssertEqual(real.strangers(in: seen[index]), 0, "\(name), \(zoom): something saved is not shown", line: line)
        }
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
