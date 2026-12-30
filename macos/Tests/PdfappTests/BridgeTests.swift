import AppKit
import PdfappCore
import UniformTypeIdentifiers
import XCTest

@testable import Pdfapp

/// A desk used from Swift, with the real worker and the threads of the background. They need `PDFAPP_WORKER`.
@MainActor
final class BridgeTests: XCTestCase {
    private var folder: URL!
    private var app: DeskApp!
    private var desk: Desk!
    private var wakes = 0

    override func setUp() async throws {
        guard let worker = ProcessInfo.processInfo.environment["PDFAPP_WORKER"] else {
            throw XCTSkip("PDFAPP_WORKER is not set")
        }
        folder = try temporaryFolder()
        let settings = folder.appendingPathComponent("settings.json").path
        app = DeskApp(worker: worker, settings: settings, language: .english, photos: SystemPhotos())
        desk = app.openDesk(
            waker: MainWaker { [weak self] in
                XCTAssertTrue(Thread.isMainThread)
                self?.wakes += 1
                self?.desk.pump()
            })
    }

    override func tearDown() async throws { (desk, app) = (nil, nil) }

    private func wait(line: UInt = #line, until isDone: () -> Bool) {
        let limit = Date().addingTimeInterval(30)
        while !isDone(), Date() < limit { RunLoop.main.run(until: Date().addingTimeInterval(0.01)) }
        XCTAssertTrue(isDone(), "it takes too long", line: line)
    }

    private var shown: [DeskFile] { desk.shown().compactMap { desk.file(id: $0) } }

    private func areReady(_ count: Int) -> Bool { shown.count == count && shown.allSatisfy { $0.state == .ready } }

    /// Pages of 200 by 300 points, white with a red upper half.
    private func makePdf(_ name: String, pages: Int) throws -> URL {
        let url = folder.appendingPathComponent(name)
        var box = CGRect(x: 0, y: 0, width: 200, height: 300)
        let context = try XCTUnwrap(CGContext(url as CFURL, mediaBox: &box, nil))
        for _ in 0..<pages {
            context.beginPDFPage(nil)
            context.setFillColor(CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1))
            context.fill(CGRect(x: 0, y: 150, width: 200, height: 150))
            context.endPDFPage()
        }
        context.closePDF()
        return url
    }

    /// A photo, 300 by 200 but lying on its side, that says where it was taken.
    private func makePhoto(_ name: String) throws -> URL {
        let url = folder.appendingPathComponent(name)
        let context = try XCTUnwrap(
            CGContext(
                data: nil, width: 300, height: 200, bitsPerComponent: 8, bytesPerRow: 0,
                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
        context.setFillColor(CGColor(srgbRed: 0, green: 0, blue: 1, alpha: 1))
        context.fill(CGRect(x: 0, y: 0, width: 300, height: 200))
        let type = UTType.heic.identifier as CFString
        let destination = try XCTUnwrap(CGImageDestinationCreateWithURL(url as CFURL, type, 1, nil))
        let about: [CFString: Any] = [
            kCGImagePropertyOrientation: 6,
            kCGImagePropertyGPSDictionary: [
                kCGImagePropertyGPSLatitude: 45.4642, kCGImagePropertyGPSLatitudeRef: "N",
                kCGImagePropertyGPSLongitude: 9.19, kCGImagePropertyGPSLongitudeRef: "E",
            ] as [CFString: Any],
        ]
        CGImageDestinationAddImage(destination, try XCTUnwrap(context.makeImage()), about as CFDictionary)
        guard CGImageDestinationFinalize(destination) else { throw XCTSkip("this computer cannot write HEIC") }
        return url
    }

    private func picture(of file: DeskFile, page: UInt32 = 0) throws -> NSBitmapImageRep {
        let request = PreviewRequest(file: file.id, page: page, pixels: previewPixels(longestSide: 200))
        desk.wantPreviews(wanted: [request])
        wait { desk.preview(request: request) != nil }
        let image = try XCTUnwrap(desk.preview(request: request)?.image)
        // The picture of Rust is held by the image alone: letting go of the rest changes nothing.
        desk.wantPreviews(wanted: [])
        return NSBitmapImageRep(cgImage: image)
    }

    /// Only which of red, green and blue there are: the exact ones depend on the profile of the screen.
    private func color(_ image: NSBitmapImageRep, _ x: Int, _ y: Int) throws -> [Int] {
        let color = try XCTUnwrap(image.colorAt(x: x, y: y)?.usingColorSpace(.sRGB))
        return [color.redComponent, color.greenComponent, color.blueComponent].map { Int($0.rounded()) }
    }

    func testAFileIsReadAndDrawnTheRightWayUp() throws {
        desk.addFiles(paths: [try makePdf("a.pdf", pages: 3).path], position: nil)
        wait { areReady(1) }
        XCTAssertGreaterThan(wakes, 0)
        XCTAssertTrue(desk.news().changes.details)
        XCTAssertEqual(shown[0].size, PageSize(width: 200, height: 300))
        let image = try picture(of: shown[0], page: 2)
        XCTAssertEqual(image.pixelsHigh, 256)
        XCTAssertEqual(try color(image, 80, 20), [1, 0, 0])
        XCTAssertEqual(try color(image, 80, 230), [1, 1, 1])
    }

    func testPagesArePutTogetherAndSaved() throws {
        desk.addFiles(paths: [try makePdf("a.pdf", pages: 3).path], position: nil)
        wait { areReady(1) }
        desk.choose(tool: "organize")
        let first = desk.pageTiles()[0].id
        XCTAssertNotNil(desk.doWithPages(command: .rotateRight, ids: [first]))
        XCTAssertNotNil(desk.movePages(ids: [first], position: 3))
        XCTAssertEqual(desk.pagesToSelect(), [first])
        XCTAssertEqual(desk.page(index: 2)?.angle, 90)
        XCTAssertEqual(desk.undoName(), text("app.pages.move"))
        wait { desk.canRun() }
        desk.start()
        wait { desk.stage() == .results }
        let summary = try XCTUnwrap(desk.summary())
        XCTAssertEqual(summary.created.count, 1)
        XCTAssertEqual(summary.folders, [folder.path])
    }

    func testAPhotoBecomesADocumentThatDoesNotSayWhereItWasTaken() throws {
        let photo = try makePhoto("photo.heic")
        let about = CGImageSourceCopyPropertiesAtIndex(
            try XCTUnwrap(CGImageSourceCreateWithURL(photo as CFURL, nil)), 0, nil) as? [CFString: Any]
        XCTAssertNotNil(about?[kCGImagePropertyGPSDictionary], "the test needs a photo with a place")
        desk.addFiles(paths: [photo.path], position: nil)
        wait { areReady(1) }
        XCTAssertEqual(shown[0].size, PageSize(width: 200, height: 300), "as displayed")
        let image = try picture(of: shown[0])
        XCTAssertEqual([image.pixelsWide, image.pixelsHigh], [170, 256])
        XCTAssertEqual(try color(image, 80, 100), [0, 0, 1])

        desk.choose(tool: "images-to-pdf")
        wait { desk.canRun() }
        desk.start()
        wait { desk.stage() == .results && areReady(1) }
        let made = URL(fileURLWithPath: shown[0].path)
        XCTAssertEqual(made.deletingLastPathComponent().path, folder.path, "not among the temporary files")
        let size = try XCTUnwrap(shown[0].size)
        XCTAssertGreaterThan(size.height, size.width, "still standing")
        // The engine puts a JPEG in the document as it is.
        let document = try Data(contentsOf: made)
        let start = try XCTUnwrap(document.range(of: Data([0xff, 0xd8, 0xff])))
        let jpeg = try XCTUnwrap(CGImageSourceCreateWithData(document[start.lowerBound...] as CFData, nil))
        let kept = try XCTUnwrap(CGImageSourceCopyPropertiesAtIndex(jpeg, 0, nil) as? [CFString: Any])
        XCTAssertNil(kept[kCGImagePropertyGPSDictionary])
        XCTAssertEqual(kept[kCGImagePropertyOrientation] as? Int, 6)
    }
}
