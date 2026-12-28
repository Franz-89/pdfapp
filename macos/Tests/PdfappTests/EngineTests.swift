import AppKit
import PdfappCore
import UniformTypeIdentifiers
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
        var image: CGImage?
        let thumbnails = Thumbnails(service: service, executor: QueueExecutor())
        _ = thumbnails.image(of: item, length: 200) { image = $0 }
        wait { image != nil }
        let bitmap = NSBitmapImageRep(cgImage: try XCTUnwrap(image))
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

/// The tools that work on single pages, with the real worker: what is seen in the grid is what is in the file.
/// Every page has a colour and a size of its own, so it can be recognised wherever it ends up.
@MainActor
final class PagesEngineTests: XCTestCase {
    private var service: EngineService!
    private var folder: URL!
    private var workspace: Workspace!

    override func setUp() async throws {
        guard let worker = ProcessInfo.processInfo.environment["PDFAPP_WORKER"] else {
            throw XCTSkip("PDFAPP_WORKER is not set")
        }
        service = EngineService(worker: worker)
        folder = try temporaryFolder()
        workspace = try makeWorkspace(service, executor: QueueExecutor())
    }

    /// The test would keep the window, and with it the temporary folders of the photos.
    override func tearDown() async throws { workspace = nil }

    private struct Sheet: Equatable, CustomStringConvertible {
        var width: Int
        var height: Int
        /// In steps of 51, from 0 to 5: a compressed image does not give back the exact colour.
        var color: [Int]
        var description: String { "\(width)x\(height) \(color)" }

        func turned(_ angle: Int) -> Sheet {
            angle % 180 == 0 ? self : Sheet(width: height, height: width, color: color)
        }
    }

    private static let sizes = [(200, 300), (300, 200), (150, 400), (320, 180)]

    /// The pages of a file made by `makePdf`.
    private func sheets(_ seed: Int, _ count: Int) -> [Sheet] {
        (0..<count).map { page in
            let (width, height) = Self.sizes[(page + seed) % Self.sizes.count]
            return Sheet(width: width, height: height, color: [seed, page % 6, 5 - page / 6])
        }
    }

    @discardableResult
    private func makePdf(_ name: String, seed: Int, pages: Int, password: String? = nil) throws -> URL {
        let url = folder.appendingPathComponent(name)
        var box = CGRect(x: 0, y: 0, width: 200, height: 300)
        var info: [CFString: Any] = [:]
        if let password {
            info[kCGPDFContextUserPassword] = password
            info[kCGPDFContextOwnerPassword] = password
        }
        let context = try XCTUnwrap(CGContext(url as CFURL, mediaBox: &box, info as CFDictionary))
        for sheet in sheets(seed, pages) {
            var box = CGRect(x: 0, y: 0, width: sheet.width, height: sheet.height)
            let data = Data(bytes: &box, count: MemoryLayout<CGRect>.size)
            context.beginPDFPage([kCGPDFContextMediaBox: data] as CFDictionary)
            let parts = sheet.color.map { CGFloat($0) / 5 }
            context.setFillColor(CGColor(srgbRed: parts[0], green: parts[1], blue: parts[2], alpha: 1))
            context.fill(box)
            context.endPDFPage()
        }
        context.closePDF()
        return url
    }

    private func makeImage(_ name: String, color: [Int], type: UTType) throws -> URL {
        let url = folder.appendingPathComponent(name)
        let context = try XCTUnwrap(
            CGContext(
                data: nil, width: 300, height: 200, bitsPerComponent: 8, bytesPerRow: 0,
                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
        let parts = color.map { CGFloat($0) / 5 }
        context.setFillColor(CGColor(srgbRed: parts[0], green: parts[1], blue: parts[2], alpha: 1))
        context.fill(CGRect(x: 0, y: 0, width: 300, height: 200))
        let destination = try XCTUnwrap(
            CGImageDestinationCreateWithURL(url as CFURL, type.identifier as CFString, 1, nil))
        CGImageDestinationAddImage(destination, try XCTUnwrap(context.makeImage()), nil)
        guard CGImageDestinationFinalize(destination) else { throw XCTSkip("this computer cannot write \(type)") }
        return url
    }

    /// What is really on the pages of a file: drawn, not read from its structure.
    private func read(_ url: URL, password: String? = nil) throws -> [Sheet] {
        let file = SourceFile(path: url.path, password: password)
        return try service.inspect(file).pages.enumerated().map { index, size in
            let image = try service.render(file, page: UInt32(index), maxPixels: 64)
            let middle = (Int(image.height) / 2 * Int(image.width) + Int(image.width) / 2) * 4
            let color = image.rgba[middle..<middle + 3].map { Int((Double($0) / 51).rounded()) }
            return Sheet(width: Int(size.width.rounded()), height: Int(size.height.rounded()), color: color)
        }
    }

    /// What the grid shows, page by page.
    private func shown(_ sources: [[Sheet]]) throws -> [Sheet] {
        try XCTUnwrap(workspace.pageEditor).pages.map { sources[$0.source][$0.page].turned($0.rotation) }
    }

    private func wait(_ seconds: TimeInterval = 30, line: UInt = #line, until isDone: () -> Bool) {
        let limit = Date().addingTimeInterval(seconds)
        while !isDone(), Date() < limit { RunLoop.main.run(until: Date().addingTimeInterval(0.01)) }
        XCTAssertTrue(isDone(), "it takes too long", line: line)
    }

    private func open(_ id: String, _ urls: [URL], passwords: [String: String] = [:]) throws {
        workspace.add(urls)
        wait { !workspace.isChecking }
        for file in workspace.lockedFiles {
            var isOpen = false
            workspace.unlock(file, with: passwords[file.name] ?? "") { isOpen = $0 }
            wait { isOpen }
        }
        workspace.choose(try tool(id))
    }

    private func results(line: UInt = #line) throws -> [URL] {
        XCTAssertTrue(workspace.canRun, workspace.whatIsMissing ?? "", line: line)
        workspace.start()
        wait(line: line) { workspace.stage == .results }
        let summary = try XCTUnwrap(workspace.summary)
        XCTAssertEqual(summary.problems, [], line: line)
        return summary.created
    }

    func testOrganizeWritesThePagesOfTheGrid() throws {
        let a = try makePdf("a.pdf", seed: 1, pages: 9)
        let secret = try makePdf("secret.pdf", seed: 2, pages: 3, password: "sesame")
        let b = try makePdf("b.pdf", seed: 3, pages: 4)
        let photo = try makeImage("photo.heic", color: [4, 5, 0], type: .heic)
        let originals = try [a, secret, b, photo].map { try Data(contentsOf: $0) }
        try open("organize", [a, secret], passwords: ["secret.pdf": "sesame"])
        let editor = try XCTUnwrap(workspace.pageEditor)
        func ids(_ positions: Int...) -> Set<Int> { Set(positions.map { editor.pages[$0].id }) }

        editor.move(ids(0, 5, 10), to: 7)
        editor.rotate(ids(1, 3), by: 90)
        editor.rotate(ids(3, 4), by: 180)
        editor.duplicate(ids(2, 8))
        editor.remove(ids(0, 6))
        workspace.add([b, photo], at: 3)
        wait { !workspace.isInserting }
        editor.rotate(ids(4), by: -90)
        editor.undo.undo()
        editor.undo.redo()

        let paper = Sheet(width: 842, height: 595, color: [4, 5, 0])
        let expected = try shown([sheets(1, 9), sheets(2, 3), sheets(3, 4), [paper]])
        XCTAssertEqual(expected.count, 17)
        let made = try results()
        XCTAssertEqual(made.map(\.lastPathComponent).count, 1)
        // The protection is that of the first file.
        XCTAssertEqual(try read(made[0]), expected)
        XCTAssertEqual(try [a, secret, b, photo].map { try Data(contentsOf: $0) }, originals)
    }

    /// Another program saves a different document with the same name while the pages are being arranged.
    func testAFileReplacedMeanwhileIsNotUsedUnseen() throws {
        let a = try makePdf("a.pdf", seed: 1, pages: 4)
        try open("organize", [a])
        let editor = try XCTUnwrap(workspace.pageEditor)
        editor.move([3], to: 0)
        let before = workspace.files[0].version

        try FileManager.default.removeItem(at: a)
        try makePdf("a.pdf", seed: 3, pages: 4)
        workspace.start()
        wait { workspace.stage == .options && !workspace.isReopening }
        XCTAssertEqual(workspace.startFailure, text("app.changed.one", "a.pdf"))
        XCTAssertGreaterThan(workspace.files[0].version, before, "the pages are drawn again")
        XCTAssertTrue(workspace.pageEditor === editor, "with the same number of pages the changes stay")
        XCTAssertFalse(FileManager.default.fileExists(atPath: folder.appendingPathComponent("a-organized.pdf").path))

        // Having seen it, starting again uses what is there now.
        let made = try results()
        let all = sheets(3, 4)
        XCTAssertEqual(try read(made[0]), [all[3], all[0], all[1], all[2]])
    }

    func testAFileReplacedWithOneOfAnotherLengthStartsOver() throws {
        let a = try makePdf("a.pdf", seed: 1, pages: 4)
        try open("organize", [a])
        workspace.pageEditor?.remove([0])
        try makePdf("a.pdf", seed: 3, pages: 2)
        workspace.start()
        wait { workspace.stage == .options && !workspace.isReopening }
        XCTAssertTrue(workspace.startFailure?.contains(text("app.changed.pages")) ?? false)
        XCTAssertEqual(workspace.pageEditor?.pages.count, 2)
        XCTAssertFalse(workspace.canRun, "nothing has been done to the new one")
    }

    func testEveryToolNoticesAFileThatChanged() throws {
        for tool in Catalogue.tools where tool.acceptsPdf && tool.id != "organize" {
            workspace = try makeWorkspace(service, executor: QueueExecutor())
            let a = try makePdf("\(tool.id) a.pdf", seed: 1, pages: 3)
            let b = try makePdf("\(tool.id) b.pdf", seed: 2, pages: 3)
            try open(tool.id, [a, b])
            if tool.id == "extract" { workspace.form?.set("pages", .text(text: "1")) }
            if tool.id == "split" { workspace.form?.set("ranges", .text(text: "1")) }
            if tool.id == "protect" { workspace.form?.set("new-password", .password(password: "x")) }
            XCTAssertTrue(workspace.canRun, tool.id)
            // The same length and size, and the same file: only the date says it.
            let later = Date().addingTimeInterval(5)
            try FileManager.default.setAttributes([.modificationDate: later], ofItemAtPath: b.path)
            workspace.start()
            wait { workspace.stage == .options && !workspace.isReopening }
            XCTAssertEqual(workspace.startFailure, text("app.changed.one", b.lastPathComponent), tool.id)
        }
    }

    func testExtractTakesThePagesSelected() throws {
        let a = try makePdf("a.pdf", seed: 1, pages: 8, password: "sesame")
        try open("extract", [a], passwords: ["a.pdf": "sesame"])
        try XCTUnwrap(workspace.pageChooser).choose([1, 2, 3, 6])
        let made = try results()
        XCTAssertEqual(made.count, 1)
        let all = sheets(1, 8)
        XCTAssertEqual(try read(made[0], password: "sesame"), [all[1], all[2], all[3], all[6]])
        XCTAssertThrowsError(try read(made[0]), "the result keeps the password")
    }

    func testSplitMakesTheFilesShown() throws {
        let a = try makePdf("a.pdf", seed: 1, pages: 10)
        try open("split", [a])
        let chooser = try XCTUnwrap(workspace.pageChooser)
        chooser.toggleCut(before: 3)
        chooser.toggleCut(before: 7)
        let shown = (0..<10).map { chooser.selection.part(of: $0) }
        let made = try results()
        XCTAssertEqual(made.count, 3)
        for (part, url) in made.enumerated() {
            let expected = zip(sheets(1, 10), shown).filter { $0.1 == part }.map(\.0)
            XCTAssertEqual(try read(url), expected, "file \(part + 1)")
        }

        // Every four pages, in the same document.
        workspace.goBack()
        workspace.form?.set("mode", .text(text: "every"))
        workspace.form?.set("every", .number(number: 4))
        let parts = try XCTUnwrap(workspace.pageChooser).selection.parts
        let more = try results()
        XCTAssertEqual(try more.map { try read($0).count }, parts.map(\.count))
    }

    func testMergePutsImagesAndProtectedFilesInOrder() throws {
        let a = try makePdf("a.pdf", seed: 1, pages: 3)
        let secret = try makePdf("secret.pdf", seed: 2, pages: 2, password: "sesame")
        let png = try makeImage("drawing.png", color: [5, 0, 5], type: .png)
        let photo = try makeImage("photo.heic", color: [4, 5, 0], type: .heic)
        try open("merge", [a, png, secret, photo], passwords: ["secret.pdf": "sesame"])
        XCTAssertEqual(workspace.advice.map(\.kind), [.passwordLost])
        workspace.move([workspace.files[3].id], to: 0)
        let made = try results()
        XCTAssertEqual(made.map { $0.deletingLastPathComponent().path }, [folder.path])
        let expected = [Sheet(width: 842, height: 595, color: [4, 5, 0])] + sheets(1, 3)
            + [Sheet(width: 842, height: 595, color: [5, 0, 5])] + sheets(2, 2)
        XCTAssertEqual(try read(made[0]), expected)
        XCTAssertEqual(workspace.summary?.notes.map(\.message), [text("notice.password-removed")])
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
