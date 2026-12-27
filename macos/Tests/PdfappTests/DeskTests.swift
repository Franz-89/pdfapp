import AppKit
import PdfappCore
import XCTest

@testable import Pdfapp

final class DeskGridTests: XCTestCase {
    private let space = CGSize(width: 640, height: 640)

    func testOneDocumentIsLargeAndManyAreSmall() {
        let one = DeskGrid(count: 1, in: space, top: 52)
        let many = DeskGrid(count: 200, in: space, top: 52)
        XCTAssertEqual(one.cell.width, DeskGrid.largest + 2 * DeskGrid.padding, accuracy: 4)
        XCTAssertEqual(many.cell.width, DeskGrid.smallest + 2 * DeskGrid.padding)
        XCTAssertGreaterThan(many.contentSize.height, space.height)
        XCTAssertEqual(one.contentSize.height, space.height)
    }

    func testDocumentsNeverOverlapNorLeaveTheDesk() {
        for count in 1...40 {
            for size in [space, CGSize(width: 400, height: 480), CGSize(width: 1600, height: 900)] {
                let grid = DeskGrid(count: count, in: size, top: 52)
                let frames = (0..<count).map(grid.frame)
                for (index, frame) in frames.enumerated() {
                    XCTAssertGreaterThanOrEqual(frame.minX, 0)
                    XCTAssertGreaterThanOrEqual(frame.minY, 52)
                    XCTAssertLessThanOrEqual(frame.maxX, size.width)
                    XCTAssertLessThanOrEqual(frame.maxY, grid.contentSize.height)
                    if index > 0 { XCTAssertTrue(frame.insetBy(dx: 1, dy: 1).intersection(frames[index - 1]).isEmpty) }
                }
            }
        }
    }

    func testNoSpaceIsNotACrash() {
        for size in [CGSize.zero, CGSize(width: 10, height: 10)] {
            let grid = DeskGrid(count: 3, in: size)
            XCTAssertEqual(grid.columns, 1)
            _ = DeskGrid(count: 0, in: size).gap(at: .zero)
        }
    }

    func testTheGapIsTheNearest() {
        let grid = DeskGrid(count: 5, in: space)
        XCTAssertEqual(grid.columns, 3)
        let second = grid.frame(1)
        XCTAssertEqual(grid.gap(at: CGPoint(x: second.minX + 5, y: second.midY)), 1)
        XCTAssertEqual(grid.gap(at: CGPoint(x: second.maxX - 5, y: second.midY)), 2)
        XCTAssertEqual(grid.gap(at: CGPoint(x: -100, y: -100)), 0)
        XCTAssertEqual(grid.gap(at: CGPoint(x: 9999, y: 9999)), 5)
    }

    func testTheArrowsStayAmongTheDocuments() {
        let grid = DeskGrid(count: 5, in: space)
        XCTAssertEqual(grid.neighbour(of: 0, .left), 0)
        XCTAssertEqual(grid.neighbour(of: 0, .down), 3)
        XCTAssertEqual(grid.neighbour(of: 2, .down), 2)
        XCTAssertEqual(grid.neighbour(of: 4, .up), 1)
    }
}

/// A drag from Finder, as the window sees it.
private final class FakeDrag: NSObject, NSDraggingInfo {
    let draggingPasteboard = NSPasteboard(name: .init(UUID().uuidString))
    var draggingDestinationWindow: NSWindow?
    var draggingSourceOperationMask: NSDragOperation = .copy
    var draggingLocation = NSPoint.zero
    var draggedImageLocation = NSPoint.zero
    var draggedImage: NSImage?
    var draggingSource: Any?
    let draggingSequenceNumber: Int
    var draggingFormation = NSDraggingFormation.default
    var animatesToDestination = false
    var numberOfValidItemsForDrop = 0
    var springLoadingHighlight = NSSpringLoadingHighlight.none

    init(_ urls: [URL], number: Int) {
        draggingSequenceNumber = number
        super.init()
        draggingPasteboard.clearContents()
        draggingPasteboard.writeObjects(urls as [NSURL])
    }

    func slideDraggedImage(to screenPoint: NSPoint) {}
    func resetSpringLoading() {}
    func enumerateDraggingItems(
        options: NSDraggingItemEnumerationOptions, for view: NSView?, classes: [AnyClass],
        searchOptions: [NSPasteboard.ReadingOptionKey: Any],
        using block: (NSDraggingItem, Int, UnsafeMutablePointer<ObjCBool>) -> Void
    ) {}
}

@MainActor
final class WindowTests: XCTestCase {
    private func window(_ service: PdfService = FakeService()) throws -> MainWindowController {
        let workspace = try makeWorkspace(service)
        let controller = MainWindowController(
            workspace: workspace, thumbnails: Thumbnails(service: service, executor: ImmediateExecutor()))
        controller.window?.layoutIfNeeded()
        return controller
    }

    private func descendants<T: NSView>(_ view: NSView?, of type: T.Type) -> [T] {
        guard let view else { return [] }
        return view.subviews.flatMap { [$0 as? T].compactMap { $0 } + descendants($0, of: type) }
    }

    func testFilesDroppedOnEitherSideAreTaken() throws {
        let controller = try window()
        let sides = descendants(controller.window?.contentView, of: DropView.self)
        XCTAssertEqual(sides.count, 2)
        for (index, side) in sides.enumerated() {
            let drag = FakeDrag([URL(fileURLWithPath: "/files/\(index).pdf")], number: index)
            XCTAssertEqual(side.draggingEntered(drag), .copy)
            XCTAssertTrue(side.performDragOperation(drag))
        }
        XCTAssertEqual(controller.workspace.files.count, 2)
        XCTAssertEqual(controller.window?.title, counted("app.files", 2))
        let text = FakeDrag([URL(fileURLWithPath: "/files/notes.txt")], number: 9)
        XCTAssertEqual(sides[0].draggingEntered(text), [])
    }

    func testNothingCanBeDroppedOnAJobInProgress() throws {
        let controller = try window()
        controller.workspace.add(files("a.pdf"))
        controller.workspace.choose(try tool("rotate"))
        controller.start(nil)
        let side = try XCTUnwrap(descendants(controller.window?.contentView, of: DropView.self).first)
        XCTAssertEqual(side.draggingEntered(FakeDrag(files("b.pdf"), number: 1)), [])
    }

    func testEveryStageHasItsPanelAndButtons() throws {
        let service = FakeService()
        let controller = try window(service)
        let workspace = controller.workspace
        func buttons() -> [String] {
            controller.window?.layoutIfNeeded()
            return descendants(controller.window?.contentView, of: NSButton.self).filter { !$0.isHidden }.map(\.title)
        }
        for tool in Catalogue.tools {
            workspace.choose(tool)
            XCTAssertTrue(buttons().contains(tool.name), tool.id)
        }
        workspace.choose(try tool("rotate"))
        workspace.add(files("a.pdf"))
        controller.start(nil)
        service.listener?.fileDone(outcome: outcome("/files/a.pdf", ["/files/a-rotated.pdf"]))
        service.listener?.finished(cancelled: false)
        XCTAssertTrue(buttons().contains(text("app.menu.reveal")))
        XCTAssertTrue(buttons().contains(text("app.menu.open")))
        XCTAssertTrue(buttons().contains(text("app.action.continue")))
    }

    func testTheDocumentsHaveANameForVoiceOver() throws {
        let service = FakeService()
        service.documents["a.pdf"] = FakeService.document(pages: 3)
        let cell = DocumentCellView(frame: CGRect(x: 0, y: 0, width: 200, height: 300))
        let item = DocumentItem(url: files("a.pdf")[0])
        item.state = .pdf(try service.inspect(item.source))
        cell.show(
            DocumentCellView.Content(item: item, number: 2),
            thumbnails: Thumbnails(service: service, executor: ImmediateExecutor()))
        let label = try XCTUnwrap(cell.accessibilityLabel())
        XCTAssertTrue(label.contains("2. a.pdf") && label.contains(counted("app.pages", 3)), label)
    }

    func testTheMenuFollowsTheStage() throws {
        let controller = try window()
        func isOn(_ action: Selector) -> Bool {
            controller.validateMenuItem(NSMenuItem(title: "", action: action, keyEquivalent: ""))
        }
        XCTAssertFalse(isOn(#selector(MainWindowController.start)))
        XCTAssertFalse(isOn(#selector(MainWindowController.goBack)))
        controller.workspace.add(files("a.pdf"))
        controller.workspace.choose(try tool("rotate"))
        XCTAssertTrue(isOn(#selector(MainWindowController.start)))
        XCTAssertTrue(isOn(#selector(MainWindowController.goBack)))
        controller.start(nil)
        XCTAssertFalse(isOn(#selector(MainWindowController.addFiles)))
        XCTAssertTrue(isOn(#selector(MainWindowController.stop)))
    }
}
