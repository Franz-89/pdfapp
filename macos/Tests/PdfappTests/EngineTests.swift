import AppKit
import PdfappCore
import UniformTypeIdentifiers
import XCTest

@testable import Pdfapp

/// From the files to the results, with the threads of the real app. For the tools that work on single pages what is seen in the grid is what is in the file.
/// Every page has a colour and a size of its own, so it can be recognised wherever it ends up.
@MainActor
final class PagesEngineTests: DeskTestCase {
    private var workspace: Workspace!

    override func setUp() async throws {
        try await super.setUp()
        try withThreads()
        workspace = makeWorkspace()
    }

    override func tearDown() async throws {
        workspace = nil
        try await super.tearDown()
    }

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

    /// What is really on the pages of a file: drawn by macOS, which knows nothing of our engine.
    private func read(_ url: URL, password: String? = nil) throws -> [Sheet] {
        let document = try XCTUnwrap(CGPDFDocument(url as CFURL))
        if document.isEncrypted {
            let isOpen = password.map { document.unlockWithPassword($0) } ?? false
            XCTAssertTrue(isOpen, "\(url.lastPathComponent) needs its password")
        }
        return try (1...document.numberOfPages).map { number in
            let page = try XCTUnwrap(document.page(at: number))
            let box = page.getBoxRect(.cropBox)
            var pixel = [UInt8](repeating: 0, count: 4)
            let context = try XCTUnwrap(
                CGContext(
                    data: &pixel, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
                    space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
            context.translateBy(x: -box.midX, y: -box.midY)
            context.drawPDFPage(page)
            let color = pixel[0..<3].map { Int((Double($0) / 51).rounded()) }
            let sheet = Sheet(width: Int(box.width.rounded()), height: Int(box.height.rounded()), color: color)
            return sheet.turned(Int(page.rotationAngle))
        }
    }

    /// What the grid shows, page by page. `sources` are by the first letter of the file.
    private func shown(_ sources: [Character: [Sheet]]) throws -> [Sheet] {
        try workspace.desk.pageTiles().indices.map { index in
            let page = try XCTUnwrap(workspace.desk.page(index: UInt32(index)))
            let file = try XCTUnwrap(workspace.desk.file(id: page.tile.file)?.name.first)
            return try XCTUnwrap(sources[file])[Int(page.tile.page)].turned(Int(page.angle))
        }
    }

    private func wait(_ seconds: TimeInterval = 30, line: UInt = #line, until isDone: () -> Bool) {
        let limit = Date().addingTimeInterval(seconds)
        while !isDone(), Date() < limit { RunLoop.main.run(until: Date().addingTimeInterval(0.01)) }
        XCTAssertTrue(isDone(), "it takes too long", line: line)
    }

    private func open(_ id: String, _ urls: [URL], passwords: [String: String] = [:]) throws {
        workspace.add(urls)
        wait { workspace.files.count == urls.count && !workspace.files.contains { $0.state == .checking } }
        for file in workspace.files where file.state == .locked {
            workspace.act { $0.unlock(file: file.id, password: passwords[file.name] ?? "") }
            wait { workspace.desk.file(id: file.id)?.state == .ready }
        }
        workspace.choose(id)
    }

    private func results(line: UInt = #line) throws -> [URL] {
        wait(line: line) { workspace.desk.canRun() }
        workspace.start()
        wait(line: line) { workspace.stage == .results }
        let summary = try XCTUnwrap(workspace.desk.summary())
        XCTAssertEqual(summary.problems, [], line: line)
        return summary.created.map { URL(fileURLWithPath: $0) }
    }

    private func ids(_ positions: Int...) -> [UInt32] {
        let tiles = workspace.desk.pageTiles()
        return positions.map { tiles[$0].id }
    }

    private func turn(_ command: PageCommand, _ ids: [UInt32]) {
        _ = workspace.act { $0.doWithPages(command: command, ids: ids) }
    }

    private func move(_ ids: [UInt32], to position: UInt32) {
        _ = workspace.act { $0.movePages(ids: ids, position: position) }
    }

    /// Why the job could not start.
    private var failure: String? { workspace.desk.notes().first { $0.kind == .notStarted }?.message }

    func testRotatingFromTheWindowToTheFile() throws {
        let open = try makePdf("è open.pdf", seed: 1, pages: 3)
        let locked = try makePdf("locked.pdf", seed: 2, pages: 1, password: "sesame")
        let originals = try [open, locked].map { try Data(contentsOf: $0) }
        workspace.add([open, locked])
        wait { workspace.files.map(\.state) == [.ready, .locked] }
        workspace.act { $0.unlock(file: $0.shown()[1], password: "sesame") }
        wait { workspace.files.map(\.state) == [.ready, .ready] }
        workspace.choose("rotate")
        let made = try results()
        XCTAssertEqual(try read(made[0]), sheets(1, 3).map { $0.turned(90) })
        XCTAssertEqual(try read(made[1], password: "sesame"), sheets(2, 1).map { $0.turned(90) })
        wait { workspace.files.allSatisfy { $0.state == .ready } }
        XCTAssertEqual(try [open, locked].map { try Data(contentsOf: $0) }, originals)
    }

    func testAFileThatIsNotAPdfHasAMessage() throws {
        let url = folder.appendingPathComponent("fake.pdf")
        try Data("hello".utf8).write(to: url)
        workspace.add([url])
        wait { workspace.files.first?.state == .failed }
        XCTAssertEqual(workspace.files[0].caption, text("error.not-a-pdf"))
    }

    func testOrganizeWritesThePagesOfTheGrid() throws {
        let a = try makePdf("a.pdf", seed: 1, pages: 9)
        let secret = try makePdf("secret.pdf", seed: 2, pages: 3, password: "sesame")
        let b = try makePdf("b.pdf", seed: 3, pages: 4)
        let photo = try makeImage("photo.heic", color: [4, 5, 0], type: .heic)
        let originals = try [a, secret, b, photo].map { try Data(contentsOf: $0) }
        try open("organize", [a, secret], passwords: ["secret.pdf": "sesame"])
        move(ids(0, 5, 10), to: 7)
        turn(.rotateRight, ids(1, 3))
        turn(.rotateRight, ids(3, 4))
        turn(.rotateRight, ids(3, 4))
        turn(.duplicate, ids(2, 8))
        turn(.delete, ids(0, 6))
        workspace.add([b, photo], at: 3)
        wait { workspace.desk.pageTiles().count == 17 }
        turn(.rotateLeft, ids(4))
        workspace.undo.undo()
        workspace.undo.redo()

        let paper = Sheet(width: 842, height: 595, color: [4, 5, 0])
        let expected = try shown(["a": sheets(1, 9), "s": sheets(2, 3), "b": sheets(3, 4), "p": [paper]])
        XCTAssertEqual(expected.count, 17)
        let made = try results()
        XCTAssertEqual(made.map(\.lastPathComponent).count, 1)
        // The protection is that of the first file.
        XCTAssertEqual(try read(made[0], password: "sesame"), expected)
        XCTAssertEqual(try [a, secret, b, photo].map { try Data(contentsOf: $0) }, originals)
    }

    /// Another program saves a different document with the same name while the pages are being arranged.
    func testAFileReplacedMeanwhileIsNotUsedUnseen() throws {
        let a = try makePdf("a.pdf", seed: 1, pages: 4)
        try open("organize", [a])
        move(ids(3), to: 0)
        let set = workspace.desk.pageGrid()?.set

        try FileManager.default.removeItem(at: a)
        try makePdf("a.pdf", seed: 3, pages: 4)
        workspace.start()
        wait { workspace.stage == .options && failure != nil }
        XCTAssertEqual(failure, text("app.changed.one", "a.pdf"))
        XCTAssertEqual(workspace.desk.pageGrid()?.set, set, "with the same number of pages the changes stay")
        XCTAssertFalse(FileManager.default.fileExists(atPath: folder.appendingPathComponent("a-organized.pdf").path))

        // Having seen it, starting again uses what is there now.
        let made = try results()
        let all = sheets(3, 4)
        XCTAssertEqual(try read(made[0]), [all[3], all[0], all[1], all[2]])
    }

    func testAFileReplacedWithOneOfAnotherLengthStartsOver() throws {
        let a = try makePdf("a.pdf", seed: 1, pages: 4)
        try open("organize", [a])
        turn(.delete, ids(0))
        try makePdf("a.pdf", seed: 3, pages: 2)
        workspace.start()
        wait { workspace.stage == .options && failure != nil }
        XCTAssertTrue(failure?.contains(text("app.changed.pages")) ?? false)
        XCTAssertEqual(workspace.desk.pageTiles().count, 2)
        XCTAssertFalse(workspace.desk.canRun(), "nothing has been done to the new one")
    }

    func testEveryToolNoticesAFileThatChanged() throws {
        for tool in Catalogue.tools where !["organize", "images-to-pdf"].contains(tool.id) {
            workspace = makeWorkspace()
            let a = try makePdf("\(tool.id) a.pdf", seed: 1, pages: 3)
            let b = try makePdf("\(tool.id) b.pdf", seed: 2, pages: 3)
            try open(tool.id, [a, b])
            if tool.id == "extract" { workspace.type("pages", "1") }
            if tool.id == "split" { workspace.type("ranges", "1") }
            if tool.id == "protect" { workspace.type("new-password", "x") }
            wait { workspace.desk.canRun() }
            // The same length and size, and the same file: only the date says it.
            let later = Date().addingTimeInterval(5)
            try FileManager.default.setAttributes([.modificationDate: later], ofItemAtPath: b.path)
            workspace.start()
            wait { workspace.stage == .options && failure != nil }
            XCTAssertEqual(failure, text("app.changed.one", b.lastPathComponent), tool.id)
        }
    }

    func testExtractTakesThePagesSelected() throws {
        let a = try makePdf("a.pdf", seed: 1, pages: 8, password: "sesame")
        try open("extract", [a], passwords: ["a.pdf": "sesame"])
        workspace.act { $0.choosePages(chosen: [1, 2, 3, 6], isSweep: false) }
        let made = try results()
        XCTAssertEqual(made.count, 1)
        let all = sheets(1, 8)
        XCTAssertEqual(try read(made[0], password: "sesame"), [all[1], all[2], all[3], all[6]])
        XCTAssertEqual(CGPDFDocument(made[0] as CFURL)?.isUnlocked, false, "the result keeps the password")
    }

    func testSplitMakesTheFilesShown() throws {
        let a = try makePdf("a.pdf", seed: 1, pages: 10)
        try open("split", [a])
        for page: UInt32 in [3, 7] { workspace.act { _ = $0.toggleCut(page: page) } }
        let shown = (0..<10).map { workspace.desk.page(index: $0)?.tint.map(Int.init) }
        let made = try results()
        XCTAssertEqual(made.count, 3)
        for (part, url) in made.enumerated() {
            let expected = zip(sheets(1, 10), shown).filter { $0.1 == part }.map(\.0)
            XCTAssertEqual(try read(url), expected, "file \(part + 1)")
        }

        // Every four pages, in the same document.
        workspace.goBack()
        workspace.choose("every", for: "mode")
        workspace.type("every", "4")
        let more = try results()
        XCTAssertEqual(try more.map { try read($0).count }, [4, 4, 2])
    }

    func testMergePutsImagesAndProtectedFilesInOrder() throws {
        let a = try makePdf("a.pdf", seed: 1, pages: 3)
        let secret = try makePdf("secret.pdf", seed: 2, pages: 2, password: "sesame")
        let png = try makeImage("drawing.png", color: [5, 0, 5], type: .png)
        let photo = try makeImage("photo.heic", color: [4, 5, 0], type: .heic)
        try open("merge", [a, png, secret, photo], passwords: ["secret.pdf": "sesame"])
        XCTAssertEqual(workspace.desk.notes().map(\.kind), [.passwordLost])
        workspace.act { $0.moveTo(ids: [$0.shown()[3]], position: 0) }
        let made = try results()
        XCTAssertEqual(made.map { $0.deletingLastPathComponent().path }, [folder.path])
        let expected = [Sheet(width: 842, height: 595, color: [4, 5, 0])] + sheets(1, 3)
            + [Sheet(width: 842, height: 595, color: [5, 0, 5])] + sheets(2, 2)
        XCTAssertEqual(try read(made[0]), expected)
        XCTAssertEqual(workspace.desk.summary()?.notes.map(\.message), [text("notice.password-removed")])
    }
}

/// Many files at once must not keep the window busy.
@MainActor
final class ManyFilesTests: DeskTestCase {
    func testThreeThousandFilesAreQuick() throws {
        try withThreads()
        let controller = makeWindow()
        let workspace = controller.workspace
        let one = try Data(contentsOf: try pdf("one.pdf"))
        let urls = try (1...3000).map { number in
            let url = folder.appendingPathComponent("\(number).pdf")
            try one.write(to: url)
            return url
        }
        /// The longest work in one turn, when the window does not answer.
        var longest = 0.0
        /// By the clock: it can also wait without working.
        var slowest = 0.0
        func turn(until isDone: () -> Bool) {
            let limit = Date().addingTimeInterval(60)
            while !isDone(), Date() < limit {
                let (start, clock) = (Self.worked(), Date())
                RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
                longest = max(longest, Self.worked() - start)
                slowest = max(slowest, Date().timeIntervalSince(clock))
            }
            XCTAssertTrue(isDone())
        }
        let start = Date()
        workspace.choose("rotate")
        workspace.add(urls)
        turn { workspace.desk.canRun() }
        controller.start(nil)
        turn { workspace.stage == .results && !workspace.files.contains { $0.state == .checking } }
        XCTAssertEqual(workspace.desk.summary()?.created.count, 3000)
        workspace.act { $0.continueWithResults() }
        for word in ["r", "ro", "rot"] { workspace.act { $0.searchFor(typed: word) } }
        XCTAssertEqual(workspace.desk.shown().count, 3000)
        let (seconds, unit) = (Date().timeIntervalSince(start), try Self.yardstick())
        print("3000 files: \(seconds) s, longest turn \(longest * 1000) ms of work, \(longest / unit) times the yardstick")
        // Here it is less than two.
        XCTAssertLessThan(longest / unit, 12)
        // Far more than on a busy computer.
        XCTAssertLessThan(slowest, 10)
    }
}
