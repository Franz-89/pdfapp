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
final class WindowTests: DeskTestCase {
    func testFilesDroppedOnEitherSideAreTaken() throws {
        let controller = makeWindow()
        let sides = descendants(controller.window?.contentView, of: DropView.self)
        XCTAssertEqual(sides.count, 2)
        for (index, side) in sides.enumerated() {
            let drag = FakeDrag(try pdfs("\(index).pdf"), number: index)
            XCTAssertEqual(side.draggingEntered(drag), .copy)
            XCTAssertTrue(side.performDragOperation(drag))
        }
        settle()
        XCTAssertEqual(controller.workspace.files.count, 2)
        XCTAssertEqual(controller.window?.title, counted("app.files", 2))
        let text = FakeDrag([URL(fileURLWithPath: "/files/notes.txt")], number: 9)
        XCTAssertEqual(sides[0].draggingEntered(text), [])
    }

    func testNothingCanBeDroppedOnAJobInProgress() throws {
        let controller = makeWindow()
        add(try pdfs("a.pdf"), to: controller.workspace)
        controller.workspace.choose("rotate")
        controller.start(nil)
        XCTAssertEqual(controller.workspace.stage, .running)
        let side = try XCTUnwrap(descendants(controller.window?.contentView, of: DropView.self).first)
        XCTAssertEqual(side.draggingEntered(FakeDrag(try pdfs("b.pdf"), number: 1)), [])
    }

    func testEveryStageHasItsPanelAndButtons() throws {
        let controller = makeWindow()
        let workspace = controller.workspace
        func buttons() -> [String] {
            controller.window?.layoutIfNeeded()
            return descendants(controller.window?.contentView, of: NSButton.self).filter { !$0.isHidden }.map(\.title)
        }
        for tool in Catalogue.tools {
            workspace.choose(tool.id)
            XCTAssertTrue(buttons().contains(tool.name), tool.id)
        }
        workspace.choose("rotate")
        add(try pdfs("a.pdf"), to: workspace)
        controller.start(nil)
        settle { workspace.stage == .results }
        XCTAssertTrue(buttons().contains(text("app.menu.reveal")))
        XCTAssertTrue(buttons().contains(text("app.menu.open")))
        XCTAssertTrue(buttons().contains(text("app.action.continue")))
    }

    private let request = PreviewRequest(file: 1, page: 0, pixels: 256)

    private func file(
        _ name: String, _ state: FileState = .ready, caption: String = "", mark: String? = nil, isSigned: Bool = false,
        hasWarning: Bool = false, number: UInt32? = nil
    ) -> DeskFile {
        DeskFile(
            id: 1, name: name, path: "/files/\(name)", state: state, caption: caption, mark: mark, isSigned: isSigned,
            hasWarning: hasWarning, number: number, angle: 0, size: nil, label: "")
    }

    func testTheDocumentsHaveANameForVoiceOver() throws {
        let cell = DocumentCellView(frame: CGRect(x: 0, y: 0, width: 200, height: 300))
        let signed = file("a.pdf", caption: counted("app.pages", 3), mark: text("app.file.signed"), number: 2)
        cell.show(DocumentCellView.Content(file: signed, request: request), image: nil)
        XCTAssertEqual(
            cell.accessibilityLabel(), "2. a.pdf, \(counted("app.pages", 3)), \(text("app.file.signed"))")
    }

    func testTheFilesToKnowAboutAreMarked() throws {
        let cell = DocumentCellView(frame: CGRect(x: 0, y: 0, width: 200, height: 300))
        /// The signature, the warning and the button for the password.
        func badges(_ file: DeskFile, unlock: (() -> Void)? = nil) -> [Bool] {
            cell.show(DocumentCellView.Content(file: file, request: request, unlock: unlock), image: nil)
            let badges = ["SignatureBadge", "NSImageView"].map { name in
                cell.subviews.first { String(describing: type(of: $0)).contains(name) }
            }
            let password = cell.subviews.compactMap { $0 as? NSButton }.first { $0.title == text("app.action.enter-password") }
            return (badges + [password]).map { $0?.isHidden == false }
        }
        XCTAssertEqual(badges(file("a.pdf")), [false, false, false])
        XCTAssertEqual(badges(file("a.pdf", isSigned: true)), [true, false, false])
        XCTAssertEqual(badges(file("a.pdf", .failed, hasWarning: true)), [false, true, false])
        XCTAssertEqual(badges(file("a.pdf", .locked), unlock: {}), [false, false, true])
        XCTAssertEqual(badges(file("a.pdf", .locked)), [false, false, false], "not beside the results")
    }

    /// Everything that can be used has a name that VoiceOver can say.
    func testEveryControlHasAName() throws {
        let controller = makeWindow()
        for tool in Catalogue.tools {
            controller.workspace.choose(tool.id)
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
        let controller = makeWindow()
        let workspace = controller.workspace
        workspace.choose("merge")
        add(try pdfs("a.pdf", "b.pdf", "c.pdf", "d.pdf"), to: workspace)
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

    /// Going through the files is done with the keyboard; the pointer takes one away and nothing else.
    func testRemovingWithThePointerLeavesTheSelection() throws {
        let controller = makeWindow()
        let workspace = controller.workspace
        add(try pdfs("a.pdf", "b.pdf", "c.pdf"), to: workspace)
        controller.window?.layoutIfNeeded()
        let desk = try XCTUnwrap(descendants(controller.window?.contentView, of: DeskCollectionView.self).first)
        func remove(_ index: Int) throws {
            let cell = try XCTUnwrap(desk.item(at: index)?.view)
            let button = descendants(cell, of: NSButton.self).first { $0.toolTip == text("app.action.remove") }
            button?.sendAction(button?.action, to: button?.target)
            controller.window?.layoutIfNeeded()
        }
        try remove(1)
        XCTAssertEqual(workspace.names, ["a.pdf", "c.pdf"])
        XCTAssertEqual(desk.selectionIndexPaths, [])
        desk.selectionIndexPaths = [IndexPath(item: 1, section: 0)]
        try remove(0)
        XCTAssertEqual(workspace.names, ["c.pdf"])
        XCTAssertEqual(desk.selectionIndexPaths, [IndexPath(item: 0, section: 0)], "the same file, in its new place")
    }

    func testADocumentDraggedAmongTheOthersChangesPlace() throws {
        let controller = makeWindow()
        let workspace = controller.workspace
        workspace.choose("merge")
        add(try pdfs("a.pdf", "b.pdf", "c.pdf"), to: workspace)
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
        XCTAssertEqual(workspace.names, ["b.pdf", "c.pdf", "a.pdf"])
        // Where the order means nothing there is nothing to drag.
        workspace.choose("rotate")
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
        let controller = makeWindow()
        let list = try XCTUnwrap(descendants(controller.window?.contentView, of: ToolTableView.self).first)
        XCTAssertTrue(controller.window?.initialFirstResponder === list)
        list.selectFirst()
        XCTAssertEqual(list.selectedRow, 1, "the title of the group is not a tool")
        try press(NSCarriageReturnCharacter, in: list, controller.window)
        XCTAssertEqual(controller.workspace.desk.tool()?.id, Catalogue.tools[0].id)
    }

    func testDocumentsAreMovedAndRemovedWithTheKeyboard() throws {
        let controller = makeWindow()
        let workspace = controller.workspace
        workspace.choose("merge")
        add(try pdfs("a.pdf", "b.pdf", "c.pdf"), to: workspace)
        controller.window?.layoutIfNeeded()
        let desk = try XCTUnwrap(descendants(controller.window?.contentView, of: DeskCollectionView.self).first)
        func names() -> String { workspace.names.map { String($0.prefix(1)) }.joined() }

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
        let controller = makeWindow()
        controller.workspace.choose("rotate")
        let menu = try XCTUnwrap(descendants(controller.window?.contentView, of: NSPopUpButton.self).first)
        XCTAssertEqual(menu.titleOfSelectedItem, text("app.destination.beside"))
        // In another window.
        let other = makeWorkspace()
        other.act { $0.setDestination(folder: folder.path) }
        settle()
        XCTAssertEqual(menu.titleOfSelectedItem, FileManager.default.displayName(atPath: folder.path))
        XCTAssertEqual(menu.selectedItem?.representedObject as? URL, URL(fileURLWithPath: folder.path, isDirectory: true))
        XCTAssertEqual(other.desk.destination(), controller.workspace.desk.destination())
    }

    func testTheMenuFollowsTheStage() throws {
        let controller = makeWindow()
        func isOn(_ action: Selector) -> Bool {
            controller.validateMenuItem(NSMenuItem(title: "", action: action, keyEquivalent: ""))
        }
        XCTAssertFalse(isOn(#selector(MainWindowController.start)))
        XCTAssertFalse(isOn(#selector(MainWindowController.goBack)))
        add(try pdfs("a.pdf"), to: controller.workspace)
        controller.workspace.choose("rotate")
        XCTAssertTrue(isOn(#selector(MainWindowController.start)))
        XCTAssertTrue(isOn(#selector(MainWindowController.goBack)))
        controller.start(nil)
        XCTAssertFalse(isOn(#selector(MainWindowController.addFiles)))
        XCTAssertTrue(isOn(#selector(MainWindowController.stop)))
    }
}
