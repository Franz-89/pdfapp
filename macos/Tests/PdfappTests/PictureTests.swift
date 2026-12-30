import AppKit
import PdfappCore
import UniformTypeIdentifiers
import XCTest

@testable import Pdfapp

/// Every sheet ends with its picture, whatever the shape of the pages and whatever happens to the window meanwhile.
/// They look at the picture in the cell: that it was asked for is not enough.
@MainActor
final class PictureTests: DeskTestCase {
    private var controller: MainWindowController!
    private var workspace: Workspace { controller.workspace }

    override func setUp() async throws {
        try await super.setUp()
        openWindow()
    }

    private func openWindow() {
        controller?.window?.orderOut(nil)
        controller = makeWindow()
        controller.window?.setContentSize(NSSize(width: 960, height: 640))
        controller.window?.orderFrontRegardless()
    }

    override func tearDown() async throws {
        controller?.window?.orderOut(nil)
        controller = nil
        try await super.tearDown()
    }

    /// What is wrong with each sheet in sight, on the desk or in the grid of the pages.
    private func faults() -> [String] {
        let views = descendants(controller.window?.contentView, of: DeskCollectionView.self)
        let sheets = views.flatMap { $0.visibleItems() }.compactMap { item in
            (item.view as? DocumentCellView)?.page ?? (item as? PageCell)?.pageView.sheet
        }
        return sheets.isEmpty ? ["nothing in sight"] : sheets.compactMap { fault(of: $0) }
    }

    private func check(_ what: String, line: UInt = #line) {
        show(controller)
        XCTAssertEqual(faults(), [], what, line: line)
    }

    /// In a window that has shown nothing before.
    private func start(over urls: [URL]) {
        openWindow()
        add(urls, to: workspace)
    }

    func testAFileOfAnyShapeIsDrawn() throws {
        let shapes = [
            ("portrait", Self.portrait), ("landscape", Self.landscape), ("slide", Self.slide),
            ("strip", CGSize(width: 2000, height: 200)), ("tower", CGSize(width: 200, height: 2000)),
        ]
        for (name, size) in shapes {
            start(over: [try pdf("\(name).pdf", sizes: [size])])
            check(name)
        }
        for (name, type) in [("photo.jpg", UTType.jpeg), ("photo.heic", .heic), ("photo.png", .png)] {
            for size in [CGSize(width: 1600, height: 900), CGSize(width: 900, height: 1600)] {
                start(over: [try image("\(Int(size.width)) \(name)", type, size: size)])
                check("\(name) \(size)")
            }
        }
    }

    func testFilesOfManyShapesTogetherAreDrawn() throws {
        let landscapes = try (1...3).map { try pdf("landscape \($0).pdf", sizes: [Self.landscape]) }
        start(over: landscapes)
        check("three landscapes together")
        start(over: [])
        // The rows change height at every one.
        for (index, size) in [Self.slide, Self.landscape, Self.portrait, Self.slide].enumerated() {
            add([try pdf("mixed \(index).pdf", sizes: [size])], to: workspace)
            check("one more, \(size)")
        }
        workspace.act { $0.remove(ids: [$0.shown()[2]]) }
        check("without the portrait one")
        workspace.undo.undo()
        check("with it again")
    }

    func testTheResultsAreDrawn() throws {
        start(over: [try pdf("portrait.pdf")])
        workspace.choose("rotate")
        check("the pages before turning")
        workspace.start()
        settle { workspace.stage == .results }
        check("a portrait turned")
        workspace.act { $0.continueWithResults() }
        check("the result as the next file")

        start(over: [try pdf("pages.pdf", pages: 3)])
        workspace.choose("organize")
        _ = workspace.act { $0.doWithPages(command: .rotateRight, ids: $0.pageTiles().map(\.id)) }
        workspace.start()
        settle { workspace.stage == .results }
        check("pages turned one by one")
        workspace.goBack()
        check("back to the pages")
    }

    func testPagesOfAnyShapeAreDrawnInTheGrid() throws {
        for sizes in [[Self.landscape], [Self.slide], [Self.portrait, Self.landscape, Self.slide]] {
            for tool in ["organize", "extract", "split", "rotate"] {
                start(over: [try pdf("many.pdf", pages: 30, sizes: sizes)])
                workspace.choose(tool)
                check("\(tool) \(sizes)")
            }
            workspace.goBack()
            check("back on the desk \(sizes)")
        }
        workspace.choose("organize")
        for factor: CGFloat in [2, 1.5, 0.3] {
            factor > 1 ? controller.zoomIn(nil) : controller.zoomOut(nil)
            check("zoom \(factor)")
        }
    }

    /// The size changes between asking for the pictures and showing them.
    func testAWindowResizedWhileItsPicturesAreDrawnShowsThem() throws {
        let sizes = [(1500, 1000), (720, 540), (1300, 850), (760, 900)]
        for shape in [Self.landscape, Self.portrait] {
            let one = [try pdf("one.pdf", pages: 12, sizes: [shape])]
            for tool in [nil, "organize"] {
                for (width, height) in sizes {
                    start(over: one)
                    let window = try XCTUnwrap(controller.window)
                    if let tool { workspace.choose(tool) }
                    window.layoutIfNeeded()
                    // Asked for, and not drawn yet.
                    window.setContentSize(NSSize(width: width, height: height))
                    check("\(shape) \(tool ?? "desk"), to \(width)x\(height) while drawing")
                    window.setContentSize(NSSize(width: 960, height: 640))
                    window.layoutIfNeeded()
                    window.setContentSize(NSSize(width: height, height: width))
                    check("\(shape) \(tool ?? "desk"), twice")
                }
            }
        }
    }

    /// The desk is out of sight while the window changes size.
    func testTheDeskIsDrawnWhenItComesBack() throws {
        start(over: [try pdf("a.pdf", pages: 4, sizes: [Self.landscape])])
        check("at first")
        workspace.choose("organize")
        check("its pages")
        controller.window?.setContentSize(NSSize(width: 1500, height: 1000))
        check("its pages in a larger window")
        workspace.goBack()
        check("back in a larger window")
    }

    /// As in the real app: the pictures come while the window lays itself out.
    func testPicturesArriveWithTheThreadsOfTheApp() throws {
        controller.window?.orderOut(nil)
        try withThreads()
        for _ in 0..<5 {
            openWindow()
            workspace.add([
                try pdf("a.pdf", sizes: [Self.landscape]), try image("b.jpg", .jpeg, size: CGSize(width: 1600, height: 900)),
            ])
            let limit = Date().addingTimeInterval(10)
            while faults() != [] || workspace.files.count < 2, Date() < limit {
                RunLoop.main.run(until: Date().addingTimeInterval(0.01))
            }
            XCTAssertEqual(faults(), [])
            controller.window?.orderOut(nil)
        }
    }
}
