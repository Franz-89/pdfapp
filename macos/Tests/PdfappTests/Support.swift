import AppKit
import PdfappCore
import XCTest

@testable import Pdfapp

/// Files, a desk and a window. The worker is the real one, so that what a test sees is what people get, and the
/// bridge carries no false engine into the app. What goes on in the background is done by hand, in `settle`, so a
/// test reads from top to bottom. They need `PDFAPP_WORKER`, the path of the program.
@MainActor
class DeskTestCase: XCTestCase {
    private(set) var folder: URL!
    private(set) var app: DeskApp!
    private var opened: [Weak] = []

    private struct Weak { weak var workspace: Workspace? }

    override func setUp() async throws {
        guard let worker = ProcessInfo.processInfo.environment["PDFAPP_WORKER"] else {
            throw XCTSkip("PDFAPP_WORKER is not set")
        }
        folder = try temporaryFolder()
        let settings = folder.appendingPathComponent("habits/settings.json").path
        app = .byHand(worker: worker, settings: settings, language: Texts.language, photos: SystemPhotos())
    }

    override func tearDown() async throws { app = nil }

    /// The same, with the threads of the real app.
    func withThreads() throws {
        let worker = try XCTUnwrap(ProcessInfo.processInfo.environment["PDFAPP_WORKER"])
        let settings = folder.appendingPathComponent("habits/settings.json").path
        app = DeskApp(worker: worker, settings: settings, language: Texts.language, photos: SystemPhotos())
    }

    func makeWorkspace() -> Workspace {
        let workspace = Workspace(app: app)
        opened.append(Weak(workspace: workspace))
        return workspace
    }

    func makeWindow() -> MainWindowController {
        let controller = MainWindowController(workspace: makeWorkspace())
        controller.window?.layoutIfNeeded()
        return controller
    }

    /// Does all that waits in the background.
    func settle() {
        repeat { opened.forEach { $0.workspace?.takeIn() } } while app.work(milliseconds: 30)
        opened.forEach { $0.workspace?.takeIn() }
    }

    /// The jobs go on by themselves, in the worker.
    func settle(line: UInt = #line, until isDone: () -> Bool) {
        let limit = Date().addingTimeInterval(30)
        settle()
        while !isDone(), Date() < limit {
            RunLoop.main.run(until: Date().addingTimeInterval(0.005))
            settle()
        }
        XCTAssertTrue(isDone(), "it takes too long", line: line)
    }

    func add(_ urls: [URL], to workspace: Workspace, at position: Int? = nil) {
        workspace.add(urls, at: position)
        settle()
    }

    /// White pages as large as a sheet of paper.
    @discardableResult
    func pdf(_ name: String, pages: Int = 1, password: String? = nil) throws -> URL {
        let url = folder.appendingPathComponent(name)
        var box = CGRect(x: 0, y: 0, width: 595, height: 842)
        var info: [CFString: Any] = [:]
        if let password {
            info[kCGPDFContextUserPassword] = password
            info[kCGPDFContextOwnerPassword] = password
        }
        let context = try XCTUnwrap(CGContext(url as CFURL, mediaBox: &box, info as CFDictionary))
        for _ in 0..<pages {
            context.beginPDFPage(nil)
            context.endPDFPage()
        }
        context.closePDF()
        return url
    }

    func pdfs(_ names: String...) throws -> [URL] { try names.map { try pdf($0) } }

    func descendants<T: NSView>(_ view: NSView?, of type: T.Type) -> [T] {
        guard let view else { return [] }
        return view.subviews.flatMap { [$0 as? T].compactMap { $0 } + descendants($0, of: type) }
    }
}

extension Workspace {
    var stage: Stage { desk.stage() }
    var files: [DeskFile] { desk.files }
    var names: [String] { files.map(\.name) }
    func choose(_ tool: String) { act { $0.choose(tool: tool) } }
    func start() { act { $0.start() } }
    func goBack() { act { $0.goBack() } }
    /// As typed in the field of the option.
    func type(_ key: String, _ typed: String) { act { $0.typeOption(key: key, typed: typed) } }
    func choose(_ value: String, for key: String) { act { $0.chooseOption(key: key, value: value) } }
    func typed(_ key: String) -> String? {
        switch desk.options().first(where: { $0.key == key })?.control {
        case .pages(let typed), .text(let typed), .password(let typed), .number(_, _, let typed): typed
        case .choice(_, let chosen): chosen
        case .flag(let isOn): String(isOn)
        case nil: nil
        }
    }
}

extension XCTestCase {
    func temporaryFolder() throws -> URL {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        // The temporary folder is behind a link: the engine answers with the real path.
        return folder.resolvingSymlinksInPath()
    }

    func tool(_ id: String) throws -> DeskTool { try XCTUnwrap(Catalogue.tools.first { $0.id == id }) }
}
