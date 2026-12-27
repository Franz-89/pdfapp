import AppKit
import PdfappCore
import XCTest

@testable import Pdfapp

/// With the real worker: from the files to the results. They need `PDFAPP_WORKER`, the path of the program.
@MainActor
final class EngineTests: XCTestCase {
    private func service() throws -> EngineService {
        guard let worker = ProcessInfo.processInfo.environment["PDFAPP_WORKER"] else {
            throw XCTSkip("PDFAPP_WORKER is not set")
        }
        return EngineService(worker: worker)
    }

    /// Pages of 200 by 300 points, white with a red upper half.
    private func makePdf(_ url: URL, pages: Int, password: String? = nil) throws {
        var box = CGRect(x: 0, y: 0, width: 200, height: 300)
        var info: [CFString: Any] = [:]
        if let password {
            info[kCGPDFContextUserPassword] = password
            info[kCGPDFContextOwnerPassword] = password
        }
        let context = try XCTUnwrap(CGContext(url as CFURL, mediaBox: &box, info as CFDictionary))
        for _ in 0..<pages {
            context.beginPDFPage(nil)
            context.setFillColor(CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1))
            context.fill(CGRect(x: 0, y: 150, width: 200, height: 150))
            context.endPDFPage()
        }
        context.closePDF()
    }

    private func wait(_ seconds: TimeInterval = 20, until isDone: @escaping () -> Bool) {
        let limit = Date().addingTimeInterval(seconds)
        while !isDone(), Date() < limit { RunLoop.main.run(until: Date().addingTimeInterval(0.01)) }
        XCTAssertTrue(isDone(), "it takes too long")
    }

    private func color(_ bitmap: Bitmap, x: Int, y: Int) -> [UInt8] {
        let start = (y * Int(bitmap.width) + x) * 4
        return Array(bitmap.rgba[start..<start + 3])
    }

    func testRotatingFromTheWindowModelToTheFile() throws {
        let service = try service()
        let folder = try temporaryFolder()
        let (open, locked) = (folder.appendingPathComponent("è open.pdf"), folder.appendingPathComponent("locked.pdf"))
        try makePdf(open, pages: 3)
        try makePdf(locked, pages: 1, password: "sesame")
        let originals = try [open, locked].map { try Data(contentsOf: $0) }

        let workspace = try makeWorkspace(service, executor: QueueExecutor())
        workspace.add([open, locked])
        wait { !workspace.isChecking }
        XCTAssertEqual(workspace.files.map(\.pageCount), [3, nil])
        XCTAssertEqual(workspace.lockedFiles.count, 1)
        var isUnlocked = false
        workspace.unlock(workspace.files[1], with: "sesame") { isUnlocked = $0 }
        wait { isUnlocked }

        workspace.choose(try tool("rotate"))
        workspace.start()
        wait { workspace.stage == .results }
        XCTAssertEqual(workspace.summary?.created.count, 2)
        XCTAssertEqual(workspace.summary?.problems, [])
        wait { workspace.results.allSatisfy { $0.state != .checking } }

        for (result, pages) in zip(workspace.results, [3, 1]) {
            let document = try XCTUnwrap(result.document, "\(result.state)")
            XCTAssertEqual(document.pages.count, pages)
            XCTAssertEqual(document.pages[0], PageSize(width: 300, height: 200))
            let image = try service.render(result.source, page: 0, maxPixels: 300)
            XCTAssertEqual(color(image, x: 280, y: 100), [255, 0, 0], "the top has gone to the right")
            XCTAssertEqual(color(image, x: 20, y: 100), [255, 255, 255])
        }
        XCTAssertEqual(workspace.results[1].document?.encrypted, true)
        XCTAssertEqual(try [open, locked].map { try Data(contentsOf: $0) }, originals)
    }

    func testAThumbnailIsThePageTheRightWayUp() throws {
        let service = try service()
        let url = try temporaryFolder().appendingPathComponent("a.pdf")
        try makePdf(url, pages: 1)
        let item = DocumentItem(url: url)
        var image: NSImage?
        let thumbnails = Thumbnails(service: service, executor: QueueExecutor())
        _ = thumbnails.image(of: item, length: 200) { image = $0 }
        wait { image != nil }
        let bitmap = try XCTUnwrap(image?.representations.first.flatMap { _ in
            image?.tiffRepresentation.flatMap(NSBitmapImageRep.init(data:))
        })
        XCTAssertEqual(bitmap.pixelsHigh, 256)
        let top = try XCTUnwrap(bitmap.colorAt(x: 80, y: 20)?.usingColorSpace(.sRGB))
        XCTAssertGreaterThan(top.redComponent, 0.9)
        XCTAssertLessThan(top.greenComponent, 0.2)

        // The second time it is already there.
        image = nil
        XCTAssertNil(thumbnails.image(of: item, length: 200) { image = $0 })
        XCTAssertNotNil(image)
    }

    func testAFileThatIsNotAPdfHasAMessage() throws {
        let service = try service()
        let url = try temporaryFolder().appendingPathComponent("fake.pdf")
        try Data("hello".utf8).write(to: url)
        XCTAssertThrowsError(try service.inspect(SourceFile(path: url.path, password: nil))) { error in
            XCTAssertEqual(error.failure.code, "not-a-pdf")
            XCTAssertFalse(error.failure.message.isEmpty)
        }
    }
}

/// Many files at once must not keep the window busy.
@MainActor
final class ManyFilesTests: XCTestCase {
    func testThreeThousandFilesAreQuick() throws {
        let service = FakeService()
        let workspace = try makeWorkspace(service, executor: QueueExecutor())
        let controller = MainWindowController(
            workspace: workspace, thumbnails: Thumbnails(service: service, executor: QueueExecutor()))
        controller.window?.layoutIfNeeded()
        let urls = (1...3000).map { URL(fileURLWithPath: "/files/\($0).pdf") }
        let start = Date()
        workspace.choose(try tool("rotate"))
        workspace.add(urls)
        while workspace.isChecking { RunLoop.main.run(until: Date().addingTimeInterval(0.01)) }
        controller.start(nil)
        while service.listener == nil { RunLoop.main.run(until: Date().addingTimeInterval(0.01)) }
        for url in urls { service.listener?.fileDone(outcome: outcome(url.path, [url.path + ".pdf"])) }
        service.listener?.finished(cancelled: false)
        while workspace.stage != .results || workspace.results.contains(where: { $0.state == .checking }) {
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
        }
        workspace.continueWithResults()
        for word in ["r", "ro", "rot"] { workspace.search = word }
        XCTAssertEqual(workspace.files.count, 3000)
        let seconds = Date().timeIntervalSince(start)
        print("3000 files: \(seconds) s")
        // Far more than the fraction of a second it takes, so that a busy computer does not fail.
        XCTAssertLessThan(seconds, 10)
    }
}
