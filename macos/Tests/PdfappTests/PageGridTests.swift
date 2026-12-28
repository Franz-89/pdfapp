import AppKit
import ImageIO
import PdfappCore
import UniformTypeIdentifiers
import XCTest

@testable import Pdfapp

@MainActor
final class PageGridTests: XCTestCase {
    private var controller: MainWindowController!
    private var service: FakeService!
    private var workspace: Workspace { controller.workspace }

    override func setUp() async throws { UserDefaults.standard.removeObject(forKey: "page-width") }

    override func tearDown() async throws { controller = nil }

    private func open(_ id: String, _ pages: [String: Int], executor: Executor = ImmediateExecutor()) throws {
        service = FakeService()
        for (name, count) in pages { service.documents[name] = FakeService.document(pages: count) }
        let workspace = try makeWorkspace(service, executor: executor)
        controller = MainWindowController(
            workspace: workspace, thumbnails: Thumbnails(service: service, executor: executor))
        workspace.add(pages.keys.sorted().map { URL(fileURLWithPath: "/files/\($0)") })
        while workspace.isChecking { RunLoop.main.run(until: Date().addingTimeInterval(0.01)) }
        workspace.choose(try tool(id))
        controller.window?.layoutIfNeeded()
    }

    private func descendants<T: NSView>(_ view: NSView?, of type: T.Type) -> [T] {
        guard let view else { return [] }
        return view.subviews.flatMap { [$0 as? T].compactMap { $0 } + descendants($0, of: type) }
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

    /// `a1 b2>`: the first page of the first file, the second of the second turned to the right.
    private func order() -> String {
        let turns = [0: "", 90: ">", 180: "v", 270: "<"]
        return (workspace.pageEditor?.pages ?? []).map { page in
            "\("abcd".map(String.init)[page.source])\(page.page + 1)\(turns[page.rotation]!)"
        }.joined(separator: " ")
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

        let undo = try XCTUnwrap(controller.window?.undoManager)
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
        let undo = try XCTUnwrap(controller.window?.undoManager)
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
        return "\(page.number): page \(page.key.page + 1)"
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
        controller.window?.undoManager?.undo()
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
        let undo = try XCTUnwrap(controller.window?.undoManager)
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
        XCTAssertTrue(workspace.canRun, "several files in one are already something new")
        try press(NSRightArrowFunctionKey)
        try press(NSRightArrowFunctionKey, .shift)
        try press(NSDeleteCharacter)
        controller.rotatePagesLeft(nil)
        XCTAssertEqual(order(), "b1< b2 c1")
        XCTAssertEqual(controller.window?.title, counted("app.files", 2))
        controller.start(nil)
        let request = try XCTUnwrap(service.request)
        XCTAssertEqual(request.files.map(\.path), ["/files/b.pdf", "/files/c.pdf"])
        XCTAssertEqual(
            request.options,
            [
                NamedValue(
                    key: "pages",
                    value: .pages(pages: [
                        PageRef(source: 0, page: 0, rotate: 270), PageRef(source: 0, page: 1, rotate: 0),
                        PageRef(source: 1, page: 0, rotate: 0),
                    ]))
            ])

        // During the job nothing changes, not even with undo.
        controller.window?.undoManager?.undo()
        try press(NSDeleteCharacter)
        XCTAssertEqual(order(), "b1< b2 c1")
        service.listener?.fileDone(outcome: outcome("/files/b.pdf", ["/files/b-organized.pdf"]))
        service.listener?.finished(cancelled: false)
        XCTAssertEqual(workspace.stage, .results)

        // Going back finds the pages as they were, with their undo.
        workspace.goBack()
        XCTAssertEqual(order(), "b1< b2 c1")
        controller.window?.undoManager?.undo()
        XCTAssertEqual(order(), "b1 b2 c1")
    }

    func testWithoutChangesThereIsNothingToSave() throws {
        try open("organize", ["a.pdf": 2])
        XCTAssertFalse(workspace.canRun)
        XCTAssertEqual(workspace.whatIsMissing, text("app.pages.unchanged"))
        controller.window?.layoutIfNeeded()
        try grid().selectAll(nil)
        controller.rotatePagesRight(nil)
        XCTAssertTrue(workspace.canRun)
        controller.delete(nil)
        XCTAssertEqual(workspace.whatIsMissing, text("app.pages.none"))
        XCTAssertFalse(workspace.canRun)
        controller.window?.undoManager?.undo()
        controller.resetPages(nil)
        XCTAssertEqual(order(), "a1 a2")
        controller.window?.undoManager?.undo()
        XCTAssertEqual(order(), "a1> a2>")
    }

    func testPagesOfAnotherFileGoWhereAsked() throws {
        try open("organize", ["a.pdf": 3])
        service.documents["new.pdf"] = FakeService.document(pages: 2)
        workspace.add(files("new.pdf", "notes.txt"), at: 1)
        XCTAssertEqual(order(), "a1 b1 b2 a2 a3")
        XCTAssertEqual(try selected(), [2, 3])
        XCTAssertEqual(workspace.files.count, 1, "the file is not one of those on the desk")
        let grid = try grid()
        let label = (grid.item(at: 1) as? PageCell)?.pageView.accessibilityLabel() ?? ""
        XCTAssertTrue(label.contains(text("app.pages.origin", "1", "new.pdf")), label)
        controller.window?.undoManager?.undo()
        XCTAssertEqual(order(), "a1 a2 a3")
        XCTAssertEqual(workspace.pageEditor?.request.files.count, 1)
    }

    func testAProtectedFileIsAskedForItsPassword() throws {
        try open("organize", ["a.pdf": 1])
        service.passwords["b.pdf"] = "secret"
        service.broken = ["c.pdf"]
        var asked: [String] = []
        var told: [String] = []
        workspace.onSkipped = { told.append($0) }
        workspace.onLocked = { [workspace] item, done in
            asked.append(item.name)
            workspace.unlock(item, with: "secret", then: done)
        }
        workspace.add(files("b.pdf", "c.pdf"))
        XCTAssertEqual(order(), "a1 b1")
        XCTAssertEqual(asked, ["b.pdf"])
        XCTAssertTrue(told.first?.contains("c.pdf") ?? false)
        XCTAssertEqual(workspace.pageEditor?.request.files.last?.password, "secret")
        workspace.onLocked = { _, done in done(false) }
        workspace.add(files("b.pdf"))
        XCTAssertEqual(order(), "a1 b1")
        XCTAssertFalse(workspace.isInserting)
    }

    func testAnotherToolSeesThePagesInTheirOwnOrder() throws {
        for id in ["extract", "rotate", "split"] {
            try open("organize", ["a.pdf": 6])
            workspace.pageEditor?.move([4], to: 0)
            XCTAssertEqual(order(), "a5 a1 a2 a3 a4 a6")
            workspace.choose(try tool(id))
            let grid = try grid()
            for place in 0..<6 {
                let shown = (grid.item(at: place) as? PageCell)?.pageView.content
                XCTAssertEqual(shown?.key.page, place, "\(id): what is seen at place \(place + 1)")
            }
            try select([1])
            XCTAssertEqual(try field().stringValue, "1", id)

            // And back: the document is still as it was left.
            workspace.choose(try tool("organize"))
            XCTAssertEqual(order(), "a5 a1 a2 a3 a4 a6")
            XCTAssertEqual((try self.grid().item(at: 0) as? PageCell)?.pageView.content?.key.page, 4)
        }
    }

    func testFilesAddedWhileOthersAreBeingOpenedWait() throws {
        try open("organize", ["a.pdf": 3])
        service.passwords["locked.pdf"] = "secret"
        service.documents["b.pdf"] = FakeService.document(pages: 2)
        var answer: (@MainActor (Bool) -> Void)?
        workspace.onLocked = { answer = $1 }
        workspace.add(files("locked.pdf"), at: 1)
        XCTAssertTrue(workspace.isInserting)
        // Meanwhile: more files, before the third page, which then moves.
        workspace.add(files("b.pdf"), at: 2)
        workspace.add(files("c.pdf"))
        workspace.pageEditor?.move([2], to: 0)
        XCTAssertEqual(order(), "a3 a1 a2")
        let item = try XCTUnwrap(answer)
        item(false)
        XCTAssertEqual(order(), "b1 b2 a3 a1 a2 c1")
        XCTAssertFalse(workspace.isInserting)
    }

    func testThePasswordOfAnInsertedFileGoesWithTheDocument() throws {
        try open("organize", ["a.pdf": 2])
        service.passwords["b.pdf"] = "secret"
        workspace.onLocked = { [workspace] item, done in workspace.unlock(item, with: "secret", then: done) }
        workspace.add(files("b.pdf"))
        weak var editor: PageEditor?
        let inserted = try autoreleasepool {
            editor = workspace.pageEditor
            return try XCTUnwrap(editor?.sources.last)
        }
        XCTAssertEqual(inserted.password, "secret")
        workspace.goBack()
        XCTAssertNotNil(inserted.password, "the document is only put aside")
        autoreleasepool { workspace.remove(Set(workspace.files.map(\.id))) }
        XCTAssertNil(inserted.password)
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        XCTAssertNil(editor, "nothing keeps the document")
        XCTAssertTrue(service.released.contains("/files/b.pdf"))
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
        let drag = FakeDrag(files("b.pdf"), number: 5)
        drag.draggingLocation = grid.convert(
            NSPoint(x: layout.grid.frame(2).minX + 3, y: layout.grid.frame(2).midY), to: nil)
        XCTAssertEqual(grid.draggingEntered(drag), .copy)
        XCTAssertEqual(grid.draggingUpdated(drag), .copy)
        XCTAssertTrue(grid.performDragOperation(drag))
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
        cell.pageView.received(try XCTUnwrap(context.makeImage()))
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
        return try XCTUnwrap(rows.first { if case .pageRange = $0.option.kind { true } else { false } })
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
            XCTAssertFalse(workspace.canRun)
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
        workspace.form?.set("pages", .text(text: "9-"))
        XCTAssertEqual(try angles(), [0, 0, 0], "a mistake is not all the pages")
    }

    func testCutsAreShownAndMade() throws {
        try open("split", ["a.pdf": 6])
        let chooser = try XCTUnwrap(workspace.pageChooser)
        func cuts() -> [Int] { (0..<6).filter(chooser.selection.isCut).map { $0 + 1 } }
        let cell = try XCTUnwrap(try grid().item(at: 3) as? PageCell)
        cell.pageView.content?.cut?.toggle()
        XCTAssertEqual(try field().stringValue, "1-3, 4-6")
        XCTAssertEqual(cuts(), [4])
        XCTAssertEqual(cell.pageView.content?.detail, text("app.pages.part", "2"))
        try select([5])
        controller.dividePages(nil)
        XCTAssertEqual(try field().stringValue, "1-3, 4, 5, 6")

        workspace.form?.set("mode", .text(text: "every"))
        workspace.form?.set("every", .number(number: 4))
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
            let undo = try XCTUnwrap(controller.window?.undoManager)
            undo.undo()
            XCTAssertEqual(workspace.files.count, 1, "nothing is chosen yet: \(id)")
            try type("5, 1")
            try type("5, 1-2")
            try select([7])
            XCTAssertEqual(try field().stringValue, "7", id)
            workspace.currentUndo.undo()
            // As it was written, and not in order.
            XCTAssertEqual(try field().stringValue, "5, 1-2", id)
            XCTAssertEqual(try selected(), [1, 2, 5], id)
            workspace.currentUndo.undo()
            XCTAssertEqual(try field().stringValue, "", "typing is one change: \(id)")
            workspace.currentUndo.undo()
            XCTAssertEqual(workspace.files.count, 1, id)
            workspace.currentUndo.redo()
            workspace.currentUndo.redo()
            XCTAssertEqual(try field().stringValue, "7", id)
            // Typing again after undo is a change of its own.
            try type("3")
            workspace.currentUndo.undo()
            try type("4")
            workspace.currentUndo.undo()
            XCTAssertEqual(try field().stringValue, "7", id)
        }
    }

    func testCutsComeBackWithUndo() throws {
        try open("split", ["a.pdf": 9])
        let chooser = try XCTUnwrap(workspace.pageChooser)
        try type("1-2, 3-9")
        chooser.toggleCut(before: 5)
        XCTAssertEqual(workspace.currentUndo.undoActionName, text("app.pages.cut"))
        chooser.toggleCut(before: 2)
        XCTAssertEqual(workspace.currentUndo.undoActionName, text("app.pages.join"))
        try select([7])
        controller.dividePages(nil)
        let after = ["", "1-2, 3-9", "1-2, 3-5, 6-9", "1-5, 6-9", "7", try field().stringValue]
        for before in after.dropLast().reversed() {
            workspace.currentUndo.undo()
            XCTAssertEqual(try field().stringValue, before)
        }
        for next in after.dropFirst() {
            workspace.currentUndo.redo()
            XCTAssertEqual(try field().stringValue, next)
        }
    }

    func testTheUndoOfTheChoiceLastsAsLongAsTheChoice() throws {
        try open("split", ["a.pdf": 8])
        try select([1, 2])
        // With "every so many pages" there is nothing to choose, nor to undo.
        workspace.form?.set("mode", .text(text: "every"))
        XCTAssertFalse(workspace.currentUndo.canUndo)
        workspace.currentUndo.undo()
        XCTAssertEqual(workspace.files.count, 1)
        workspace.form?.set("mode", .text(text: "ranges"))
        XCTAssertTrue(workspace.currentUndo.canUndo)

        // The results take the place of the pages, and going back finds them again.
        workspace.start()
        XCTAssertFalse(workspace.currentUndo.canUndo, "not after the job")
        service.listener?.fileDone(outcome: outcome("/files/a.pdf", ["/files/a 1.pdf"]))
        service.listener?.finished(cancelled: false)
        XCTAssertEqual(workspace.stage, .results)
        workspace.goBack()
        workspace.currentUndo.undo()
        XCTAssertEqual(try field().stringValue, "")

        // Another tool has nothing of the one before.
        try select([3])
        workspace.goBack()
        workspace.choose(try tool("extract"))
        XCTAssertFalse(workspace.currentUndo.canUndo)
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
        workspace.currentUndo.undo()
        XCTAssertEqual(try field().stringValue, "4")
        workspace.currentUndo.undo()
        XCTAssertEqual(try field().stringValue, "5, 1-2")
    }

    func testMoreThanOneFileIsShownOnTheDesk() throws {
        try open("rotate", ["a.pdf": 3])
        XCTAssertNotNil(workspace.pageChooser)
        workspace.add(files("b.pdf"))
        XCTAssertNil(workspace.pageChooser)
        XCTAssertEqual(descendants(controller.window?.contentView, of: DeskCollectionView.self).filter {
            $0.delegate is PageGridController
        }.count, 0)
    }

    // MARK: Long documents

    func testThousandsOfPagesScrollAndChangeQuickly() throws {
        try open("organize", ["a.pdf": 5000], executor: QueueExecutor())
        let grid = try grid()
        let scroll = try XCTUnwrap(grid.enclosingScrollView)
        var slowest = 0.0
        let start = Date()
        for step in 0..<200 {
            let before = Date()
            grid.scroll(NSPoint(x: 0, y: CGFloat(step) * 1200))
            scroll.layoutSubtreeIfNeeded()
            grid.layoutSubtreeIfNeeded()
            slowest = max(slowest, Date().timeIntervalSince(before))
        }
        let each = Date().timeIntervalSince(start) / 200
        let before = Date()
        workspace.pageEditor?.move([4000, 4001], to: 10)
        controller.window?.layoutIfNeeded()
        let change = Date().timeIntervalSince(before)
        print("scrolling 5000 pages: \(each * 1000) ms, slowest \(slowest * 1000) ms; moving two: \(change * 1000) ms")
        XCTAssertLessThan(each, 0.03)
        XCTAssertLessThan(change, 1)
        XCTAssertLessThan(service.renders, 3000, "the pages that went by are not all drawn")
    }

    func testPreviewsNoLongerWantedAreGivenUp() {
        let service = FakeService()
        let previews = PagePreviews(service: service, executor: ImmediateExecutor())
        let item = DocumentItem(url: files("a.pdf")[0])
        let keys = (0..<5).map { PagePreviews.Key(file: item.id, version: 0, page: $0, pixels: 256) }
        var ready: [Int] = []
        previews.onReady = { ready.append($0.page) }
        previews.want(keys.map { ($0, item) })
        XCTAssertEqual(ready.sorted(), [0, 1, 2, 3, 4])
        previews.want(keys.map { ($0, item) })
        XCTAssertEqual(service.renders, 5, "what is there is not drawn again")
        XCTAssertNotNil(previews.image(PagePreviews.Key(file: item.id, version: 0, page: 2, pixels: 1024)))
    }
}

// MARK: Photos

@MainActor
final class PhotoTests: XCTestCase {
    /// 60 by 40, red on the left and blue on the right, to be shown turned by `orientation`.
    private func makeHeic(_ url: URL, orientation: Int) throws {
        let context = try XCTUnwrap(
            CGContext(
                data: nil, width: 60, height: 40, bitsPerComponent: 8, bytesPerRow: 0,
                space: CGColorSpace(name: CGColorSpace.displayP3)!,
                bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
        context.setFillColor(CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1))
        context.fill(CGRect(x: 0, y: 0, width: 30, height: 40))
        context.setFillColor(CGColor(srgbRed: 0, green: 0, blue: 1, alpha: 1))
        context.fill(CGRect(x: 30, y: 0, width: 30, height: 40))
        let type = UTType.heic.identifier as CFString
        guard let destination = CGImageDestinationCreateWithURL(url as CFURL, type, 1, nil) else {
            throw XCTSkip("this computer cannot write HEIC")
        }
        let place: [CFString: Any] = [kCGImagePropertyGPSLatitude: 45.0, kCGImagePropertyGPSLatitudeRef: "N"]
        CGImageDestinationAddImage(
            destination, try XCTUnwrap(context.makeImage()),
            [kCGImagePropertyOrientation: orientation, kCGImagePropertyGPSDictionary: place] as CFDictionary)
        guard CGImageDestinationFinalize(destination) else { throw XCTSkip("this computer cannot write HEIC") }
    }

    private func leftovers() throws -> [String] {
        try FileManager.default.contentsOfDirectory(atPath: NSTemporaryDirectory())
            .filter { $0.hasPrefix("pdfapp-private-\(getpid())-") }
    }

    func testAPhotoBecomesAJpegThatLooksTheSame() throws {
        let folder = try temporaryFolder()
        let photo = folder.appendingPathComponent("IMG è 1.HEIC")
        try makeHeic(photo, orientation: 6)
        let out = try temporaryFolder()
        let jpeg = try Photos.convert(photo, to: out)
        XCTAssertEqual(jpeg.lastPathComponent, "IMG è 1.jpg")

        let source = try XCTUnwrap(CGImageSourceCreateWithURL(jpeg as CFURL, nil))
        XCTAssertEqual(CGImageSourceGetType(source) as String?, UTType.jpeg.identifier)
        let properties = try XCTUnwrap(CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any])
        XCTAssertNil(properties[kCGImagePropertyGPSDictionary], "where it was taken stays private")
        // As it is seen: standing, with the red above.
        let options = [
            kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: 60,
        ] as [CFString: Any]
        let image = try XCTUnwrap(CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary))
        XCTAssertEqual([image.width, image.height], [40, 60])
        let bitmap = NSBitmapImageRep(cgImage: image)
        let (top, bottom) = (
            try XCTUnwrap(bitmap.colorAt(x: 20, y: 10)?.usingColorSpace(.sRGB)),
            try XCTUnwrap(bitmap.colorAt(x: 20, y: 50)?.usingColorSpace(.sRGB))
        )
        XCTAssertGreaterThan(top.redComponent, 0.9)
        XCTAssertLessThan(top.blueComponent, 0.3)
        XCTAssertGreaterThan(bottom.blueComponent, 0.9)
    }

    func testTheJobGetsJpegsAndTheResultGoesNextToThePhoto() throws {
        let folder = try temporaryFolder()
        let photo = folder.appendingPathComponent("IMG_1.heic")
        try makeHeic(photo, orientation: 1)
        let service = FakeService()
        let workspace = try makeWorkspace(service)
        workspace.add([photo])
        XCTAssertEqual(workspace.offeredTools.map(\.id), ["merge", "images-to-pdf"])
        workspace.choose(try tool("images-to-pdf"))
        workspace.start()
        let request = try XCTUnwrap(service.request)
        let sent = URL(fileURLWithPath: request.files[0].path)
        XCTAssertEqual(sent.lastPathComponent, "IMG_1.jpg")
        XCTAssertEqual(request.destination, folder.path)
        XCTAssertTrue(FileManager.default.fileExists(atPath: sent.path))
        let private_ = sent.deletingLastPathComponent().deletingLastPathComponent()
        let permissions = try FileManager.default.attributesOfItem(atPath: private_.path)[.posixPermissions] as? Int
        XCTAssertEqual(permissions, 0o700)

        // People read the name of the photo, not of the file made from it.
        service.listener?.fileDone(outcome: outcome(sent.path, failure: someFailure))
        service.listener?.finished(cancelled: false)
        XCTAssertEqual(workspace.summary?.problems.map(\.file), ["IMG_1.heic"])
        XCTAssertFalse(FileManager.default.fileExists(atPath: private_.path))
        XCTAssertEqual(try leftovers(), [])
    }

    func testAPhotoThatCannotBeReadStopsTheStartAndLeavesNothing() throws {
        let folder = try temporaryFolder()
        let (good, bad) = (folder.appendingPathComponent("good.heic"), folder.appendingPathComponent("bad.heic"))
        try makeHeic(good, orientation: 1)
        try makeHeic(bad, orientation: 1)
        let service = FakeService()
        let workspace = try makeWorkspace(service)
        workspace.add([good, bad])
        workspace.choose(try tool("images-to-pdf"))
        try Data("no".utf8).write(to: bad)
        workspace.start()
        XCTAssertNil(service.request)
        XCTAssertEqual(workspace.stage, .options)
        XCTAssertTrue(workspace.startFailure?.contains("bad.heic") ?? false)
        XCTAssertEqual(try leftovers(), [])
    }

    func testFoldersOfProgramsThatAreGoneAreRemoved() throws {
        let parent = try temporaryFolder()
        func make(_ name: String) throws -> URL {
            let url = parent.appendingPathComponent(name)
            try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
            return url
        }
        // No process has a number this high.
        let old = try make("pdfapp-private-99999999-x")
        let running = try make("pdfapp-private-\(getppid())-x")
        let other = try make("something else")
        PrivateFolder.sweep(parent)
        XCTAssertFalse(FileManager.default.fileExists(atPath: old.path))
        XCTAssertTrue(FileManager.default.fileExists(atPath: running.path))
        XCTAssertTrue(FileManager.default.fileExists(atPath: other.path))
    }
}
