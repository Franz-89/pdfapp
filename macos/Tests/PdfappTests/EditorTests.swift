import AppKit
import PdfappCore
import XCTest

@testable import Pdfapp

@MainActor
final class EditorTests: EditorTestCase {
    func testThePageIsInTheMiddle() throws {
        try open(try contract())
        let page = try XCTUnwrap(canvas.frameShown?.pages.first)
        let clip = controller.editor.scroll.contentView
        XCTAssertEqual(page.place.left, canvas.bounds.width - page.place.right, accuracy: 1)
        XCTAssertEqual(clip.bounds.origin, .zero, "\(clip.contentInsets) \(clip.frame) \(canvas.frame) \(clip.documentRect)")
        XCTAssertEqual(canvas.shift, .zero)
        XCTAssertEqual(controller.window?.title, "contract.pdf")
    }

    func testAShapeIsMadeMovedAndTakenBack() throws {
        try open(try pdf("contract.pdf", pages: 3))
        XCTAssertTrue(controller.window?.firstResponder === canvas, "the keys go to the pages at once")
        XCTAssertFalse(workspace.desk.canRun())
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        XCTAssertEqual(objects.count, 1)
        assertEqual(try box(objects[0]), CGRect(x: 100, y: 100, width: 100, height: 60))
        settle()
        XCTAssertTrue(workspace.desk.canRun(), workspace.desk.needs() ?? "nothing is missing")
        XCTAssertTrue(controller.window?.isDocumentEdited == true)

        // By its side: what is inside an empty rectangle can be reached.
        try drag(0, from: CGPoint(x: 100, y: 115), to: CGPoint(x: 150, y: 185), .command)
        assertEqual(try box(objects[0]), CGRect(x: 150, y: 170, width: 100, height: 60))
        try press(.rightArrow)
        try press(.downArrow, .shift)
        assertEqual(try box(objects[0]), CGRect(x: 151, y: 180, width: 100, height: 60))

        let undo = try XCTUnwrap(controller.window?.undoManager)
        XCTAssertTrue(undo.canUndo)
        undo.undo()
        undo.undo()
        assertEqual(try box(objects[0]), CGRect(x: 100, y: 100, width: 100, height: 60))
        undo.undo()
        XCTAssertEqual(objects.count, 0)
        XCTAssertFalse(undo.canUndo)
        undo.redo()
        XCTAssertEqual(objects.count, 1)
    }

    // MARK: The pointer

    func testDraggingPaintsOnlyWhatChanges() throws {
        try open(try contract())
        try make(.rectangle, from: CGPoint(x: 400, y: 500), to: CGPoint(x: 440, y: 530))
        settleSharp()
        canvas.refresh()
        XCTAssertEqual(canvas.pages.painted, 0, "nothing has changed")
        let from = try place(0, 400, 508)
        try send(try mouse(.leftMouseDown, from))
        try send(try mouse(.leftMouseDragged, NSPoint(x: from.x + 9, y: from.y)))
        XCTAssertTrue(editor.isDragging())
        XCTAssertGreaterThan(canvas.pages.painted, 0)
        XCTAssertLessThanOrEqual(canvas.pages.painted, 4, "a small thing is on four squares at most")
        try send(try mouse(.leftMouseUp, NSPoint(x: from.x + 9, y: from.y)))
        XCTAssertFalse(editor.isDragging())
    }

    func testEscapeAndLeavingTheWindowGiveUpADrag() throws {
        try open(try contract())
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        let before = try box(objects[0])
        for giveUp in [{ try self.press("\u{1b}", code: 53) }, { self.controller.windowDidResignKey(Notification(name: NSWindow.didResignKeyNotification)) }] {
            let from = try place(0, 100, 115)
            try send(try mouse(.leftMouseDown, from))
            try send(try mouse(.leftMouseDragged, NSPoint(x: from.x + 60, y: from.y)))
            XCTAssertTrue(editor.isDragging())
            try giveUp()
            XCTAssertFalse(editor.isDragging())
            try send(try mouse(.leftMouseUp, NSPoint(x: from.x + 60, y: from.y)))
            assertEqual(try box(objects[0]), before)
        }
    }

    func testShiftMakesASquareAndTheHandlesResize() throws {
        try open(try contract())
        choose(.ellipse)
        try drag(0, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 220, y: 150), .shift)
        let round = try box(objects[0])
        XCTAssertEqual(round.width, round.height, accuracy: 0.1)
        // By the corner. ⌘ leaves out the guides.
        try drag(0, from: CGPoint(x: round.maxX, y: round.maxY), to: CGPoint(x: 300, y: 250), .command)
        assertEqual(try box(objects[0]), CGRect(x: 100, y: 100, width: 200, height: 150))
    }

    func testTheShapeOfThePointer() throws {
        try open(try contract())
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 200))
        func cursor(_ x: CGFloat, _ y: CGFloat) throws -> NSCursor {
            canvas.cursor(EditorPoint(canvas.convert(try place(0, x, y), from: nil)))
        }
        XCTAssertEqual(try cursor(200, 150), .resizeLeftRight)
        XCTAssertEqual(try cursor(150, 100), .resizeUpDown)
        XCTAssertEqual(try cursor(100, 125), .openHand)
        XCTAssertEqual(try cursor(400, 400), .arrow)
        choose(.line)
        XCTAssertEqual(try cursor(400, 400), .crosshair)
    }

    // MARK: Scrolling and zoom

    func testScrollingWithTheBarsAndByTheEditor() throws {
        try open(try contract())
        let clip = controller.editor.scroll.contentView
        clip.scroll(to: NSPoint(x: clip.bounds.minX, y: 300))
        XCTAssertEqual(try XCTUnwrap(canvas.frameShown).scroll.y, 300, accuracy: 0.01)
        // With nothing selected the keys scroll, and the bars follow.
        try press(.end)
        XCTAssertGreaterThan(clip.bounds.minY, 600)
        XCTAssertEqual(clip.bounds.minY, try XCTUnwrap(canvas.frameShown).scroll.y, accuracy: 0.01)
        try press(.home)
        XCTAssertEqual(clip.bounds.minY, 0, accuracy: 0.01)
        XCTAssertEqual(canvas.shift, .zero)
    }

    private func wheel(_ x: Int32, _ y: Int32, _ held: CGEventFlags = []) throws {
        let event = try XCTUnwrap(
            CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2, wheel1: y, wheel2: x, wheel3: 0))
        event.flags = held
        // What scrolls does it a little at a time: what follows waits for it.
        canvas.scrollWheel(with: try XCTUnwrap(NSEvent(cgEvent: event)))
    }

    func testTheWheel() throws {
        try open(try contract())
        try wheel(0, -200)
        settle { self.canvas.frameShown!.scroll.y > 50 }
        let before = try XCTUnwrap(canvas.frameShown).zoom
        try wheel(0, 60, .maskCommand)
        settle { self.canvas.frameShown!.zoom > before }
        settle { !self.canvas.isZooming }

        // Two pages stand up and the one in the middle lies down: it is wider than the window.
        canvas.run(.fitWidth)
        workspace.edit { $0.goTo(page: 1) }
        XCTAssertEqual(try XCTUnwrap(canvas.frameShown).isFitted, true)
        try wheel(-120, 0)
        // A hand that goes clearly sideways.
        settle { !self.canvas.frameShown!.isFitted }
    }

    func testDraggingPastTheEdgeScrolls() throws {
        try open(try contract())
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        let from = try place(0, 100, 115)
        try send(try mouse(.leftMouseDown, from))
        let below = canvas.convert(NSPoint(x: 100, y: canvas.bounds.maxY + 30), to: nil)
        try send(try mouse(.leftMouseDragged, below))
        for _ in 0..<20 { canvas.scrollWhileDragging(1.0 / 60) }
        XCTAssertGreaterThan(try XCTUnwrap(canvas.frameShown).scroll.y, 10)
        try send(try mouse(.leftMouseUp, below))
        XCTAssertEqual(objects.count, 1)
    }

    func testZoomStretchesAndThenIsSharp() throws {
        try open(try contract())
        settleSharp()
        let before = try XCTUnwrap(canvas.pages.squares(of: 0)).size
        let middle = EditorPoint(x: canvas.bounds.midX, y: canvas.bounds.midY)
        for _ in 0..<10 { canvas.zoom { $0.zoomBy(factor: 1.03, around: middle) } }
        XCTAssertTrue(canvas.isZooming)
        XCTAssertEqual(canvas.pages.squares(of: 0)?.size, before, "what is painted is only made larger")
        settle { !self.canvas.isZooming }
        let after = try XCTUnwrap(canvas.pages.squares(of: 0)).size
        let frame = try XCTUnwrap(canvas.frameShown)
        let shown = try XCTUnwrap(frame.pages.first).place.cgRect.width * canvas.pixels
        XCTAssertEqual(after.width, shown, accuracy: 1)
        XCTAssertEqual(editor.zoomWords(), "\(Int((frame.zoom * 100).rounded()))%")
    }

    func testTheBarBelow() throws {
        try open(try contract(pages: 12))
        let bar = try XCTUnwrap(descendants(controller.editor.view, of: EditorBar.self).first)
        let buttons = descendants(bar, of: NSButton.self)
        let zoom = try XCTUnwrap(buttons.first { $0 is NSPopUpButton } as? NSPopUpButton)
        let before = try XCTUnwrap(canvas.frameShown).zoom
        try XCTUnwrap(buttons.first { $0.accessibilityLabel() == text("app.editor.command.zoom-in") }).performClick(nil)
        XCTAssertGreaterThan(try XCTUnwrap(canvas.frameShown).zoom, before)
        XCTAssertEqual(zoom.item(at: 0)?.title, editor.zoomWords())
        zoom.menu?.delegate?.menuNeedsUpdate?(zoom.menu!)
        let half = try XCTUnwrap(zoom.itemArray.first { $0.title == "50%" })
        NSApp.sendAction(try XCTUnwrap(half.action), to: half.target, from: half)
        XCTAssertEqual(try XCTUnwrap(canvas.frameShown).zoom, 0.5)

        try XCTUnwrap(buttons.first { $0.title == editor.pageWords() }).performClick(nil)
        let field = try XCTUnwrap(descendants(bar, of: NSTextField.self).first { $0.isEditable && !$0.isHidden })
        field.stringValue = "7"
        let fieldEditor = try XCTUnwrap(field.currentEditor() as? NSTextView)
        XCTAssertTrue(bar.control(field, textView: fieldEditor, doCommandBy: #selector(NSResponder.insertNewline(_:))))
        let frame = try XCTUnwrap(canvas.frameShown)
        XCTAssertTrue(frame.pages.contains { $0.page == 6 && $0.place.top < 40 })
        XCTAssertTrue(controller.window?.firstResponder === canvas)
        XCTAssertTrue(field.isHidden)
    }

    // MARK: Keys, menus, clipboard

    func testTabGoesThroughTheObjectsAndThenOut() throws {
        try open(try contract())
        for y in [100.0, 200, 300] { try make(.rectangle, from: CGPoint(x: 100, y: y), to: CGPoint(x: 160, y: y + 40)) }
        try press("\u{1b}", code: 53)
        XCTAssertFalse(objects.contains(where: \.isSelected))
        for index in 0..<3 {
            try press("\t", code: 48)
            XCTAssertEqual(objects.map(\.isSelected), (0..<3).map { $0 == index })
        }
        // Then the lines of the document on that page, one by one.
        let lines = editor.objects().filter { !$0.isAdded && $0.page == 0 }.map(\.id)
        XCTAssertGreaterThan(lines.count, 20)
        for id in lines {
            try press("\t", code: 48)
            XCTAssertEqual(editor.selected(), [id])
        }
        try press("\t", code: 48)
        XCTAssertFalse(controller.window?.firstResponder === canvas, "out of the pages")
    }

    func testTheMenuOfTheRightButton() throws {
        try open(try contract())
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        try press("\u{1b}", code: 53)
        let at = try mouse(.rightMouseDown, try place(0, 100, 115))
        let menu = try XCTUnwrap(canvas.menu(for: at))
        XCTAssertTrue(objects[0].isSelected)
        let duplicate = try XCTUnwrap(menu.items.first { $0.title == text("app.editor.did.duplicate") })
        canvas.runItem(duplicate)
        XCTAssertEqual(objects.count, 2)
        // On an empty place there is nothing to delete.
        let empty = try XCTUnwrap(canvas.menu(for: try mouse(.rightMouseDown, try place(0, 450, 500))))
        XCTAssertFalse(empty.items.contains { $0.title == text("app.menu.remove") })
        XCTAssertTrue(canvas.accessibilityPerformShowMenu())
        XCTAssertNotNil(Unseen.menu)
    }

    func testCopyingToAnotherDocument() throws {
        try open(try contract())
        try make(.ellipse, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        canvas.copy(nil)
        XCTAssertNotNil(ObjectClipboard.board.string(forType: .string))
        settle { ObjectClipboard.board.data(forType: ObjectClipboard.type) != nil }
        let first = controller!
        try open(try contract("other.pdf"))
        canvas.paste(nil)
        settle { self.objects.count == 1 }
        assertEqual(try box(objects[0]), CGRect(x: 100, y: 100, width: 100, height: 60))
        canvas.cut(nil)
        XCTAssertEqual(objects.count, 0)
        XCTAssertEqual(first.workspace.canvas.objects().added.count, 1)
        first.window?.orderOut(nil)
    }

    func testTheMenuBarIsThatOfTheEditor() throws {
        MainMenu.install()
        defer { NSApp.mainMenu = nil }
        try open(try contract())
        controller.windowDidBecomeMain(Notification(name: NSWindow.didBecomeMainNotification))
        func all(_ menu: NSMenu) -> [NSMenuItem] { menu.items.flatMap { [$0] + ($0.submenu.map(all) ?? []) } }
        func keys() throws -> [String] {
            all(try XCTUnwrap(NSApp.mainMenu)).filter { !$0.keyEquivalent.isEmpty && !$0.isHidden }
                .map { "\($0.keyEquivalentModifierMask.rawValue) \($0.keyEquivalent)" }
        }
        XCTAssertEqual(try keys().count, Set(try keys()).count, "two entries have the same key")
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        let duplicate = try XCTUnwrap(all(NSApp.mainMenu!).first { $0.keyEquivalent == "d" })
        XCTAssertTrue(controller.validateMenuItem(duplicate))
        controller.runEditorItem(duplicate)
        XCTAssertEqual(objects.count, 2)
        let whole = try XCTUnwrap(all(NSApp.mainMenu!).first { $0.keyEquivalent == "1" })
        controller.runEditorItem(whole)
        XCTAssertTrue(controller.validateMenuItem(whole))
        XCTAssertEqual(whole.state, .on)
        XCTAssertNotNil(all(NSApp.mainMenu!).first { $0.keyEquivalent == "s" })

        // Back at the tools the usual ones are there again.
        workspace.goBack()
        XCTAssertEqual(try keys().count, Set(try keys()).count)
        XCTAssertNotNil(all(NSApp.mainMenu!).first { $0.action == #selector(MainWindowController.rotatePagesLeft) })
    }

    // MARK: The panel

    private var panel: NSView { controller.window!.contentView! }

    private func number(_ property: String) throws -> NSComboBox {
        try XCTUnwrap(descendants(panel, of: NSComboBox.self).first { $0.accessibilityLabel() == text(property) })
    }

    func testTheProperties() throws {
        try open(try contract())
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        let rows = descendants(panel, of: ColorRow.self)
        XCTAssertEqual(rows.map { $0.accessibilityLabel() }, [text("app.editor.property.border"), text("app.editor.property.fill")])
        let yellow = try XCTUnwrap(descendants(rows[1], of: Swatch.self).first { $0.accessibilityLabel() == text("app.editor.color.yellow") })
        yellow.performClick(nil)
        XCTAssertEqual(yellow.state, .on)
        XCTAssertTrue(controller.window?.firstResponder === canvas, "the keys go back to the pages")
        XCTAssertTrue(descendants(panel, of: Swatch.self).contains(yellow), "the control in use stays")

        let width = try number("app.editor.property.width")
        let row = try XCTUnwrap(width.delegate as? PropertyRow)
        func type(_ typed: String) {
            controller.window?.makeFirstResponder(width)
            width.stringValue = typed
            row.controlTextDidChange(Notification(name: NSControl.textDidChangeNotification, object: width))
            _ = row.control(width, textView: NSTextView(), doCommandBy: #selector(NSResponder.insertNewline(_:)))
        }
        type("4,5")
        XCTAssertEqual(editor.typedNumber(property: .width, typed: width.stringValue), .width(points: 4.5))
        let before = width.stringValue
        type("wide")
        XCTAssertEqual(width.stringValue, before, "what is not a number is put back")

        // Different things together.
        try make(.line, from: CGPoint(x: 300, y: 300), to: CGPoint(x: 400, y: 300))
        canvas.run(.selectAll)
        XCTAssertEqual(try number("app.editor.property.width").placeholderString, text("app.editor.mixed"))
        controller.window?.undoManager?.undo()
        controller.window?.undoManager?.undo()
        controller.window?.undoManager?.undo()
        XCTAssertEqual(objects.count, 1, "each change of the panel is a step")
    }

    func testAnyColourWithThePanelOfTheSystem() throws {
        try open(try contract())
        try make(.line, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        let row = try XCTUnwrap(descendants(panel, of: ColorRow.self).first)
        try XCTUnwrap(descendants(row, of: NSButton.self).first { $0.title == text("app.editor.color.other") }).performClick(nil)
        let picker = NSColorPanel.shared
        XCTAssertTrue(picker.isVisible)
        for red in [0.1, 0.4, 0.8] {
            picker.color = NSColor(srgbRed: red, green: 0.2, blue: 0.3, alpha: 1)
            ColorPicker.shared.picked(picker)
        }
        guard case .color(let color, _, _)? = editor.panel()?.fields.first?.control else { return XCTFail("no colour") }
        XCTAssertEqual(color, EditorColor(red: 204, green: 51, blue: 77))
        canvas.run(.escape)
        XCTAssertFalse(picker.isVisible, "nothing has that colour any more")
        controller.window?.undoManager?.undo()
        XCTAssertEqual(objects.count, 1)
    }

    func testTheToolsOfTheBar() throws {
        try open(try contract())
        let groups = editor.tools()
        XCTAssertEqual(groups.flatMap(\.tools).map(\.tool), [.select, .text, .image, .highlight, .rectangle, .ellipse, .line, .arrow, .ink, .signature])
        XCTAssertNotNil(groups.first { $0.tools.count > 1 }?.label, "the shapes are under one button")
        for tool in EditorToolbar.symbols {
            XCTAssertNotNil(NSImage(systemSymbolName: tool.value, accessibilityDescription: nil), "\(tool)")
        }
        choose(.arrow)
        XCTAssertEqual(editor.tools().flatMap(\.tools).first(where: \.isChosen)?.tool, .arrow)
        // Without the pointer: in the middle of what is in sight.
        canvas.run(.insert)
        XCTAssertEqual(objects.count, 1)
        XCTAssertEqual(editor.tools().first?.tools.first?.isChosen, true)
    }

    // MARK: Saving, and leaving

    private var strip: ResultStrip { descendants(controller.editor.view, of: ResultStrip.self)[0] }

    func testSavingTwiceMakesTwoFiles() throws {
        try open(try contract())
        XCTAssertTrue(strip.isHidden)
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        let first = try save()
        XCTAssertFalse(strip.isHidden)
        XCTAssertFalse(controller.window!.isDocumentEdited)
        XCTAssertTrue(controller.editor.view.window != nil, "the pages stay")
        XCTAssertTrue(workspace.desk.canRun(), "it can be saved again")
        let button = controller.window?.toolbar?.items.first { $0.itemIdentifier == .editorSave }?.view as? NSButton
        XCTAssertEqual(button?.isEnabled, true)
        try make(.ellipse, from: CGPoint(x: 300, y: 100), to: CGPoint(x: 400, y: 160))
        XCTAssertTrue(controller.window!.isDocumentEdited)
        workspace.start()
        settle { self.workspace.stage == .results && self.workspace.desk.summary()?.created.first != first.path }
        let second = try XCTUnwrap(workspace.desk.summary()?.created.first)
        XCTAssertTrue(FileManager.default.fileExists(atPath: first.path) && FileManager.default.fileExists(atPath: second))
        let close = try XCTUnwrap(descendants(strip, of: NSButton.self).first { $0.accessibilityLabel() == text("app.menu.close") })
        close.performClick(nil)
        XCTAssertTrue(strip.isHidden)
        XCTAssertEqual(objects.count, 2)
    }

    private func answer(_ key: String) throws {
        let sheet = try XCTUnwrap(controller.window?.attachedSheet, "no question")
        try XCTUnwrap(descendants(sheet.contentView, of: NSButton.self).first { $0.title == text(key) }).performClick(nil)
        settle { sheet !== self.controller.window?.attachedSheet }
    }

    func testClosingAsksOnce() throws {
        try open(try contract())
        let window = try XCTUnwrap(controller.window)
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        XCTAssertFalse(controller.windowShouldClose(window))
        XCTAssertFalse(controller.windowShouldClose(window), "one question at a time")
        try answer("app.action.cancel")
        XCTAssertNil(window.attachedSheet)
        XCTAssertTrue(window.isVisible)
        XCTAssertEqual(objects.count, 1)

        XCTAssertFalse(controller.windowShouldClose(window))
        try answer("app.editor.unsaved.save")
        settle { !window.isVisible }
        let saved = try FileManager.default.contentsOfDirectory(atPath: folder.path).filter { $0.hasSuffix(".pdf") }
        XCTAssertEqual(saved.count, 2)
    }

    func testClosingWithoutSaving() throws {
        try open(try contract())
        let window = try XCTUnwrap(controller.window)
        XCTAssertTrue(controller.windowShouldClose(window), "nothing to ask")
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        XCTAssertFalse(controller.windowShouldClose(window))
        try answer("app.editor.unsaved.discard")
        settle { !window.isVisible }
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: folder.path).filter { $0.hasSuffix(".pdf") }.count, 1)
    }

    func testGoingBackToTheToolsLosesNothing() throws {
        try open(try contract())
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        workspace.goBack()
        XCTAssertNil(controller.editor.view.window)
        XCTAssertNil(controller.window?.attachedSheet)
        XCTAssertFalse(controller.window?.toolbar === controller.editorBar.toolbar)
        workspace.choose("edit")
        show(controller)
        XCTAssertNotNil(controller.editor.view.window)
        XCTAssertEqual(objects.count, 1)
        XCTAssertFalse(try XCTUnwrap(canvas.pages.squares(of: 0)).squares.isEmpty)
    }

    func testTheDocumentChangesOnTheDisk() throws {
        let url = try contract()
        try open(url)
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        _ = try contract(pages: 5)
        workspace.act { $0.lookAgain() }
        settle { self.editor.outdatedText() != nil }
        XCTAssertFalse(strip.isHidden)
        XCTAssertFalse(workspace.desk.canRun())
        try XCTUnwrap(descendants(strip, of: NSButton.self).first { $0.title == text("app.editor.outdated.accept") }).performClick(nil)
        settle { self.editor.pageCount() == 5 && self.editor.outdatedText() == nil }
        XCTAssertTrue(strip.isHidden)
        XCTAssertEqual(objects.count, 1)
    }

    // MARK: Around the pages

    func testThePagesInSmall() throws {
        try open(try contract(pages: 12))
        let table = try XCTUnwrap(descendants(controller.editor.thumbnails.view, of: NSTableView.self).first)
        XCTAssertEqual(table.numberOfRows, 12)
        XCTAssertEqual(table.selectedRow, 0)
        table.selectRowIndexes([5], byExtendingSelection: false)
        XCTAssertEqual(canvas.frameShown?.currentPage, 5)
        workspace.edit { $0.goTo(page: 9) }
        XCTAssertEqual(table.selectedRow, 9)
        XCTAssertEqual(canvas.frameShown?.pages.first { $0.page == 9 }?.place.top ?? 99, 16, accuracy: 20, "it does not fight back")
    }

    func testANarrowWindowLeavesTheRoomToThePages() throws {
        try open(try contract())
        let split = try XCTUnwrap(controller.window?.contentViewController as? NSSplitViewController)
        XCTAssertFalse(split.splitViewItems[1].isCollapsed)
        controller.window?.setContentSize(NSSize(width: 800, height: 600))
        controller.windowDidResize(Notification(name: NSWindow.didResizeNotification))
        settle { split.splitViewItems[1].isCollapsed }
        workspace.goBack()
        XCTAssertFalse(split.splitViewItems[1].isCollapsed, "the tools are in it")
    }

    func testAnImageDroppedOnTheWindowGoesOnThePage() throws {
        try open(try contract())
        workspace.add([try image("logo.png", .png, size: CGSize(width: 60, height: 40))])
        settle { self.objects.count == 1 }
        // Another document has no place here.
        workspace.add([try pdf("other.pdf")])
        settle()
        XCTAssertEqual(workspace.files.count, 1)
    }

    // MARK: Without seeing the screen

    func testEveryObjectIsSaid() throws {
        try open(try contract())
        try make(.rectangle, from: CGPoint(x: 100, y: 200), to: CGPoint(x: 200, y: 260))
        try make(.arrow, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        let pages = try XCTUnwrap(canvas.accessibilityChildren() as? [NSAccessibilityElement])
        XCTAssertEqual(pages.first?.accessibilityLabel(), text("app.editor.page-of", "1", "3"))
        let said = try XCTUnwrap(pages.first?.accessibilityChildren() as? [SpokenObject])
        XCTAssertEqual(said.prefix(2).map { $0.accessibilityLabel() }, objects.map(\.name), "from above")
        XCTAssertGreaterThan(said.count, 20, "the lines of the document come after")
        XCTAssertTrue(said[0].isAccessibilityFocused())
        XCTAssertTrue(canvas.accessibilityFocusedUIElement as AnyObject === said[0])
        let expected = controller.window!.convertToScreen(canvas.convert(objects[1].place.cgRect, to: nil))
        assertEqual(said[1].accessibilityFrame(), expected)
        XCTAssertTrue(canvas.accessibilityHitTest(NSPoint(x: expected.midX, y: expected.midY)) as AnyObject === said[1])

        said[1].setAccessibilityFocused(true)
        XCTAssertEqual(objects.map(\.isSelected), [false, true])
        let again = canvas.accessibilityChildren()?.first as? NSAccessibilityElement
        XCTAssertTrue(again?.accessibilityChildren()?[1] as AnyObject === said[1], "the same element, not another")
        let delete = try XCTUnwrap(said[1].accessibilityCustomActions()?.first { $0.name == text("app.menu.remove") })
        XCTAssertEqual(delete.handler?(), true)
        XCTAssertEqual(objects.count, 1)
    }

    // MARK: Who has the keyboard

    private var table: NSTableView { descendants(controller.editor.thumbnails.view, of: NSTableView.self)[0] }

    /// The usual way to put the same thing on another page.
    func testCopyingToAnotherPage() throws {
        try open(try contract(pages: 6))
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        XCTAssertTrue(menuBar(#selector(NSText.copy(_:))))
        try clickIsGoingOn()
        table.selectRowIndexes([3], byExtendingSelection: false)
        XCTAssertTrue(controller.window?.firstResponder === canvas, "a click there gives the keys back to the pages")
        XCTAssertTrue(menuBar(#selector(NSText.paste(_:))))
        settle { self.objects.count == 2 }
        XCTAssertEqual(objects.map(\.page), [0, 3])

        // With the keyboard it stays in the list, and the menu works from there too.
        try keyIsGoingOn()
        controller.window?.makeFirstResponder(table)
        try pressForReal(.downArrow, code: 125)
        XCTAssertEqual(table.selectedRow, 4)
        XCTAssertTrue(controller.window?.firstResponder === table)
        XCTAssertTrue(menuBar(#selector(NSText.paste(_:))))
        settle { self.objects.count == 3 }
        XCTAssertEqual(objects.map(\.page), [0, 3, 4])
        XCTAssertTrue(menuBar(#selector(NSText.delete(_:))))
        XCTAssertEqual(objects.count, 2)
    }

    /// What a real click does, in the order in which AppKit does it on macOS 27: the page is chosen, and after that the
    /// list asks for the keyboard. The click itself cannot be given here: see `clickIsGoingOn`.
    func testAClickOnAPageInSmallLeavesTheKeyboardToThePages() throws {
        try open(try contract(pages: 6))
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        // The second time the page is already the marked one, and only the action of the list says that it was clicked.
        for start in [canvas, try number("app.editor.property.width")] as [NSView] {
            controller.window?.makeFirstResponder(start)
            try clickIsGoingOn()
            table.selectRowIndexes([1], byExtendingSelection: false)
            controller.window?.makeFirstResponder(table)
            table.sendAction(table.action, to: table.target)
            settle { self.controller.window?.firstResponder === self.canvas }
        }
        let before = objects[0].place.left
        try press(.rightArrow)
        XCTAssertGreaterThan(objects[0].place.left, before)
        try press("\u{7f}", code: 51)
        XCTAssertEqual(objects.count, 0)
        // With the keyboard the list can be reached, and left.
        try keyIsGoingOn()
        controller.window?.makeFirstResponder(table)
        XCTAssertTrue(controller.window?.firstResponder === table)
        try press("\u{1b}", code: 53)
        XCTAssertTrue(controller.window?.firstResponder === canvas)
    }

    private func keyIsGoingOn() throws {
        NSApp.postEvent(try key(.tab), atStart: true)
        _ = NSApp.nextEvent(matching: .keyDown, until: Date().addingTimeInterval(1), inMode: .default, dequeue: true)
    }

    /// Writes in a field and does not confirm.
    private func writeWidth(_ typed: String) throws -> NSComboBox {
        let field = try number("app.editor.property.width")
        controller.window?.makeFirstResponder(field)
        field.stringValue = typed
        (field.delegate as? PropertyRow)?.controlTextDidChange(
            Notification(name: NSControl.textDidChangeNotification, object: field))
        return field
    }

    private func width() throws -> Double? {
        let fields = try XCTUnwrap(editor.panel()).fields
        guard case .number(let number)? = fields.first(where: { $0.property == .width })?.control else { return nil }
        return number.value
    }

    func testANumberThatIsNotConfirmedIsSavedToo() throws {
        try open(try contract())
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        _ = try writeWidth("9")
        XCTAssertEqual(try width(), 1.5)
        controller.start(nil)
        XCTAssertEqual(try width(), 9)
        settle { self.workspace.stage == .results }
        XCTAssertFalse(workspace.desk.hasUnsavedEdits(), "all of it is in the file")
        workspace.goBack()

        for (typed, name, act) in [
            ("4", "a command", { self.canvas.run(.zoomIn) }),
            ("5", "the window goes behind", { self.controller.windowDidResignKey(Notification(name: NSWindow.didResignKeyNotification)) }),
            ("6", "a tool", { self.choose(.select) }),
            ("7", "the pages", { self.controller.editor.focus() }),
        ] as [(String, String, () -> Void)] {
            _ = try writeWidth(typed)
            act()
            XCTAssertEqual(try width(), Double(typed), name)
        }
        // For the object that it was written for, also when another is clicked.
        try make(.rectangle, from: CGPoint(x: 300, y: 100), to: CGPoint(x: 400, y: 160))
        _ = try writeWidth("8")
        try click(0, CGPoint(x: 100, y: 115))
        XCTAssertEqual(try width(), 7)
        try click(0, CGPoint(x: 300, y: 115))
        XCTAssertEqual(try width(), 8)
        // What is not a number is put back.
        let field = try writeWidth("wide")
        controller.start(nil)
        XCTAssertEqual(try width(), 8)
        XCTAssertFalse(field.stringValue.contains("wide"))
        settle { self.workspace.stage == .results }
        _ = try writeWidth("3")
        XCTAssertFalse(controller.windowShouldClose(controller.window!), "it is not in the file")
        settle()
        XCTAssertNotNil(controller.window?.attachedSheet)
        workspace.act { $0.answerLeaving(answer: .stay) }
    }

    /// The key is the event going on, and the button does what it does.
    private func pressWithTheKeyboard(_ button: NSButton) throws {
        controller.window?.makeFirstResponder(button)
        XCTAssertTrue(controller.window?.firstResponder === button)
        NSApp.postEvent(try key(.carriageReturn), atStart: true)
        _ = NSApp.nextEvent(matching: .keyDown, until: Date().addingTimeInterval(1), inMode: .default, dequeue: true)
        button.sendAction(button.action, to: button.target)
    }

    func testAButtonThatGoesLeavesTheKeyboardToThePages() throws {
        try open(try contract())
        func button(_ title: String) throws -> NSButton {
            try XCTUnwrap(descendants(panel, of: NSButton.self).first { $0.title == title }, title)
        }
        choose(.ellipse)
        try pressWithTheKeyboard(try button(text("app.editor.command.insert")))
        XCTAssertEqual(objects.count, 1)
        XCTAssertTrue(controller.window?.firstResponder === canvas, "put in the middle")
        // One that stays keeps it.
        let duplicate = try button(text("app.editor.did.duplicate"))
        try pressWithTheKeyboard(duplicate)
        XCTAssertFalse(controller.window?.firstResponder === controller.window)
        try pressWithTheKeyboard(try button(text("app.menu.remove")))
        XCTAssertTrue(controller.window?.firstResponder === canvas, "delete")
        _ = try save()
        let close = try XCTUnwrap(descendants(strip, of: NSButton.self).first { $0.accessibilityLabel() == text("app.menu.close") })
        try pressWithTheKeyboard(close)
        XCTAssertTrue(controller.window?.firstResponder === canvas, "the strip")
    }

    func testHidingThePanelWithTheKeyboardInIt() throws {
        try open(try contract())
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        let split = try XCTUnwrap(controller.window?.contentViewController as? NSSplitViewController)
        _ = try writeWidth("4")
        split.toggleInspector(nil)
        settle { split.splitViewItems[1].isCollapsed && self.controller.window?.firstResponder === self.canvas }
        XCTAssertEqual(try width(), 4)
    }

    func testEscapeGoesBackToThePages() throws {
        try open(try contract())
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        let swatch = try XCTUnwrap(descendants(panel, of: Swatch.self).first)
        controller.window?.makeFirstResponder(swatch)
        try press("\u{1b}", code: 53)
        XCTAssertTrue(controller.window?.firstResponder === canvas)
        XCTAssertTrue(objects[0].isSelected)
    }

    /// On a French keyboard the keys of the digits write à, & and é.
    func testTheZoomFromTheKeysOfTheDigits() throws {
        try open(try contract())
        for (typed, code, zoom) in [("à", UInt16(29), 1.0), ("&", 18, nil), ("à", 29, 1.0), ("é", 19, nil)] {
            try press(typed, code: code, .command)
            if let zoom {
                XCTAssertEqual(try XCTUnwrap(canvas.frameShown).zoom, zoom, accuracy: 0.001)
            } else {
                XCTAssertTrue(try XCTUnwrap(canvas.frameShown).isFitted, typed)
            }
            settle { !self.canvas.isZooming }
        }
        // What the key writes comes first: here it is the sixth.
        try press("à", code: 29, .command)
        try press("-", code: 22, .command)
        XCTAssertLessThan(try XCTUnwrap(canvas.frameShown).zoom, 1)
        settle { !self.canvas.isZooming }
        XCTAssertEqual(objects.count, 0)
    }

    /// As its button does, until the panel no longer moves.
    private func toggle(_ split: NSSplitViewController) {
        let wasHidden = split.splitViewItems[1].isCollapsed
        split.toggleInspector(nil)
        var (last, times) = (CGFloat.nan, 0)
        settle {
            let now = split.splitViewItems[0].viewController.view.frame.width
            times = now == last ? times + 1 : 0
            last = now
            return split.splitViewItems[1].isCollapsed != wasHidden && times > 20
        }
    }

    func testThePanelOpensWhileSomethingIsTold() throws {
        try open(try contract(), size: NSSize(width: 720, height: 540))
        let split = try XCTUnwrap(controller.window?.contentViewController as? NSSplitViewController)
        XCTAssertTrue(split.splitViewItems[1].isCollapsed)
        controller.editor.tell(text("app.editor.covered"))
        toggle(split)
        XCTAssertFalse(split.splitViewItems[1].isCollapsed)
        XCTAssertEqual(controller.window?.frame.width, 720)
    }

    func testAControlKeepsTheKeyboardThatReachedIt() throws {
        try open(try contract())
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        let before = try box(objects[0])
        let width = try number("app.editor.property.width")
        let stepper = try XCTUnwrap(descendants(width.superview, of: NSStepper.self).first)
        controller.window?.makeFirstResponder(stepper)
        XCTAssertTrue(controller.window?.firstResponder === stepper)
        for expected in [2.0, 2.5] {
            // A stepper takes no keys in a window that is not in front: the key is the event going on, and its action follows.
            NSApp.postEvent(try key(.upArrow), atStart: true)
            _ = NSApp.nextEvent(matching: .keyDown, until: Date().addingTimeInterval(1), inMode: .default, dequeue: true)
            stepper.doubleValue += stepper.increment
            stepper.sendAction(stepper.action, to: stepper.target)
            XCTAssertEqual(editor.typedNumber(property: .width, typed: width.stringValue), .width(points: expected))
            XCTAssertTrue(controller.window?.firstResponder === stepper)
        }
        XCTAssertEqual(try box(objects[0]), before)
    }

    private func key(_ key: NSEvent.SpecialKey) throws -> NSEvent {
        try XCTUnwrap(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: .function, timestamp: 0,
                windowNumber: controller.window!.windowNumber, context: nil, characters: String(key.unicodeScalar),
                charactersIgnoringModifiers: String(key.unicodeScalar), isARepeat: false, keyCode: 126))
    }

    func testPastingAfterAMenuThatWasClosed() throws {
        try open(try contract())
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        canvas.copy(nil)
        let menu = try XCTUnwrap(canvas.menu(for: try mouse(.rightMouseDown, try place(0, 400, 400))))
        canvas.paste(nil)
        settle { self.objects.count == 2 }
        XCTAssertLessThan(try box(objects[1]).maxX, 260, "beside the first, not where the menu was")
        let paste = try XCTUnwrap(menu.items.first { $0.title == text("app.menu.paste") })
        canvas.runItem(paste)
        settle { self.objects.count == 3 }
        XCTAssertTrue(try objects.contains { try box($0).contains(CGPoint(x: 400, y: 400)) }, "from the menu, there")
    }

    func testARightClickShowsNothingDuringTheTests() throws {
        try open(try contract())
        Unseen.menu = nil
        // `rightMouseDown` of AppKit would wait here until something is chosen.
        try XCTSkipUnless(Unseen.isOn, "PDFAPP_SEEN is set")
        canvas.rightMouseDown(with: try mouse(.rightMouseDown, try place(0, 300, 300)))
        XCTAssertNotNil(Unseen.menu)
        XCTAssertEqual(Self.inSight(), [])
    }

    func testPasteNeedsSomethingToPaste() throws {
        try open(try contract())
        let paste = NSMenuItem(title: "", action: #selector(CanvasView.paste(_:)), keyEquivalent: "")
        ObjectClipboard.board.clearContents()
        XCTAssertFalse(canvas.validateMenuItem(paste))
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        canvas.copy(nil)
        XCTAssertTrue(canvas.validateMenuItem(paste))
    }

    // MARK: What is told

    func testTheMessagesCanBeRead() throws {
        for language in [Language.english, .italian] {
            let before = Texts.language
            Texts.language = language
            defer { Texts.language = before }
            try useLanguage(language)
            for width in [720.0, 1500] {
                try open(try contract("\(language)-\(width).pdf"), size: NSSize(width: width, height: 560))
                let message = text("app.editor.covered")
                controller.editor.tell(message)
                controller.window?.layoutIfNeeded()
                let toast = try XCTUnwrap(descendants(controller.editor.view, of: ToastView.self).first)
                XCTAssertGreaterThan(toast.frame.width, 260, "\(toast.frame)")
                XCTAssertLessThan(toast.frame.height, 90, "\(toast.frame)")
                XCTAssertTrue(controller.editor.view.bounds.contains(toast.frame))
                let label = try XCTUnwrap(descendants(toast, of: Label.self).first)
                XCTAssertFalse(isCut(label), message)
                controller.window?.orderOut(nil)
            }
        }
    }

    /// Some of the words of a label have no room.
    private func isCut(_ label: Label) -> Bool {
        guard let cell = label.cell else { return true }
        let needed = cell.cellSize(forBounds: NSRect(x: 0, y: 0, width: label.bounds.width, height: 10_000))
        return needed.height > label.bounds.height + 1 || needed.width > label.bounds.width + 1
    }

    func testTheStripInANarrowWindow() throws {
        for language in [Language.english, .italian] {
            let before = Texts.language
            Texts.language = language
            defer { Texts.language = before }
            try useLanguage(language)
            try open(try contract("\(language).pdf"), size: NSSize(width: 720, height: 540))
            let split = try XCTUnwrap(controller.window?.contentViewController as? NSSplitViewController)
            split.splitViewItems[1].isCollapsed = false
            controller.window?.layoutIfNeeded()
            let width = try XCTUnwrap(controller.window).frame.width
            canvas.run(.fitPage)
            try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
            let saved = try save()
            show(controller)
            XCTAssertEqual(controller.window?.frame.width, width, "the window stays as large as it was")
            XCTAssertLessThan(strip.frame.height, 110)
            let labels = descendants(strip, of: Label.self)
            XCTAssertTrue(labels.contains { $0.stringValue == saved.lastPathComponent })
            for label in labels { XCTAssertFalse(isCut(label), label.stringValue) }
            for button in descendants(strip, of: NSButton.self) {
                XCTAssertTrue(strip.bounds.contains(button.convert(button.bounds, to: strip)), button.title)
            }
            for _ in 0..<2 {
                // As its button does, with the movement.
                toggle(split)
                XCTAssertEqual(controller.window?.frame.width, width, "with the button")
            }
            toggle(split)
            show(controller)
            XCTAssertEqual(controller.window?.frame.width, width, "nor when the panel goes")
            controller.editor.tell(text("app.editor.covered"))
            show(controller)
            XCTAssertEqual(controller.window?.frame.width, width, "nor for a message")
            controller.window?.orderOut(nil)
        }
    }

    func testAScreenReaderIsToldWhereThingsAreNow() throws {
        try open(try contract())
        try make(.rectangle, from: CGPoint(x: 100, y: 200), to: CGPoint(x: 200, y: 260))
        let page = try XCTUnwrap(canvas.accessibilityChildren()?.first as? NSAccessibilityElement)
        let element = try XCTUnwrap(page.accessibilityChildren()?.first as? SpokenObject)
        func expected() -> NSRect { controller.window!.convertToScreen(canvas.convert(objects[0].place.cgRect, to: nil)) }
        assertEqual(element.accessibilityFrame(), expected())
        let (first, sheet) = (element.accessibilityFrame(), page.accessibilityFrame())
        workspace.edit { $0.scrollBy(x: 0, y: 100) }
        assertEqual(element.accessibilityFrame(), expected())
        XCTAssertEqual(element.accessibilityFrame().minY, first.minY + 100, accuracy: 1)
        XCTAssertEqual(page.accessibilityFrame().minY, sheet.minY + 100, accuracy: 1)
        canvas.run(.zoom(zoom: 0.5))
        assertEqual(element.accessibilityFrame(), expected())
        XCTAssertTrue(element.isAccessibilityFocused())
        canvas.run(.delete)
        XCTAssertFalse(element.isAccessibilityFocused(), "it is no longer there")
        XCTAssertEqual(element.accessibilityFrame(), .zero)
        XCTAssertTrue(canvas.accessibilityFocusedUIElement as AnyObject === canvas)
    }

    // MARK: Smaller things

    func testThePagesInSmallFollowTheDocument() throws {
        try open(try pdf("pages.pdf", pages: 3, sizes: [Self.landscape]))
        let before = table.rect(ofRow: 0).height
        try pdf("pages.pdf", pages: 3, sizes: [Self.portrait])
        workspace.act { $0.lookAgain() }
        settle { self.editor.pageSize(page: 0)?.height == 842 && self.editor.outdatedText() == nil }
        show(controller)
        XCTAssertGreaterThan(table.rect(ofRow: 0).height, before + 60)
    }

    func testAShortcutDuringAFlickDoesNotZoom() throws {
        let event = try XCTUnwrap(CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: -40, wheel2: 0, wheel3: 0))
        event.flags = .maskCommand
        XCTAssertTrue(CanvasView.isZoom(try XCTUnwrap(NSEvent(cgEvent: event))))
        // The hand has left, and the pages go on by themselves.
        event.setIntegerValueField(.scrollWheelEventMomentumPhase, value: 2)
        let thrown = try XCTUnwrap(NSEvent(cgEvent: event))
        XCTAssertFalse(thrown.momentumPhase.isEmpty)
        // Not through the view: a window that is on no screen cannot go on by itself.
        XCTAssertFalse(CanvasView.isZoom(thrown))
    }

    func testLeavingTheEditorGivesTheMemoryBack() throws {
        try open(try contract())
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        XCTAssertGreaterThan(canvas.painter.kept, 0)
        controller.goBack(nil)
        XCTAssertEqual(canvas.painter.kept, 0)
        XCTAssertNil(canvas.pages.squares(of: 0))
    }

    func testGoingBackFromBesideANewFile() throws {
        try open(try contract())
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        _ = try save()
        controller.goBack(nil)
        XCTAssertEqual(workspace.stage, .tools, "once is enough")
    }

    func testGoingBackInTheMiddleOfADrag() throws {
        try open(try contract())
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        let from = try place(0, 100, 115)
        try send(try mouse(.leftMouseDown, from))
        try send(try mouse(.leftMouseDragged, NSPoint(x: from.x + 50, y: from.y)))
        controller.goBack(nil)
        workspace.choose("edit")
        show(controller)
        XCTAssertFalse(editor.isDragging())
        let before = try box(objects[0])
        try press(.rightArrow)
        XCTAssertEqual(try box(objects[0]).minX, before.minX + 1, accuracy: 0.1)
    }

    // MARK: Again and again

    func testLeavingAndEnteringManyTimes() throws {
        try open(try contract())
        for round in 0..<20 {
            try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
            XCTAssertEqual(objects.count, 1, "round \(round)")
            try press("\u{7f}")
            XCTAssertEqual(objects.count, 0, "round \(round)")
            workspace.goBack()
            workspace.choose("edit")
            settle()
            XCTAssertTrue(controller.window?.firstResponder === canvas, "round \(round)")
        }
    }
}
