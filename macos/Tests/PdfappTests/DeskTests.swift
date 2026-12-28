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

    func testLandscapePagesNeedLowerRows() {
        let slides = DeskGrid(count: 60, in: space, aspect: 0.56)
        let pages = DeskGrid(count: 60, in: space, aspect: 1.41)
        XCTAssertLessThan(slides.cell.height, pages.cell.height)
        XCTAssertEqual(slides.columns, pages.columns)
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
final class FakeDrag: NSObject, NSDraggingInfo {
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

    /// Everything that can be used has a name that VoiceOver can say.
    func testEveryControlHasAName() throws {
        let controller = try window()
        for tool in Catalogue.tools {
            controller.workspace.choose(tool)
            controller.window?.layoutIfNeeded()
            let controls = descendants(controller.window?.contentView, of: NSControl.self).filter {
                $0 is NSButton || $0 is NSSegmentedControl || $0 is NSStepper || ($0 as? NSTextField)?.isEditable ?? false
            }
            XCTAssertGreaterThan(controls.count, 2)
            for control in controls {
                let name = [control.accessibilityLabel(), control.accessibilityTitle(), control.toolTip]
                    .compactMap { $0 }.joined()
                XCTAssertFalse(name.isEmpty, "\(tool.id): \(control)")
            }
        }
    }

    func testVoiceOverStaysOnTheDocument() throws {
        let controller = try window()
        let workspace = controller.workspace
        workspace.choose(try tool("merge"))
        workspace.add(files("a.pdf", "b.pdf", "c.pdf", "d.pdf"))
        controller.window?.layoutIfNeeded()
        let desk = try XCTUnwrap(descendants(controller.window?.contentView, of: DeskCollectionView.self).first)
        func act(_ index: Int, _ name: String) throws {
            let cell = try XCTUnwrap(desk.item(at: index)?.view)
            let action = try XCTUnwrap(cell.accessibilityCustomActions()?.first { $0.name == text(name) })
            XCTAssertTrue(action.handler?() ?? false)
        }
        func spoken() -> String { (desk.accessibilityFocusedUIElement as? NSView)?.accessibilityLabel() ?? "" }
        try act(0, "app.action.later")
        XCTAssertTrue(spoken().hasPrefix("2. a.pdf"), spoken())
        try act(1, "app.action.remove")
        XCTAssertTrue(spoken().hasPrefix("2. c.pdf"), spoken())

        // What undo brings back is selected, and VoiceOver goes there.
        let undo = try XCTUnwrap(controller.window?.undoManager)
        undo.undo()
        XCTAssertEqual(desk.selectionIndexPaths, [IndexPath(item: 1, section: 0)])
        XCTAssertTrue(spoken().hasPrefix("2. a.pdf"), spoken())
        undo.redo()
        XCTAssertTrue(spoken().hasPrefix("2. c.pdf"), spoken())
    }

    func testADocumentDraggedAmongTheOthersChangesPlace() throws {
        let controller = try window()
        let workspace = controller.workspace
        workspace.choose(try tool("merge"))
        workspace.add(files("a.pdf", "b.pdf", "c.pdf"))
        controller.window?.layoutIfNeeded()
        let desk = try XCTUnwrap(descendants(controller.window?.contentView, of: DeskCollectionView.self).first)
        let owner = try XCTUnwrap(desk.delegate as? DeskController)
        let first = IndexPath(item: 0, section: 0)
        let writer = try XCTUnwrap(owner.collectionView(desk, pasteboardWriterForItemAt: first))
        let drag = FakeDrag([], number: 1)
        drag.draggingPasteboard.writeObjects([writer])
        XCTAssertTrue(
            owner.collectionView(
                desk, acceptDrop: drag, indexPath: IndexPath(item: 3, section: 0), dropOperation: .before))
        XCTAssertEqual(workspace.files.map(\.url.lastPathComponent), ["b.pdf", "c.pdf", "a.pdf"])
        // Where the order means nothing there is nothing to drag.
        workspace.choose(try tool("rotate"))
        XCTAssertNil(owner.collectionView(desk, pasteboardWriterForItemAt: first))
    }

    private func press(_ character: Int, in view: NSView, _ window: NSWindow?) throws {
        let text = String(UnicodeScalar(UInt16(character))!)
        let event = try XCTUnwrap(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
                windowNumber: window?.windowNumber ?? 0, context: nil, characters: text,
                charactersIgnoringModifiers: text, isARepeat: false, keyCode: 0))
        view.keyDown(with: event)
    }

    func testAToolIsChosenWithTheKeyboard() throws {
        let controller = try window()
        let list = try XCTUnwrap(descendants(controller.window?.contentView, of: ToolTableView.self).first)
        XCTAssertTrue(controller.window?.initialFirstResponder === list)
        list.selectFirst()
        XCTAssertEqual(list.selectedRow, 1, "the title of the group is not a tool")
        try press(NSCarriageReturnCharacter, in: list, controller.window)
        XCTAssertEqual(controller.workspace.tool?.id, Catalogue.tools[0].id)
    }

    func testDocumentsAreMovedAndRemovedWithTheKeyboard() throws {
        let controller = try window()
        let workspace = controller.workspace
        workspace.choose(try tool("merge"))
        workspace.add(files("a.pdf", "b.pdf", "c.pdf"))
        controller.window?.layoutIfNeeded()
        let desk = try XCTUnwrap(descendants(controller.window?.contentView, of: DeskCollectionView.self).first)
        func names() -> String { workspace.files.map { String($0.url.lastPathComponent.prefix(1)) }.joined() }

        try press(NSRightArrowFunctionKey, in: desk, controller.window)
        XCTAssertEqual(desk.selectionIndexPaths, [IndexPath(item: 0, section: 0)])
        controller.moveLater(nil)
        XCTAssertEqual(names(), "bac")
        controller.moveLater(nil)
        XCTAssertEqual(names(), "bca", "the document that moves stays selected")
        controller.moveEarlier(nil)
        XCTAssertEqual(names(), "bac")
        try press(NSDeleteCharacter, in: desk, controller.window)
        XCTAssertEqual(names(), "bc")
        XCTAssertEqual(desk.selectionIndexPaths.count, 1, "deleting goes on from the next one")
    }

    func testTheDestinationIsTheSameInEveryWindow() throws {
        let controller = try window()
        controller.workspace.choose(try tool("rotate"))
        let menu = try XCTUnwrap(descendants(controller.window?.contentView, of: NSPopUpButton.self).first)
        XCTAssertEqual(menu.titleOfSelectedItem, text("app.destination.beside"))
        // As another window would do.
        let folder = try temporaryFolder()
        controller.workspace.preferences.destination = folder
        XCTAssertEqual(menu.titleOfSelectedItem, folder.lastPathComponent)
        XCTAssertEqual(menu.selectedItem?.representedObject as? URL, controller.workspace.preferences.destination)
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
