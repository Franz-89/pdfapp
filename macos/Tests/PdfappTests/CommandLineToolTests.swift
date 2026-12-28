import PdfappCore
import XCTest

@testable import Pdfapp

/// With a temporary folder in the place of /usr/local/bin.
final class CommandLineToolTests: XCTestCase {
    private var root: URL!
    private let files = FileManager.default

    override func setUpWithError() throws {
        root = files.temporaryDirectory.appendingPathComponent("cli-\(UUID().uuidString)")
        try files.createDirectory(at: root, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try? files.setAttributes([.posixPermissions: 0o755], ofItemAtPath: bin.path)
        try files.removeItem(at: root)
    }

    private var bin: URL { root.appendingPathComponent("bin") }

    /// An app with its program, in the folder of the test.
    private func tool(in folder: String = "Some Apps") throws -> CommandLineTool {
        let app = root.appendingPathComponent("\(folder)/tool.app")
        let program = app.appendingPathComponent("Contents/Helpers/tool")
        try files.createDirectory(at: program.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data("program".utf8).write(to: program)
        return CommandLineTool(app: app, program: program, link: bin.appendingPathComponent("tool"))
    }

    private func target(of link: URL) throws -> String { try files.destinationOfSymbolicLink(atPath: link.path) }

    func testItIsInstalledOnceAndRemoved() throws {
        let tool = try tool()
        XCTAssertEqual(tool.state, .absent)
        try tool.install()
        XCTAssertEqual(tool.state, .installed)
        XCTAssertEqual(try target(of: tool.link), tool.program.path)
        try tool.install()
        XCTAssertEqual(tool.state, .installed)
        try tool.remove()
        XCTAssertEqual(tool.state, .absent)
        XCTAssertTrue(files.fileExists(atPath: tool.program.path))
    }

    func testWhatIsNotOursIsLeftAsItIs() throws {
        let tool = try tool()
        try files.createDirectory(at: bin, withIntermediateDirectories: true)

        try Data("theirs".utf8).write(to: tool.link)
        XCTAssertEqual(tool.state, .taken(.file))
        XCTAssertThrowsError(try tool.install())
        XCTAssertThrowsError(try tool.remove())
        XCTAssertEqual(try String(contentsOf: tool.link, encoding: .utf8), "theirs")

        // A link to a program that is there, and one to a program that is gone.
        for other in [tool.program.path + "-other", "/nowhere/else/tool"] {
            try files.removeItem(at: tool.link)
            if other.hasPrefix(root.path) { try Data().write(to: URL(fileURLWithPath: other)) }
            try files.createSymbolicLink(atPath: tool.link.path, withDestinationPath: other)
            XCTAssertEqual(tool.state, .taken(.link(other)))
            XCTAssertThrowsError(try tool.install())
            XCTAssertThrowsError(try tool.remove())
            XCTAssertEqual(try target(of: tool.link), other)
        }

        try files.removeItem(at: tool.link)
        try files.createDirectory(at: tool.link, withIntermediateDirectories: true)
        XCTAssertEqual(tool.state, .taken(.folder))
        XCTAssertThrowsError(try tool.install())
    }

    func testAnotherCopyOfTheAppIsReplacedOnlyWhenItIsGone() throws {
        let old = try tool(in: "Old")
        try old.install()
        let new = try tool(in: "New")
        XCTAssertEqual(new.state, .taken(.link(old.program.path)))
        try files.removeItem(at: old.app)
        XCTAssertEqual(new.state, .stale)
        XCTAssertTrue(new.installCommand.hasPrefix("sudo ln -sfh "), new.installCommand)
        try new.install()
        XCTAssertEqual(new.state, .installed)
    }

    func testAnAppThatCannotBeLookedAtIsNotTakenForGone() throws {
        let theirs = try tool(in: "Theirs")
        try theirs.install()
        let folder = theirs.app.deletingLastPathComponent().path
        try files.setAttributes([.posixPermissions: 0o000], ofItemAtPath: folder)
        defer { try? files.setAttributes([.posixPermissions: 0o755], ofItemAtPath: folder) }
        let mine = try tool(in: "Mine")
        XCTAssertEqual(mine.state, .taken(.link(theirs.program.path)))
        XCTAssertThrowsError(try mine.install())
        XCTAssertEqual(try target(of: mine.link), theirs.program.path)
    }

    func testAFolderThatCannotBeWrittenGivesTheCommand() throws {
        let tool = try tool()
        try files.createDirectory(at: bin, withIntermediateDirectories: true)
        try files.setAttributes([.posixPermissions: 0o555], ofItemAtPath: bin.path)
        XCTAssertThrowsError(try tool.install())
        XCTAssertEqual(tool.state, .absent)
        XCTAssertEqual(tool.installCommand, "sudo ln -s '\(tool.program.path)' \(tool.link.path)")
        XCTAssertEqual(tool.removeCommand, "sudo rm \(tool.link.path)")
    }

    func testAMissingFolderIsMadeAlsoByTheCommand() throws {
        let tool = try tool(in: "Franz's apps")
        XCTAssertTrue(tool.installCommand.hasPrefix("sudo mkdir -p \(bin.path) && sudo ln -s "), tool.installCommand)
        XCTAssertTrue(tool.installCommand.contains("Franz'\\''s apps"), tool.installCommand)
    }

    func testAnAppThatDoesNotStayPutIsNotLinked() throws {
        var tool = try tool()
        for place in ["/Volumes/tool/tool.app", "/private/var/folders/x/AppTranslocation/1/d/tool.app"] {
            tool.app = URL(fileURLWithPath: place)
            XCTAssertEqual(tool.state, .temporary)
            XCTAssertThrowsError(try tool.install())
        }
        XCTAssertFalse(files.fileExists(atPath: tool.link.path))
    }

    /// The program of the built app, through a link from elsewhere, finds the worker and PDFium of the app.
    func testTheBuiltProgramWorksThroughALink() throws {
        guard let worker = ProcessInfo.processInfo.environment["PDFAPP_WORKER"] else {
            throw XCTSkip("PDFAPP_WORKER does not name the worker of a built app")
        }
        let app = URL(fileURLWithPath: worker).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent()
        let program = app.appendingPathComponent("Contents/Helpers/\(appName())")
        guard files.isExecutableFile(atPath: program.path) else { throw XCTSkip("not the worker of a built app") }
        let tool = CommandLineTool(app: app, program: program, link: bin.appendingPathComponent(appName()))
        try tool.install()

        try Data(onePagePdf.utf8).write(to: root.appendingPathComponent("a page.pdf"))
        let process = Process()
        process.executableURL = tool.link
        // Drawing a page needs PDFium.
        process.arguments = ["pdf-to-images", "a page.pdf"]
        process.currentDirectoryURL = root
        var environment = ProcessInfo.processInfo.environment
        environment["PDFAPP_WORKER"] = nil
        environment["PDFAPP_PDFIUM_DIR"] = nil
        process.environment = environment
        process.standardOutput = Pipe()
        let errors = Pipe()
        process.standardError = errors
        try process.run()
        process.waitUntilExit()
        let said = String(decoding: errors.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        XCTAssertEqual(process.terminationStatus, 0, said)
        let made = try files.contentsOfDirectory(atPath: root.path).filter { $0.hasSuffix(".jpg") }
        XCTAssertEqual(made.count, 1, said)
    }
}

/// Without a table of references: the engine rebuilds it, and says nothing of it for so little.
private let onePagePdf = """
    %PDF-1.7
    1 0 obj <</Type/Catalog/Pages 2 0 R>> endobj
    2 0 obj <</Type/Pages/Count 1/Kids[3 0 R]>> endobj
    3 0 obj <</Type/Page/Parent 2 0 R/MediaBox[0 0 200 300]>> endobj
    trailer <</Size 4/Root 1 0 R>>
    %%EOF
    """
