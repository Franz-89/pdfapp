import AppKit
import ImageIO
import PdfappCore
import UniformTypeIdentifiers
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

    /// The windows of the tests are real, and nobody sees them.
    override class func setUp() {
        super.setUp()
        MainActor.assumeIsolated {
            Unseen.prepareIfNeeded()
            // `NSApp` is nothing until somebody asks for the app, and a test can be the first, or the only one.
            _ = NSApplication.shared
        }
    }

    override func setUp() async throws {
        guard let worker = ProcessInfo.processInfo.environment["PDFAPP_WORKER"] else {
            throw XCTSkip("PDFAPP_WORKER is not set")
        }
        folder = try temporaryFolder()
        let settings = folder.appendingPathComponent("habits/settings.json").path
        app = .byHand(worker: worker, settings: settings, language: Texts.language, photos: SystemPhotos())
    }

    override func tearDown() async throws {
        app = nil
        if Unseen.isOn { XCTAssertEqual(Self.inSight(), [], "whoever is working on this computer sees it") }
    }

    static func inSight() -> [String] { Unseen.inSight() }

    /// The app from here on speaks this language. Put back the one before.
    func useLanguage(_ language: Language) throws {
        let worker = try XCTUnwrap(ProcessInfo.processInfo.environment["PDFAPP_WORKER"])
        let settings = folder.appendingPathComponent("habits/settings.json").path
        app = .byHand(worker: worker, settings: settings, language: language, photos: SystemPhotos())
    }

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

    /// One that the app made, for `settle` to know it.
    func follow(_ workspace: Workspace) { opened.append(Weak(workspace: workspace)) }

    func makeWindow() -> MainWindowController {
        let controller = MainWindowController(workspace: makeWorkspace())
        controller.window?.layoutIfNeeded()
        return controller
    }

    /// The seconds that the processor has worked for this thread. A computer that is busy with something else makes a test
    /// late, and does not make this larger.
    static func worked() -> Double { Double(clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)) / 1e9 }

    /// How long a piece of work that is always the same takes here and now, the best of some: the limits of time are so many
    /// of these, because another computer can be some times slower.
    static func yardstick() throws -> Double {
        let numbers = (0..<40_000).map { ["number": $0, "half": Double($0) / 2] as [String: Any] }
        return try (0..<5).map { _ in
            let start = worked()
            let data = try JSONSerialization.data(withJSONObject: numbers)
            _ = try JSONSerialization.jsonObject(with: data)
            return worked() - start
        }.min()!
    }

    /// Does all that waits in the background.
    func settle() {
        // A test that has failed can leave something behind that comes here later.
        guard let app else { return }
        repeat { opened.forEach { $0.workspace?.takeIn() } } while app.work(milliseconds: 30)
        opened.forEach { $0.workspace?.takeIn() }
    }

    /// The jobs go on by themselves, in the worker.
    /// Waits for a state and never for a time: another computer can be ten times slower.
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

    nonisolated static let portrait = CGSize(width: 595, height: 842)
    nonisolated static let landscape = CGSize(width: 842, height: 595)
    nonisolated static let slide = CGSize(width: 960, height: 540)

    /// Pages all of one colour, `Self.ink`. Their sizes are taken in turn.
    @discardableResult
    func pdf(
        _ name: String, pages: Int = 1, sizes: [CGSize] = [portrait], password: String? = nil
    ) throws -> URL {
        let url = folder.appendingPathComponent(name)
        var box = CGRect(origin: .zero, size: sizes[0])
        var info: [CFString: Any] = [:]
        if let password {
            info[kCGPDFContextUserPassword] = password
            info[kCGPDFContextOwnerPassword] = password
        }
        let context = try XCTUnwrap(CGContext(url as CFURL, mediaBox: &box, info as CFDictionary))
        for page in 0..<pages {
            var box = CGRect(origin: .zero, size: sizes[page % sizes.count])
            let data = Data(bytes: &box, count: MemoryLayout<CGRect>.size)
            context.beginPDFPage([kCGPDFContextMediaBox: data] as CFDictionary)
            context.setFillColor(Self.ink)
            context.fill(box)
            context.endPDFPage()
        }
        context.closePDF()
        return url
    }

    private static let ink = CGColor(srgbRed: 0, green: 0, blue: 1, alpha: 1)

    /// An image all of the same colour.
    func image(_ name: String, _ type: UTType, size: CGSize) throws -> URL {
        let url = folder.appendingPathComponent(name)
        let context = try XCTUnwrap(
            CGContext(
                data: nil, width: Int(size.width), height: Int(size.height), bitsPerComponent: 8, bytesPerRow: 0,
                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
        context.setFillColor(Self.ink)
        context.fill(CGRect(origin: .zero, size: size))
        let destination = try XCTUnwrap(
            CGImageDestinationCreateWithURL(url as CFURL, type.identifier as CFString, 1, nil))
        CGImageDestinationAddImage(destination, try XCTUnwrap(context.makeImage()), nil)
        guard CGImageDestinationFinalize(destination) else { throw XCTSkip("this computer cannot write \(type)") }
        return url
    }

    /// What is wrong with the picture on a sheet, or nil when it is there, whole, of the right shape and large
    /// enough for its place on the screen.
    func fault(of sheet: PageView) -> String? {
        guard let image = sheet.image else { return "no picture" }
        guard let page = sheet.pageSize else { return "no size" }
        let shape = CGFloat(image.width) / CGFloat(image.height)
        guard abs(shape / (page.width / page.height) - 1) < 0.02 else { return "a picture of another shape: \(shape)" }
        let bitmap = NSBitmapImageRep(cgImage: image)
        for (x, y) in [(0.5, 0.5), (0.1, 0.1), (0.9, 0.9)] {
            let place = (Int(CGFloat(image.width) * x), Int(CGFloat(image.height) * y))
            let color = bitmap.colorAt(x: place.0, y: place.1)?.usingColorSpace(.sRGB)
            guard let color, color.blueComponent > 0.8, color.greenComponent < 0.4 else { return "not the page at \(place)" }
        }
        let needed = max(sheet.sheetFrame.width, sheet.sheetFrame.height) * (sheet.window?.backingScaleFactor ?? 2)
        let has = CGFloat(max(image.width, image.height))
        return has < min(needed, 1536) * 0.98 ? "too small: \(has) of \(needed)" : nil
    }

    /// Lets the window draw itself while the background works, as on the screen, until nothing moves.
    func show(_ controller: MainWindowController) {
        for _ in 0..<6 {
            settle()
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
            controller.window?.layoutIfNeeded()
        }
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
