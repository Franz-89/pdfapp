import AppKit
import CoreText
import PDFKit
import PdfappCore
import XCTest

@testable import Pdfapp

/// Documents with something to change in them: lines of text and images that were there already.
@MainActor
class DocumentCase: EditorTestCase {
    let nowhere = NSRange(location: NSNotFound, length: 0)
    var written: String? { editor.typing()?.text }

    /// The lines and the images of the document that are on the pages in sight.
    var pieces: [EditorObject] { editor.objects().filter { !$0.isAdded } }

    static let words = ["Invoice 2026 for Mario Rossi", "Total to pay: 1250 euro", "The quick brown fox jumps over the lazy dog", "Thank you, and see you soon"]
    /// Where the lines and the image of a letter are, in points from the top of the page.
    static let lines = [CGPoint(x: 72, y: 100), CGPoint(x: 72, y: 140), CGPoint(x: 72, y: 180), CGPoint(x: 72, y: 640)]
    static let image = CGRect(x: 150, y: 300, width: 180, height: 120)

    /// Four colours in the corners, to see which way it stands.
    static func colours(_ corners: [CGColor] = [
        CGColor(srgbRed: 0.8, green: 0.1, blue: 0.1, alpha: 1), CGColor(srgbRed: 0.1, green: 0.6, blue: 0.2, alpha: 1),
        CGColor(srgbRed: 0.1, green: 0.2, blue: 0.8, alpha: 1), CGColor(srgbRed: 1, green: 0.8, blue: 0, alpha: 1),
    ]) -> CGImage {
        let context = CGContext(
            data: nil, width: 240, height: 160, bitsPerComponent: 8, bytesPerRow: 0, space: Painter.colors,
            bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
        for (index, color) in corners.enumerated() {
            context.setFillColor(color)
            context.fill(CGRect(x: index % 2 * 120, y: index / 2 * 80, width: 120, height: 80))
        }
        return context.makeImage()!
    }

    /// Another picture, as a file.
    func otherPicture(_ name: String = "other.png", _ type: NSBitmapImageRep.FileType = .png) throws -> URL {
        let grey = [0.2, 0.4, 0.6, 0.8].map { CGColor(srgbRed: $0, green: 0.3, blue: $0, alpha: 1) }
        let url = folder.appendingPathComponent(name)
        try XCTUnwrap(NSBitmapImageRep(cgImage: Self.colours(grey)).representation(using: type, properties: [:])).write(to: url)
        return url
    }

    /// Two pages, the second turned by 90 degrees, each with four lines in a font of its own and an image. With `scan`
    /// the image is as large as the page and there are no words.
    func letter(_ name: String = "letter.pdf", scan: Bool = false) throws -> URL {
        let url = folder.appendingPathComponent(name)
        var box = CGRect(origin: .zero, size: Self.portrait)
        let context = try XCTUnwrap(CGContext(url as CFURL, mediaBox: &box, nil))
        for _ in 0..<2 {
            context.beginPDFPage(nil)
            if scan {
                context.draw(Self.colours(), in: box)
            } else {
                for (at, words) in zip(Self.lines, Self.words) {
                    let font = CTFontCreateWithName("Georgia" as CFString, 18, nil)
                    let look = [kCTFontAttributeName: font, kCTForegroundColorAttributeName: CGColor(gray: 0, alpha: 1)] as [CFString: Any]
                    context.textPosition = CGPoint(x: at.x, y: box.height - at.y)
                    CTLineDraw(CTLineCreateWithAttributedString(NSAttributedString(string: words, attributes: look as? [NSAttributedString.Key: Any])), context)
                }
                let there = Self.image
                context.draw(Self.colours(), in: CGRect(x: there.minX, y: box.height - there.maxY, width: there.width, height: there.height))
            }
            context.endPDFPage()
        }
        context.closePDF()
        let made = try XCTUnwrap(PDFDocument(url: url))
        made.page(at: 1)?.rotation = 90
        XCTAssertTrue(made.write(to: url))
        return url
    }

    /// One page with this many short lines.
    func crowded(_ count: Int = 2000) throws -> URL {
        let url = folder.appendingPathComponent("crowded.pdf")
        var box = CGRect(origin: .zero, size: Self.portrait)
        let context = try XCTUnwrap(CGContext(url as CFURL, mediaBox: &box, nil))
        context.beginPDFPage(nil)
        let font = CTFontCreateWithName("Georgia" as CFString, 5, nil)
        for number in 0..<count {
            let (column, row) = (number % 20, number / 20)
            context.textPosition = CGPoint(x: 20 + CGFloat(column) * 28, y: 820 - CGFloat(row) * 7.8)
            let words = NSAttributedString(string: "n \(number)", attributes: [.font: font])
            CTLineDraw(CTLineCreateWithAttributedString(words), context)
        }
        context.endPDFPage()
        context.closePDF()
        return url
    }

    /// Waits for what the engine says of the page.
    func openDocument(_ url: URL, size: NSSize = NSSize(width: 1200, height: 760)) throws {
        try open(url, size: size)
        settle { !self.pieces.isEmpty }
        show(controller)
    }

    func line(_ words: String) throws -> EditorObject {
        try XCTUnwrap(pieces.first { $0.name.contains(words) }, "no \(words) in \(pieces.map(\.name))")
    }

    /// The first one that is not a line, on a page.
    func picture(_ page: UInt32 = 0) throws -> EditorObject {
        try XCTUnwrap(pieces.first { $0.page == page && $0.name.hasPrefix(text("app.editor.piece.picture")) }, "\(pieces.map(\.name))")
    }

    func middle(_ piece: EditorObject) throws -> CGPoint {
        let box = try box(piece)
        return CGPoint(x: box.midX, y: box.midY)
    }

    /// Drags something of the document by so many points. ⌘ keeps it from being aligned with what is near, and is held
    /// only after the press: with it a press takes only what is selected already.
    func pull(_ piece: EditorObject, by: CGPoint) throws {
        let from = try middle(piece)
        let page = Int(piece.page)
        let (start, end) = (try place(page, from.x, from.y), try place(page, from.x + by.x, from.y + by.y))
        try send(try mouse(.leftMouseDown, start))
        for part in [0.25, 0.5, 0.75, 1] as [CGFloat] {
            let at = NSPoint(x: start.x + (end.x - start.x) * part, y: start.y + (end.y - start.y) * part)
            try send(try mouse(.leftMouseDragged, at, .command))
        }
        try send(try mouse(.leftMouseUp, end, .command))
    }

    /// Clicks in a line and waits for its letters.
    func writeIn(_ words: String) throws {
        let piece = try line(words)
        try click(Int(piece.page), try middle(piece))
        settle { self.editor.typing() != nil }
    }

    func type(_ text: String) throws { for letter in text { try press(String(letter)) } }

    /// The engine has drawn everything, and nothing is over the pages.
    func settleInPage() {
        // What is done in a line whose letters have not come yet waits for them, Escape too.
        settle { self.editor.typing() != nil || !self.editor.isWriting() }
        while editor.can(command: .escape) { canvas.run(.escape) }
        settle { self.canvas.frameShown?.pages.allSatisfy { page in page.marks.allSatisfy { if case .object = $0 { false } else { true } } } == true }
    }

    /// What the saved file says, as another program reads it.
    func textOfSaved(page: Int? = nil) throws -> String {
        let document = try XCTUnwrap(PDFDocument(url: try save()))
        return try XCTUnwrap(page.map { document.page(at: $0)?.string } ?? document.string)
    }
}
