import AppKit
import PdfappCore
import XCTest

@testable import Pdfapp

@MainActor
final class PageGridTests: DeskTestCase {
    private var controller: MainWindowController!
    private var workspace: Workspace { controller.workspace }
    /// The one of the window, unless something is being typed: see `testAFieldHasItsOwnUndo`.
    private var undo: UndoManager { workspace.undo }

    override func setUp() async throws {
        try await super.setUp()
        UserDefaults.standard.removeObject(forKey: "page-width")
    }

    override func tearDown() async throws {
        controller = nil
        try await super.tearDown()
    }

    private func open(_ id: String, _ pages: [String: Int]) throws {
        controller = makeWindow()
        add(try pages.keys.sorted().map { try pdf($0, pages: pages[$0]!) }, to: workspace)
        workspace.choose(id)
        settle()
        controller.window?.layoutIfNeeded()
    }

    private func grid() throws -> DeskCollectionView {
        controller.window?.layoutIfNeeded()
        let views = descendants(controller.window?.contentView, of: DeskCollectionView.self)
        return try XCTUnwrap(views.first { $0.delegate is PageGridController })
    }

    private func press(
        _ character: Int, _ flags: NSEvent.ModifierFlags = [], times: Int = 1, line: UInt = #line
    ) throws {
        let text = String(UnicodeScalar(UInt16(character))!)
        for _ in 0..<times {
            let event = try XCTUnwrap(
                NSEvent.keyEvent(
                    with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0,
                    windowNumber: controller.window?.windowNumber ?? 0, context: nil, characters: text,
                    charactersIgnoringModifiers: text, isARepeat: false, keyCode: 0), line: line)
            try grid().keyDown(with: event)
        }
    }

    /// `a1 b2>`: the first page of a.pdf, the second of b.pdf turned to the right.
    private func order() -> String {
        let turns: [UInt16: String] = [0: "", 90: ">", 180: "v", 270: "<"]
        return pages.map { page in
            let file = workspace.desk.file(id: page.tile.file)?.name.prefix(1) ?? "?"
            return "\(file)\(page.tile.page + 1)\(turns[page.angle]!)"
        }.joined(separator: " ")
    }

    private var pages: [DeskPage] {
        workspace.desk.pageTiles().indices.compactMap { workspace.desk.page(index: UInt32($0)) }
    }

    private func move(_ places: [Int], to position: Int) {
        let tiles = workspace.desk.pageTiles()
        _ = workspace.act { $0.movePages(ids: places.map { tiles[$0].id }, position: UInt32(position)) }
    }

    private func selected() throws -> [Int] { try grid().selectionIndexPaths.map { $0.item + 1 }.sorted() }

    // MARK: Putting a document together

    func testTheKeyboardIsEnough() throws {
        try open("organize", ["a.pdf": 6])
        try press(NSRightArrowFunctionKey)
        XCTAssertEqual(try selected(), [1], "the first arrow selects the first page")
        try press(NSRightArrowFunctionKey)
        try press(NSRightArrowFunctionKey, .shift)
        XCTAssertEqual(try selected(), [2, 3])
        try press(NSRightArrowFunctionKey, .option, times: 2)
        XCTAssertEqual(order(), "a1 a4 a5 a2 a3 a6")
        XCTAssertEqual(try selected(), [4, 5], "the pages that moved stay selected")
        controller.rotatePagesRight(nil)
        controller.duplicatePages(nil)
        XCTAssertEqual(order(), "a1 a4 a5 a2> a3> a2> a3> a6")
        XCTAssertEqual(try selected(), [6, 7])
        try press(NSDeleteCharacter)
        XCTAssertEqual(order(), "a1 a4 a5 a2> a3> a6")
        XCTAssertEqual(try selected(), [6], "deleting goes on from the next page")
        try press(NSHomeFunctionKey)
        try press(NSEndFunctionKey, .shift)
        XCTAssertEqual(try selected(), [1, 2, 3, 4, 5, 6])

        XCTAssertTrue(controller.window?.undoManager === undo)
        XCTAssertEqual(undo.undoActionName, text("app.pages.delete"))
        for expected in [
            "a1 a4 a5 a2> a3> a2> a3> a6", "a1 a4 a5 a2> a3> a6", "a1 a4 a5 a2 a3 a6", "a1 a4 a2 a3 a5 a6",
            "a1 a2 a3 a4 a5 a6",
        ] {
            undo.undo()
            XCTAssertEqual(order(), expected)
        }
        XCTAssertFalse(undo.canUndo)
        for _ in 0..<5 { undo.redo() }
        XCTAssertEqual(order(), "a1 a4 a5 a2> a3> a6")
    }

    func testUndoSelectsThePagesThatComeBack() throws {
        try open("organize", ["a.pdf": 8])
        try grid().selectionIndexPaths = Set([2, 3, 6].map { IndexPath(item: $0, section: 0) })
        controller.delete(nil)
        XCTAssertEqual(order(), "a1 a2 a5 a6 a8")
        undo.undo()
        XCTAssertEqual(try selected(), [3, 4, 7])
        controller.moveEarlier(nil)
        XCTAssertEqual(order(), "a1 a3 a4 a7 a2 a5 a6 a8")
        undo.undo()
        XCTAssertEqual(try selected(), [3, 4, 7], "the pages that moved, where they were")
        undo.redo()
        XCTAssertEqual(try selected(), [2, 3, 4])
        controller.duplicatePages(nil)
        undo.undo()
        XCTAssertEqual(try selected(), [], "the copies are gone")
    }

    /// The page VoiceOver is on, as the system asks the window.
    private func spoken() throws -> String? {
        let grid = try grid()
        guard let cell = grid.accessibilityFocusedUIElement as? PageCellView else { return nil }
        let page = try XCTUnwrap(cell.content)
        XCTAssertTrue(cell.isDescendant(of: grid))
        return "\(page.page.number): page \(page.page.tile.page + 1)"
    }

    private func act(_ place: Int, _ name: String) throws {
        let cell = try XCTUnwrap(try grid().item(at: place - 1) as? PageCell)
        let actions = try XCTUnwrap(cell.pageView.accessibilityCustomActions())
        let action = try XCTUnwrap(actions.first { $0.name == text(name) })
        XCTAssertTrue(action.handler?() ?? false)
    }

    func testVoiceOverStaysOnThePage() throws {
        try open("organize", ["a.pdf": 60])
        controller.window?.makeFirstResponder(try grid())
        try act(5, "app.action.later")
        XCTAssertEqual(try spoken(), "6: page 5")
        try act(6, "app.pages.rotate-right")
        XCTAssertEqual(try spoken(), "6: page 5")
        try act(6, "app.pages.delete")
        XCTAssertEqual(try spoken(), "6: page 7", "the neighbour that takes its place")
        undo.undo()
        XCTAssertEqual(try spoken(), "6: page 5")
        try press(NSRightArrowFunctionKey)
        XCTAssertEqual(try spoken(), "7: page 7")
        try press(NSEndFunctionKey)
        XCTAssertEqual(try spoken(), "60: page 60")
        try act(60, "app.pages.delete")
        XCTAssertEqual(try spoken(), "59: page 59", "the last one has only the one before")
        // From a button of the panel nobody is taken away.
        controller.window?.makeFirstResponder(nil)
        controller.rotatePagesLeft(nil)
        XCTAssertNil(try spoken())
    }

    /// When nothing stays selected, the page is still there or the nearest one is.
    func testVoiceOverIsNeverOnAPageThatWasReplaced() throws {
        try open("organize", ["a.pdf": 40])
        controller.window?.makeFirstResponder(try grid())
        try act(5, "app.pages.duplicate")
        XCTAssertEqual(try spoken(), "6: page 5")
        undo.undo()
        XCTAssertEqual(try selected(), [])
        XCTAssertEqual(try spoken(), "6: page 6", "the copy is gone: what has taken its place")

        try act(3, "app.pages.delete")
        XCTAssertEqual(try spoken(), "3: page 4")
        undo.undo()
        XCTAssertEqual(try spoken(), "3: page 3")
        undo.redo()
        XCTAssertEqual(try spoken(), "3: page 4")

        try act(3, "app.action.later")
        XCTAssertEqual(try spoken(), "4: page 4")
        controller.resetPages(nil)
        XCTAssertEqual(try spoken(), "4: page 4")

        // Scrolled away, its view belongs to another page.
        try grid().scroll(NSPoint(x: 0, y: 3000))
        controller.window?.layoutIfNeeded()
        XCTAssertNil(try spoken().flatMap { $0 == "4: page 4" ? nil : $0 })
    }

    func testTheJobGetsThePagesAndOnlyTheFilesTheyComeFrom() throws {
        try open("organize", ["a.pdf": 2, "b.pdf": 2, "c.pdf": 1])
        XCTAssertEqual(order(), "a1 a2 b1 b2 c1")
        XCTAssertTrue(workspace.desk.canRun(), "several files in one are already something new")
        try press(NSRightArrowFunctionKey)
        try press(NSRightArrowFunctionKey, .shift)
        try press(NSDeleteCharacter)
        controller.rotatePagesLeft(nil)
        XCTAssertEqual(order(), "b1< b2 c1")
        XCTAssertEqual(controller.window?.title, counted("app.files", 2))
        controller.start(nil)

        // During the job nothing changes, not even with undo.
        XCTAssertEqual(workspace.stage, .running)
        XCTAssertFalse(undo.canUndo)
        undo.undo()
        try press(NSDeleteCharacter)
        XCTAssertEqual(order(), "b1< b2 c1")
        settle { workspace.stage == .results }
        // Its name is that of the first file used, and its pages those of the grid.
        let made = try XCTUnwrap(workspace.desk.summary()?.created)
        XCTAssertEqual(made.map { URL(fileURLWithPath: $0).lastPathComponent }, ["b-organized.pdf"])
        let document = try XCTUnwrap(CGPDFDocument(URL(fileURLWithPath: made[0]) as CFURL))
        XCTAssertEqual((1...document.numberOfPages).map { document.page(at: $0)?.rotationAngle }, [270, 0, 0])

        // Going back finds the pages as they were, with their undo.
        workspace.goBack()
        XCTAssertEqual(order(), "b1< b2 c1")
        undo.undo()
        XCTAssertEqual(order(), "b1 b2 c1")
    }

    func testWithoutChangesThereIsNothingToSave() throws {
        try open("organize", ["a.pdf": 2])
        XCTAssertFalse(workspace.desk.canRun())
        XCTAssertEqual(workspace.desk.needs(), text("app.pages.unchanged"))
        controller.window?.layoutIfNeeded()
        try grid().selectAll(nil)
        controller.rotatePagesRight(nil)
        XCTAssertTrue(workspace.desk.canRun())
        controller.delete(nil)
        XCTAssertEqual(workspace.desk.needs(), text("app.pages.none"))
        XCTAssertFalse(workspace.desk.canRun())
        undo.undo()
        controller.resetPages(nil)
        XCTAssertEqual(order(), "a1 a2")
        undo.undo()
        XCTAssertEqual(order(), "a1> a2>")
    }

    func testPagesOfAnotherFileGoWhereAsked() throws {
        try open("organize", ["a.pdf": 3])
        let new = [try pdf("new.pdf", pages: 2), folder.appendingPathComponent("notes.txt")]
        add(new, to: workspace, at: 1)
        XCTAssertEqual(order(), "a1 n1 n2 a2 a3")
        XCTAssertEqual(try selected(), [2, 3])
        XCTAssertEqual(workspace.files.count, 1, "the file is not one of those on the desk")
        let grid = try grid()
        let label = (grid.item(at: 1) as? PageCell)?.pageView.accessibilityLabel() ?? ""
        XCTAssertTrue(label.contains(text("app.pages.origin", "1", "new.pdf")), label)
        undo.undo()
        XCTAssertEqual(order(), "a1 a2 a3")
    }

    /// Answers the question for a password that is on screen, or gives it up.
    private func answer(_ password: String?) throws {
        let sheet = try XCTUnwrap(controller.window?.attachedSheet)
        let buttons = descendants(sheet.contentView, of: NSButton.self)
        func press(_ title: String) throws {
            try XCTUnwrap(buttons.first { $0.title == text(title) }).performClick(nil)
        }
        if let password {
            let field = try XCTUnwrap(descendants(sheet.contentView, of: SecretField.self).first)
            field.string = password
            field.controlTextDidChange(Notification(name: NSControl.textDidChangeNotification))
            try press("app.password.open")
        } else {
            try press("app.action.cancel")
        }
        settle()
    }

    private func asked() -> String? {
        let words = descendants(controller.window?.attachedSheet?.contentView, of: Label.self)
        return words.map(\.stringValue).first { $0.contains(".pdf") }
    }

    func testAProtectedFileIsAskedForItsPassword() throws {
        try open("organize", ["a.pdf": 1])
        controller.window?.orderFrontRegardless()
        defer { controller.window?.orderOut(nil) }
        let b = try pdf("b.pdf", password: "secret")
        let c = folder.appendingPathComponent("c.pdf")
        try Data("broken".utf8).write(to: c)
        var told: [String] = []
        workspace.onSkipped = { told.append($0) }
        add([b, c], to: workspace)
        XCTAssertEqual(asked(), text("app.password.title", "b.pdf"))
        try answer("wrong")
        XCTAssertNotNil(asked(), "the question stays")
        XCTAssertEqual(order(), "a1")
        try answer("secret")
        XCTAssertNil(asked())
        XCTAssertEqual(order(), "a1 b1")
        XCTAssertTrue(told.first?.contains("c.pdf") ?? false)
        add([b], to: workspace)
        try answer(nil)
        XCTAssertNil(asked())
        XCTAssertEqual(order(), "a1 b1")
        XCTAssertFalse(workspace.desk.isAdding())
    }

    /// A question that finds another sheet waits for it to go.
    func testAQuestionWaitsForAnotherSheet() throws {
        try open("organize", ["a.pdf": 1])
        let window = try XCTUnwrap(controller.window)
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        let other = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 200, height: 100), styleMask: [.titled], backing: .buffered,
            defer: true)
        other.isReleasedWhenClosed = false
        window.beginSheet(other)
        add([try pdf("b.pdf", password: "secret")], to: workspace)
        XCTAssertTrue(window.attachedSheet === other)
        window.endSheet(other)
        settle { asked() != nil }
        // The file goes, and its question with it.
        workspace.goBack()
        XCTAssertNil(asked())
        XCTAssertNil(workspace.desk.passwordAskedFor())
    }

    func testAnotherToolSeesThePagesInTheirOwnOrder() throws {
        for id in ["extract", "rotate", "split"] {
            try open("organize", ["a.pdf": 6])
            move([4], to: 0)
            XCTAssertEqual(order(), "a5 a1 a2 a3 a4 a6")
            workspace.choose(id)
            let grid = try grid()
            for place in 0..<6 {
                let shown = (grid.item(at: place) as? PageCell)?.pageView.content
                XCTAssertEqual(shown?.page.tile.page, UInt32(place), "\(id): what is seen at place \(place + 1)")
            }
            try select([1])
            XCTAssertEqual(try field().stringValue, "1", id)

            // And back: the document is still as it was left.
            workspace.choose("organize")
            XCTAssertEqual(order(), "a5 a1 a2 a3 a4 a6")
            XCTAssertEqual((try self.grid().item(at: 0) as? PageCell)?.pageView.content?.page.tile.page, 4)
        }
    }

    /// Nothing keeps the files of a window that has closed.
    func testAWindowThatClosesLetsEverythingGo() throws {
        weak var closed: Workspace?
        weak var window: MainWindowController?
        try autoreleasepool {
            try open("organize", ["a.pdf": 2])
            closed = workspace
            window = controller
            controller.window?.close()
            controller = nil
        }
        settle()
        // AppKit lets go of a window some turns later.
        for _ in 0..<200 where window != nil || closed != nil {
            autoreleasepool { _ = RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01)) }
        }
        XCTAssertNil(window)
        XCTAssertNil(closed)
    }

    // MARK: Dragging

    private func drag(_ positions: [Int], source: Any?) throws -> FakeDrag {
        let grid = try grid()
        let owner = try XCTUnwrap(grid.delegate as? PageGridController)
        let drag = FakeDrag([], number: 1)
        drag.draggingSource = source
        drag.draggingPasteboard.writeObjects(
            positions.compactMap { owner.collectionView(grid, pasteboardWriterForItemAt: IndexPath(item: $0, section: 0)) })
        return drag
    }

    /// Through the view, as the system does, and not by calling the delegate.
    func testDraggingShowsTheMarkAndMovesThePages() throws {
        try open("organize", ["a.pdf": 6])
        let grid = try grid()
        let layout = try XCTUnwrap(grid.collectionViewLayout as? DeskLayout)
        let mark = try XCTUnwrap(descendants(grid, of: InsertionMark.self).first)
        let drag = try drag([4, 5], source: grid)
        drag.draggingSourceOperationMask = [.move, .copy]
        let second = layout.grid.frame(1)
        drag.draggingLocation = grid.convert(NSPoint(x: second.minX + 4, y: second.midY), to: nil)
        XCTAssertEqual(grid.draggingEntered(drag), .move)
        XCTAssertEqual(grid.draggingUpdated(drag), .move)
        XCTAssertFalse(mark.isHidden)
        XCTAssertEqual(mark.frame.midX, second.minX + DeskGrid.padding, accuracy: 1)
        XCTAssertTrue(grid.prepareForDragOperation(drag))
        XCTAssertTrue(grid.performDragOperation(drag))
        XCTAssertEqual(order(), "a1 a5 a6 a2 a3 a4")
        grid.draggingEnded(drag)
        XCTAssertTrue(mark.isHidden)
    }

    func testDraggingNearTheEdgeScrolls() throws {
        try open("organize", ["a.pdf": 300])
        let grid = try grid()
        let clip = try XCTUnwrap(grid.enclosingScrollView?.contentView)
        let drag = try drag([0], source: grid)
        // The pointer is still while the pages go by under it.
        func hold(at fraction: CGFloat) -> CGFloat {
            for _ in 0..<10 {
                drag.draggingLocation = clip.convert(NSPoint(x: 200, y: clip.bounds.minY + clip.bounds.height * fraction), to: nil)
                _ = grid.draggingUpdated(drag)
            }
            return clip.bounds.minY
        }
        XCTAssertEqual(hold(at: 0.5), 0)
        let down = hold(at: 0.99)
        XCTAssertGreaterThan(down, 100)
        XCTAssertLessThan(hold(at: 0.1), down)
        XCTAssertEqual(hold(at: 0.5), clip.bounds.minY, "in the middle nothing moves")
    }

    func testDraggingWithOptionCopies() throws {
        try open("organize", ["a.pdf": 3])
        let grid = try grid()
        let drag = try drag([2], source: grid)
        drag.draggingSourceOperationMask = .copy
        let owner = try XCTUnwrap(grid.delegate as? PageGridController)
        XCTAssertTrue(
            owner.collectionView(grid, acceptDrop: drag, indexPath: IndexPath(item: 0, section: 0), dropOperation: .before))
        XCTAssertEqual(order(), "a3 a1 a2 a3")
    }

    func testFilesDroppedAmongThePagesGoThere() throws {
        try open("organize", ["a.pdf": 3])
        let grid = try grid()
        let layout = try XCTUnwrap(grid.collectionViewLayout as? DeskLayout)
        let drag = FakeDrag(try pdfs("b.pdf"), number: 5)
        drag.draggingLocation = grid.convert(
            NSPoint(x: layout.grid.frame(2).minX + 3, y: layout.grid.frame(2).midY), to: nil)
        XCTAssertEqual(grid.draggingEntered(drag), .copy)
        XCTAssertEqual(grid.draggingUpdated(drag), .copy)
        XCTAssertTrue(grid.performDragOperation(drag))
        settle()
        XCTAssertEqual(order(), "a1 a2 b1 a3")
    }

    /// The standard picture of a cell drawn by layers is empty.
    func testThePictureBeingDraggedIsThePage() throws {
        try open("organize", ["a.pdf": 2])
        let grid = try grid()
        let cell = try XCTUnwrap(grid.item(at: 0) as? PageCell)
        let context = try XCTUnwrap(
            CGContext(
                data: nil, width: 20, height: 30, bitsPerComponent: 8, bytesPerRow: 0,
                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
        context.setFillColor(CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1))
        context.fill(CGRect(x: 0, y: 0, width: 20, height: 30))
        cell.pageView.sheet.received(try XCTUnwrap(context.makeImage()))
        cell.pageView.layoutSubtreeIfNeeded()
        let picture = try XCTUnwrap(cell.draggingImageComponents.first?.contents as? NSImage)
        let bitmap = try XCTUnwrap(picture.tiffRepresentation.flatMap(NSBitmapImageRep.init(data:)))
        let middle = try XCTUnwrap(
            bitmap.colorAt(x: bitmap.pixelsWide / 2, y: bitmap.pixelsHigh / 2)?.usingColorSpace(.sRGB))
        XCTAssertGreaterThan(middle.redComponent, 0.9)
        XCTAssertLessThan(middle.greenComponent, 0.2)
    }

    // MARK: Choosing pages

    private func select(_ positions: [Int]) throws {
        let grid = try grid()
        let paths = Set(positions.map { IndexPath(item: $0 - 1, section: 0) })
        grid.selectionIndexPaths = paths
        grid.delegate?.collectionView?(grid, didSelectItemsAt: paths)
    }

    private func row() throws -> OptionRow {
        let rows = descendants(controller.window?.contentView, of: OptionRow.self)
        return try XCTUnwrap(rows.first { ["pages", "ranges"].contains($0.key) })
    }

    private func field() throws -> NSTextField {
        try XCTUnwrap(try row().focus as? NSTextField)
    }

    func testSelectingFillsTheRangeAndTheOtherWayRound() throws {
        for id in ["rotate", "extract", "split"] {
            try open(id, ["a.pdf": 8])
            try select([1, 2, 3, 6])
            XCTAssertEqual(try field().stringValue, "1-3, 6", id)
            let field = try field()
            field.stringValue = "4, 7-"
            let row = try row()
            row.controlTextDidChange(Notification(name: NSControl.textDidChangeNotification, object: field))
            XCTAssertEqual(try selected(), [4, 7, 8], id)
            XCTAssertEqual(field.stringValue, "4, 7-", "what is being typed is not rewritten")
            field.stringValue = "4, 70"
            row.controlTextDidChange(Notification(name: NSControl.textDidChangeNotification, object: field))
            XCTAssertEqual(try selected(), [], id)
            XCTAssertFalse(workspace.desk.canRun())
        }
    }

    func testSpaceAddsAndTakesAwayAPage() throws {
        try open("extract", ["a.pdf": 5])
        try press(NSRightArrowFunctionKey, times: 2)
        XCTAssertEqual(try field().stringValue, "2")
        try press(32)
        XCTAssertEqual(try field().stringValue, "")
        try press(32)
        XCTAssertEqual(try field().stringValue, "2")
        try grid().selectAll(nil)
        XCTAssertEqual(try field().stringValue, "1-5")
    }

    func testOnlyTheChosenPagesTurn() throws {
        try open("rotate", ["a.pdf": 3])
        func angles() throws -> [Int] {
            let grid = try grid()
            return (0..<3).map { (grid.item(at: $0) as? PageCell)?.pageView.sheet.angle ?? -1 }
        }
        XCTAssertEqual(try angles(), [90, 90, 90], "no pages means all")
        try select([2])
        XCTAssertEqual(try angles(), [0, 90, 0])
        workspace.type("pages", "9-")
        XCTAssertEqual(try angles(), [0, 0, 0], "a mistake is not all the pages")
    }

    func testCutsAreShownAndMade() throws {
        try open("split", ["a.pdf": 6])
        func cuts() -> [UInt32] { pages.filter { $0.cut?.isMade == true }.map(\.number) }
        let cell = try XCTUnwrap(try grid().item(at: 3) as? PageCell)
        cell.pageView.content?.toggleCut()
        XCTAssertEqual(try field().stringValue, "1-3, 4-6")
        XCTAssertEqual(cuts(), [4])
        XCTAssertEqual(cell.pageView.content?.page.detail, text("app.pages.part", "2"))
        try select([5])
        controller.dividePages(nil)
        XCTAssertEqual(try field().stringValue, "1-3, 4, 5, 6")

        workspace.choose("every", for: "mode")
        workspace.type("every", "4")
        XCTAssertEqual(cuts(), [5])
        XCTAssertEqual(try selected(), [1, 2, 3, 4, 5, 6])
    }

    private func type(_ typed: String) throws {
        let field = try field()
        field.stringValue = typed
        try row().controlTextDidChange(Notification(name: NSControl.textDidChangeNotification, object: field))
    }

    func testUndoTakesBackTheChoiceAndNeverTheFile() throws {
        for id in ["rotate", "extract", "split"] {
            try open(id, ["a.pdf": 8])
            undo.undo()
            XCTAssertEqual(workspace.files.count, 1, "nothing is chosen yet: \(id)")
            try type("5, 1")
            try type("5, 1-2")
            try select([7])
            XCTAssertEqual(try field().stringValue, "7", id)
            undo.undo()
            // As it was written, and not in order.
            XCTAssertEqual(try field().stringValue, "5, 1-2", id)
            XCTAssertEqual(try selected(), [1, 2, 5], id)
            undo.undo()
            XCTAssertEqual(try field().stringValue, "", "typing is one change: \(id)")
            undo.undo()
            XCTAssertEqual(workspace.files.count, 1, id)
            undo.redo()
            undo.redo()
            XCTAssertEqual(try field().stringValue, "7", id)
            // Typing again after undo is a change of its own.
            try type("3")
            undo.undo()
            try type("4")
            undo.undo()
            XCTAssertEqual(try field().stringValue, "7", id)
        }
    }

    func testCutsComeBackWithUndo() throws {
        try open("split", ["a.pdf": 9])
        func toggleCut(before page: UInt32) { workspace.act { _ = $0.toggleCut(page: page) } }
        try type("1-2, 3-9")
        toggleCut(before: 5)
        XCTAssertEqual(undo.undoActionName, text("app.pages.cut"))
        toggleCut(before: 2)
        XCTAssertEqual(undo.undoActionName, text("app.pages.join"))
        try select([7])
        controller.dividePages(nil)
        let after = ["", "1-2, 3-9", "1-2, 3-5, 6-9", "1-5, 6-9", "7", try field().stringValue]
        for before in after.dropLast().reversed() {
            undo.undo()
            XCTAssertEqual(try field().stringValue, before)
        }
        for next in after.dropFirst() {
            undo.redo()
            XCTAssertEqual(try field().stringValue, next)
        }
    }

    func testTheUndoOfTheChoiceLastsAsLongAsTheChoice() throws {
        try open("split", ["a.pdf": 8])
        try select([1, 2])
        // With "every so many pages" there is nothing to choose, nor to undo.
        workspace.choose("every", for: "mode")
        XCTAssertFalse(undo.canUndo)
        undo.undo()
        XCTAssertEqual(workspace.files.count, 1)
        workspace.choose("ranges", for: "mode")
        XCTAssertTrue(undo.canUndo)

        // The results take the place of the pages, and going back finds them again.
        workspace.start()
        XCTAssertFalse(undo.canUndo, "not after the job")
        settle { workspace.stage == .results }
        workspace.goBack()
        undo.undo()
        XCTAssertEqual(try field().stringValue, "")

        // Another tool has nothing of the one before.
        try select([3])
        workspace.goBack()
        workspace.choose("extract")
        XCTAssertFalse(undo.canUndo)
    }

    /// One click or one rectangle: the button goes down at the first place and up at the last.
    private func pointer(_ places: [NSPoint]) throws {
        let grid = try grid()
        let window = try XCTUnwrap(controller.window)
        let points = places.map { grid.convert($0, to: nil) }
        func event(_ type: NSEvent.EventType, _ place: NSPoint) throws -> NSEvent {
            try XCTUnwrap(
                NSEvent.mouseEvent(
                    with: type, location: place, modifierFlags: [], timestamp: 0,
                    windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
        }
        let target = try XCTUnwrap(window.contentView?.superview?.hitTest(points[0]))
        target.mouseDown(with: try event(.leftMouseDown, points[0]))
        for place in points.dropFirst() { target.mouseDragged(with: try event(.leftMouseDragged, place)) }
        target.mouseUp(with: try event(.leftMouseUp, points[points.count - 1]))
    }

    private func middle(_ position: Int) throws -> NSPoint {
        let path = IndexPath(item: position - 1, section: 0)
        let frame = try XCTUnwrap(try grid().layoutAttributesForItem(at: path)).frame
        return NSPoint(x: frame.midX, y: frame.midY)
    }

    func testOneClickAndOneRectangleAreOneChangeEach() throws {
        try open("extract", ["a.pdf": 8])
        try type("5, 1-2")
        // A click takes away what was selected and then selects: two tellings of one change.
        try pointer([try middle(4)])
        XCTAssertEqual(try field().stringValue, "4")
        // A rectangle from beside the first page, growing over the next ones.
        let beside = NSPoint(x: 8, y: try middle(1).y - 90)
        try pointer([beside, try middle(1), try middle(2), try middle(3)])
        XCTAssertEqual(try field().stringValue, "1-3")
        undo.undo()
        XCTAssertEqual(try field().stringValue, "4")
        undo.undo()
        XCTAssertEqual(try field().stringValue, "5, 1-2")
    }

    func testMoreThanOneFileIsShownOnTheDesk() throws {
        try open("rotate", ["a.pdf": 3])
        XCTAssertNotNil(workspace.desk.pageGrid())
        add(try pdfs("b.pdf"), to: workspace)
        XCTAssertNil(workspace.desk.pageGrid())
        XCTAssertEqual(descendants(controller.window?.contentView, of: DeskCollectionView.self).filter {
            $0.delegate is PageGridController
        }.count, 0)
    }

    // MARK: Long documents

    func testThousandsOfPagesScrollAndChangeQuickly() throws {
        try open("organize", ["a.pdf": 5000])
        let grid = try grid()
        let scroll = try XCTUnwrap(grid.enclosingScrollView)
        var wanted: Set<PreviewRequest> = []
        var slowest = 0.0
        let (start, clock) = (Self.worked(), Date())
        for step in 0..<200 {
            let before = Self.worked()
            grid.scroll(NSPoint(x: 0, y: CGFloat(step) * 1200))
            scroll.layoutSubtreeIfNeeded()
            grid.layoutSubtreeIfNeeded()
            slowest = max(slowest, Self.worked() - before)
            wanted.formUnion(workspace.pictures.wanted)
        }
        let each = (Self.worked() - start) / 200
        let before = Self.worked()
        move([4000, 4001], to: 10)
        controller.window?.layoutIfNeeded()
        let seconds = Date().timeIntervalSince(clock)
        let (change, unit) = (Self.worked() - before, try Self.yardstick())
        print("scrolling 5000 pages: \(each * 1000) ms, slowest \(slowest * 1000) ms; moving two: \(change * 1000) ms; yardstick \(unit * 1000) ms")
        // Here they are a twentieth and a half.
        XCTAssertLessThan(each / unit, 0.6)
        XCTAssertLessThan(change / unit, 5)
        // By the clock too, because it can also wait without working: far more than on a busy computer.
        XCTAssertLessThan(seconds, 30)
        XCTAssertGreaterThan(wanted.count, 1000)
        // Nothing is kept of what went by: only what is in sight at the end is drawn.
        var drawn: Set<Workspace.PageOfFile> = []
        workspace.observe { [workspace] in if $0.contains(.previews) { drawn.formUnion(workspace.drawn) } }
        settle()
        XCTAssertGreaterThan(drawn.count, 0)
        XCTAssertLessThan(drawn.count, 200, "the pages that went by are not all drawn")
    }

    func testAPageIsTheSameImageUntilItIsDrawnAgain() throws {
        try open("organize", ["a.pdf": 3])
        settle()
        let request = try XCTUnwrap(workspace.pictures.wanted.first)
        let image = try XCTUnwrap(workspace.pictures.image(request))
        controller.rotatePagesRight(nil)
        XCTAssertTrue(workspace.pictures.image(request) === image, "it is not sent to the screen again")
        XCTAssertEqual(max(image.width, image.height), Int(request.pixels))
        // While a larger one is not ready, the one there is.
        let larger = PreviewRequest(file: request.file, page: request.page, pixels: 1536)
        XCTAssertEqual(workspace.pictures.image(larger).map { max($0.width, $0.height) < 1536 }, true)
        workspace.pictures.want([larger])
        settle()
        XCTAssertEqual(workspace.pictures.image(larger).map { max($0.width, $0.height) }, 1536)
    }
}
