import AppKit
import ImageIO
import PdfappCore
import UniformTypeIdentifiers
import XCTest

@testable import Pdfapp

@MainActor
final class PhotoTests: DeskTestCase {
    /// 60 by 40, red on the left and blue on the right, to be shown turned by `orientation`.
    private func makeHeic(_ url: URL, orientation: Int) throws {
        let context = try XCTUnwrap(
            CGContext(
                data: nil, width: 60, height: 40, bitsPerComponent: 8, bytesPerRow: 0,
                space: CGColorSpace(name: CGColorSpace.displayP3)!,
                bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
        context.setFillColor(CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1))
        context.fill(CGRect(x: 0, y: 0, width: 30, height: 40))
        context.setFillColor(CGColor(srgbRed: 0, green: 0, blue: 1, alpha: 1))
        context.fill(CGRect(x: 30, y: 0, width: 30, height: 40))
        let type = UTType.heic.identifier as CFString
        guard let destination = CGImageDestinationCreateWithURL(url as CFURL, type, 1, nil) else {
            throw XCTSkip("this computer cannot write HEIC")
        }
        let place: [CFString: Any] = [kCGImagePropertyGPSLatitude: 45.0, kCGImagePropertyGPSLatitudeRef: "N"]
        CGImageDestinationAddImage(
            destination, try XCTUnwrap(context.makeImage()),
            [kCGImagePropertyOrientation: orientation, kCGImagePropertyGPSDictionary: place] as CFDictionary)
        guard CGImageDestinationFinalize(destination) else { throw XCTSkip("this computer cannot write HEIC") }
    }

    /// The temporary folders of this program: other apps may have theirs.
    private var before: Set<String> = []

    override func setUp() async throws {
        try await super.setUp()
        before = try temporaryFolders()
    }

    private func temporaryFolders() throws -> Set<String> {
        let found = try FileManager.default.contentsOfDirectory(atPath: NSTemporaryDirectory())
        return Set(found.filter { $0.hasPrefix("pdfapp-private-") })
    }

    private func leftovers() throws -> Set<String> { try temporaryFolders().subtracting(before) }

    func testAPhotoBecomesAJpegThatLooksTheSame() throws {
        let photo = folder.appendingPathComponent("IMG è 1.HEIC")
        try makeHeic(photo, orientation: 6)
        let jpeg = folder.appendingPathComponent("made.jpg")
        try SystemPhotos().convert(photo: photo.path, jpeg: jpeg.path)
        XCTAssertEqual(try SystemPhotos().size(photo: photo.path), PageSize(width: 40, height: 60))

        let source = try XCTUnwrap(CGImageSourceCreateWithURL(jpeg as CFURL, nil))
        XCTAssertEqual(CGImageSourceGetType(source) as String?, UTType.jpeg.identifier)
        let properties = try XCTUnwrap(CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any])
        XCTAssertNil(properties[kCGImagePropertyGPSDictionary], "where it was taken stays private")
        // As it is seen: standing, with the red above.
        let options = [
            kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: 60,
        ] as [CFString: Any]
        let image = try XCTUnwrap(CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary))
        XCTAssertEqual([image.width, image.height], [40, 60])
        let bitmap = NSBitmapImageRep(cgImage: image)
        let (top, bottom) = (
            try XCTUnwrap(bitmap.colorAt(x: 20, y: 10)?.usingColorSpace(.sRGB)),
            try XCTUnwrap(bitmap.colorAt(x: 20, y: 50)?.usingColorSpace(.sRGB))
        )
        XCTAssertGreaterThan(top.redComponent, 0.9)
        XCTAssertLessThan(top.blueComponent, 0.3)
        XCTAssertGreaterThan(bottom.blueComponent, 0.9)
    }

    func testAPhotoBecomesADocumentNextToIt() throws {
        let photo = folder.appendingPathComponent("IMG_1.heic")
        try makeHeic(photo, orientation: 6)
        let workspace = makeWorkspace()
        add([photo], to: workspace)
        XCTAssertEqual(workspace.desk.offeredTools().flatMap(\.tools).map(\.id), ["merge", "images-to-pdf"])
        workspace.choose("images-to-pdf")
        workspace.start()
        settle { workspace.stage == .results && workspace.files.allSatisfy { $0.state == .ready } }
        let made = try XCTUnwrap(workspace.files.first)
        XCTAssertEqual(made.url.deletingLastPathComponent().path, folder.path, "not among the temporary files")
        XCTAssertTrue(made.name.hasPrefix("IMG_1"), made.name)
        let size = try XCTUnwrap(made.size)
        XCTAssertGreaterThan(size.height, size.width, "still standing")
        XCTAssertEqual(try leftovers(), [])

        // Nothing in the picture says where it was taken, nor how to turn it: the page does.
        let document = try Data(contentsOf: made.url)
        let start = try XCTUnwrap(document.range(of: Data([0xff, 0xd8, 0xff])))
        let jpeg = try XCTUnwrap(CGImageSourceCreateWithData(document[start.lowerBound...] as CFData, nil))
        let kept = try XCTUnwrap(CGImageSourceCopyPropertiesAtIndex(jpeg, 0, nil) as? [CFString: Any])
        XCTAssertNil(kept[kCGImagePropertyGPSDictionary])
        XCTAssertNil(kept[kCGImagePropertyOrientation])
        let (above, below) = try colorsAroundTheMiddle(of: made.url)
        XCTAssertGreaterThan(above.redComponent, 0.9)
        XCTAssertLessThan(above.blueComponent, 0.3)
        XCTAssertGreaterThan(below.blueComponent, 0.9)
    }

    /// Ten points above and below the middle of the first page, drawn without a window.
    private func colorsAroundTheMiddle(of document: URL) throws -> (above: NSColor, below: NSColor) {
        let page = try XCTUnwrap(CGPDFDocument(document as CFURL)?.page(at: 1))
        let box = page.getBoxRect(.cropBox)
        let context = try XCTUnwrap(
            CGContext(
                data: nil, width: Int(box.width), height: Int(box.height), bitsPerComponent: 8, bytesPerRow: 0,
                space: try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB)),
                bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
        context.setFillColor(.white)
        context.fill(CGRect(origin: .zero, size: box.size))
        context.translateBy(x: -box.minX, y: -box.minY)
        context.drawPDFPage(page)
        let bitmap = NSBitmapImageRep(cgImage: try XCTUnwrap(context.makeImage()))
        let color = { (y: Int) in
            try XCTUnwrap(bitmap.colorAt(x: Int(box.width) / 2, y: y)?.usingColorSpace(.sRGB))
        }
        let middle = Int(box.height) / 2
        return (try color(middle - 10), try color(middle + 10))
    }

    func testAPhotoThatCannotBeReadStopsTheStartAndLeavesNothing() throws {
        let (good, bad) = (folder.appendingPathComponent("good.heic"), folder.appendingPathComponent("bad.heic"))
        try makeHeic(good, orientation: 1)
        // Whole enough to be looked at, but without its pixels.
        try makeHeic(bad, orientation: 1)
        let bytes = try Data(contentsOf: bad)
        try bytes.prefix(bytes.count - 60).write(to: bad)
        let workspace = makeWorkspace()
        add([good, bad], to: workspace)
        workspace.choose("images-to-pdf")
        XCTAssertTrue(workspace.desk.canRun(), "\(workspace.files.map(\.caption))")
        workspace.start()
        settle { workspace.stage != .running }
        XCTAssertEqual(workspace.stage, .options)
        let notes = workspace.desk.notes().map(\.message)
        XCTAssertTrue(notes.contains { $0.hasPrefix("bad.heic: ") }, "\(notes)")
        XCTAssertEqual(try leftovers(), [])
    }

    func testAPhotoIsDrawnTheRightWayUp() throws {
        let photo = folder.appendingPathComponent("photo.heic")
        try makeHeic(photo, orientation: 6)
        let workspace = makeWorkspace()
        add([photo], to: workspace)
        let request = PreviewRequest(file: workspace.files[0].id, page: 0, pixels: 256)
        workspace.pictures.want([request])
        settle()
        let image = NSBitmapImageRep(cgImage: try XCTUnwrap(workspace.pictures.image(request)))
        XCTAssertGreaterThan(image.pixelsHigh, image.pixelsWide)
        let top = try XCTUnwrap(image.colorAt(x: image.pixelsWide / 2, y: 4)?.usingColorSpace(.sRGB))
        XCTAssertGreaterThan(top.redComponent, 0.9)
        XCTAssertLessThan(top.blueComponent, 0.3)
    }
}
