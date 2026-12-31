import AppKit
import PdfappCore
import XCTest

@testable import Pdfapp

/// Drawing by hand, highlighting and signing.
@MainActor
final class EditorInkTests: EditorTestCase {
    func testDrawingGoesOnUntilAnotherTool() throws {
        try open(try contract())
        choose(.ink)
        for y in [500.0, 560] {
            try draw(0, Self.wave(from: CGPoint(x: 100, y: y), width: 200, height: 30))
        }
        XCTAssertGreaterThanOrEqual(objects.count, 1)
        XCTAssertEqual(editor.tools().flatMap(\.tools).first(where: \.isChosen)?.tool, .ink, "it stays")
        XCTAssertFalse(editor.isDrawing())
        let undo = try XCTUnwrap(controller.window?.undoManager)
        while undo.canUndo { undo.undo() }
        XCTAssertEqual(objects.count, 0)
        try press("\u{1b}", code: 53)
        XCTAssertEqual(editor.tools().first?.tools.first?.isChosen, true)
    }

    func testHighlightingFollowsTheWords() throws {
        try open(try contract())
        settleSharp()
        choose(.highlight)
        // Where the words are is asked now.
        settle()
        try drag(0, from: CGPoint(x: 80, y: 95), to: CGPoint(x: 200, y: 95))
        XCTAssertEqual(objects.count, 1)
        let box = try box(objects[0])
        XCTAssertLessThan(box.height, 24, "one line")
        XCTAssertGreaterThan(box.height, 8, "as high as its letters")
        XCTAssertGreaterThan(box.width, 80)
        XCTAssertEqual(editor.tools().flatMap(\.tools).first(where: \.isChosen)?.tool, .highlight, "it stays")
    }

    // MARK: The signature

    private func sheet() throws -> SigningSheet {
        settle()
        XCTAssertNotNil(controller.window?.attachedSheet)
        return try XCTUnwrap(controller.signing)
    }

    private func button(_ title: String, in view: NSView) throws -> NSButton {
        try XCTUnwrap(descendants(view, of: NSButton.self).first { $0.title == title }, title)
    }

    /// In the window of the sheet, whose size is that of its contents.
    private func sign(on pad: SigningPad) throws {
        let window = try XCTUnwrap(pad.window)
        window.layoutIfNeeded()
        func event(_ type: NSEvent.EventType, _ at: CGPoint) throws -> NSEvent {
            try XCTUnwrap(
                NSEvent.mouseEvent(
                    with: type, location: pad.convert(at, to: nil), modifierFlags: [], timestamp: 0,
                    windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
        }
        let points = Self.wave(from: CGPoint(x: 90, y: 90), width: 300, height: 70)
        pad.mouseDown(with: try event(.leftMouseDown, points[0]))
        for point in points { pad.mouseDragged(with: try event(.leftMouseDragged, point)) }
        pad.mouseUp(with: try event(.leftMouseUp, points[60]))
    }

    func testSigningByHand() throws {
        let document = try contract()
        try open(document)
        choose(.signature)
        let sheet = try sheet()
        XCTAssertEqual(sheet.pad.frame.size, SigningPad.size)
        XCTAssertEqual(Self.inSight(), [])
        let words = try XCTUnwrap(editor.signingWords())
        let done = try button(words.sign, in: sheet.view)
        XCTAssertFalse(done.isEnabled, "there is nothing to sign with")
        try sign(on: sheet.pad)
        try sign(on: sheet.pad)
        XCTAssertTrue(done.isEnabled)
        try button(words.undo, in: sheet.view).performClick(nil)
        XCTAssertTrue(done.isEnabled, "one line is left")
        try button(words.clear, in: sheet.view).performClick(nil)
        XCTAssertFalse(done.isEnabled)
        try sign(on: sheet.pad)
        try button(words.remember, in: sheet.view).performClick(nil)
        done.performClick(nil)
        settle { self.objects.count == 1 }
        XCTAssertNil(controller.signing)
        XCTAssertNil(controller.window?.attachedSheet)
        XCTAssertTrue(controller.window?.firstResponder === canvas)
        XCTAssertTrue(objects[0].name.contains(text("app.editor.object.signature")))

        // From then on a click is enough, and the panel shows it.
        choose(.signature)
        XCTAssertNil(controller.window?.attachedSheet)
        let shown = try XCTUnwrap(descendants(controller.window?.contentView, of: SignatureView.self).first)
        XCTAssertFalse(shown.isHidden)
        try click(0, CGPoint(x: 300, y: 450))
        XCTAssertEqual(objects.count, 2)
        _ = try save()
        controller.window?.orderOut(nil)

        // It is remembered in another window, and forgotten with a button.
        settle()
        try open(document)
        settle { self.editor.signature() != nil }
        choose(.signature)
        let forget = try XCTUnwrap(editor.item(command: .forgetSignature))
        try button(forget.label, in: try XCTUnwrap(controller.window?.contentView)).performClick(nil)
        settle()
        XCTAssertNil(editor.signature())
        XCTAssertTrue(shown.window !== controller.window || shown.isHidden)
    }

    /// Nothing else happens on the pages, and the sheet has to come at once.
    func testANewSignatureInThePlaceOfTheOther() throws {
        try open(try contract())
        choose(.signature)
        try sign(on: try sheet().pad)
        try button(try XCTUnwrap(editor.signingWords()).sign, in: try sheet().view).performClick(nil)
        settle { self.objects.count == 1 && self.controller.window?.attachedSheet == nil }
        choose(.signature)
        let again = try XCTUnwrap(editor.item(command: .newSignature))
        try button(again.label, in: try XCTUnwrap(controller.window?.contentView)).performClick(nil)
        XCTAssertNotNil(controller.signing, "at once, and not with the next change")
        XCTAssertNotNil(controller.window?.attachedSheet)
        controller.signing?.close()
    }

    /// The paper is painted where a line grows: beside the same one painted all at once.
    func testThePaperIsPaintedInParts() throws {
        try open(try contract())
        choose(.signature)
        let pad = try sheet().pad
        // The words on the empty paper are a view of their own.
        pad.subviews.forEach { $0.removeFromSuperview() }
        func shown(_ paint: (CGContext) -> Void) -> Painted {
            let picture = Painted(width: Int(pad.bounds.width) * 2, height: Int(pad.bounds.height) * 2)
            picture.context.translateBy(x: 0, y: pad.bounds.height * 2)
            picture.context.scaleBy(x: 2, y: -2)
            paint(picture.context)
            return picture
        }
        func compare(_ step: String) throws {
            pad.displayIfNeeded()
            let parts = shown { pad.layer!.render(in: $0) }
            let whole = shown { context in
                NSGraphicsContext.saveGraphicsState()
                NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: true)
                pad.draw(pad.bounds)
                NSGraphicsContext.restoreGraphicsState()
            }
            let places = CGRect(x: 40, y: 20, width: 880, height: 300)
            let (one, other) = (parts.ink(in: places), whole.ink(in: places))
            for (one, other) in zip(one.amount, other.amount) { XCTAssertEqual(one, other, accuracy: max(1, other * 0.001), step) }
            XCTAssertLessThan(hypot(one.middle.x - other.middle.x, one.middle.y - other.middle.y), 0.01, step)
        }
        let points = (0...700).map { step in
            CGPoint(x: 240 + 170 * sin(Double(step) * 0.031), y: 90 + 55 * sin(Double(step) * 0.047))
        }
        pad.signing.press(at: EditorPoint(points[0]))
        for (step, point) in points.enumerated().dropFirst() {
            pad.signing.moved(at: EditorPoint(point))
            pad.changed()
            pad.displayIfNeeded()
            if step % 140 == 0 { try compare("\(step) points") }
        }
        pad.signing.release()
        pad.changed()
        try compare("let go")
        pad.undoLine()
        XCTAssertTrue(pad.signing.isEmpty())
        try compare("undone")
        controller.signing?.close()
    }

    func testEveryWordOfTheSheetCanBeRead() throws {
        for language in [Language.english, .italian] {
            let before = Texts.language
            Texts.language = language
            defer { Texts.language = before }
            try useLanguage(language)
            try open(try contract("\(language).pdf"))
            choose(.signature)
            let sheet = try sheet()
            sheet.view.window?.layoutIfNeeded()
            XCTAssertEqual(sheet.view.window?.title, editor.signingWords()?.title)
            for label in descendants(sheet.view, of: Label.self) where !label.isHidden {
                let needed = label.cell!.cellSize(forBounds: NSRect(x: 0, y: 0, width: label.bounds.width, height: 10_000))
                XCTAssertLessThanOrEqual(needed.height, label.bounds.height + 1, "\(language): \(label.stringValue)")
            }
            sheet.close()
            controller.window?.orderOut(nil)
        }
    }

    func testClosingWithTheSheetOpen() throws {
        try open(try contract())
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        choose(.signature)
        let sheet = try sheet()
        try sign(on: sheet.pad)
        XCTAssertFalse(controller.windowShouldClose(controller.window!))
        settle { self.controller.window?.attachedSheet != nil && !sheet.isOn(self.controller.window!) }
        let question = try XCTUnwrap(controller.window?.attachedSheet?.contentView)
        try button(text("app.action.cancel"), in: question).performClick(nil)
        settle { sheet.isOn(self.controller.window!) }
        XCTAssertFalse(sheet.pad.signing.isEmpty(), "what was drawn is still on the paper")
        // The window behind waits.
        controller.goBack(nil)
        XCTAssertEqual(workspace.stage, .options)
        let back = NSMenuItem(title: "", action: #selector(MainWindowController.goBack), keyEquivalent: "")
        XCTAssertFalse(controller.validateMenuItem(back))

        XCTAssertFalse(controller.windowShouldClose(controller.window!))
        settle { self.controller.window?.attachedSheet != nil && !sheet.isOn(self.controller.window!) }
        let window = controller.window!
        try button(text("app.editor.unsaved.discard"), in: try XCTUnwrap(window.attachedSheet?.contentView)).performClick(nil)
        settle { !window.isVisible }
        XCTAssertNil(controller.signing)
    }

    /// The person has asked to save and to close, and stays only because it did not go.
    func testTheSheetComesBackWhenTheSavingFails() throws {
        try open(try contract())
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        choose(.signature)
        let sheet = try sheet()
        try sign(on: sheet.pad)
        let window = controller.window!
        // Nothing can be written beside the document.
        let files = FileManager.default
        try files.setAttributes([.posixPermissions: 0o500], ofItemAtPath: folder.path)
        defer { try? files.setAttributes([.posixPermissions: 0o700], ofItemAtPath: folder.path) }
        XCTAssertFalse(controller.windowShouldClose(window))
        settle { window.attachedSheet != nil && !sheet.isOn(window) }
        try button(text("app.editor.unsaved.save"), in: try XCTUnwrap(window.attachedSheet?.contentView)).performClick(nil)
        settle { !self.workspace.desk.isLeaving() }
        XCTAssertTrue(window.isVisible)
        settle { sheet.isOn(window) }
        // With what was drawn still on the paper, and with a page to put it on.
        try button(try XCTUnwrap(editor.signingWords()).sign, in: sheet.view).performClick(nil)
        settle { self.objects.count == 2 }
        XCTAssertNil(controller.signing)
    }

    /// ⌘Q. The key itself is pressed only where a window is in front.
    func testQuittingWithTheSheetOpen() throws {
        let delegate = AppDelegate(app)
        try open(try contract(), in: delegate.openWindow())
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        choose(.signature)
        let sheet = try sheet()
        try sign(on: sheet.pad)
        let window = controller.window!
        // The system asks only then.
        XCTAssertEqual(window.attachedSheet?.preventsApplicationTerminationWhenModal, false)
        // As when the picture is being chosen.
        let picker = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 100, height: 100), styleMask: .titled, backing: .buffered, defer: true)
        window.attachedSheet?.beginSheet(picker)
        XCTAssertEqual(delegate.applicationShouldTerminate(NSApp), .terminateLater)
        XCTAssertNil(picker.sheetParent)
        settle { window.attachedSheet != nil && !sheet.isOn(window) }
        try button(text("app.action.cancel"), in: try XCTUnwrap(window.attachedSheet?.contentView)).performClick(nil)
        settle { sheet.isOn(window) }
        XCTAssertFalse(sheet.pad.signing.isEmpty())
        XCTAssertEqual(delegate.windows.count, 1)
        sheet.close()
    }

    func testADamagedPictureLeavesTheSheet() throws {
        try open(try contract())
        choose(.signature)
        let sheet = try sheet()
        try sign(on: sheet.pad)
        let fake = folder.appendingPathComponent("fake.png")
        try Data("not a picture".utf8).write(to: fake)
        sheet.use(fake)
        let toast = try XCTUnwrap(descendants(controller.editor.view, of: ToastView.self).first)
        settle { !toast.isHidden }
        XCTAssertTrue(sheet.isOn(controller.window!))
        XCTAssertFalse(sheet.pad.signing.isEmpty())
        XCTAssertEqual(objects.count, 0)
        sheet.use(try image("scan.tiff", .tiff, size: CGSize(width: 300, height: 100)))
        settle { self.objects.count == 1 }
        XCTAssertNil(controller.signing)
    }

    func testTheKeysOfTheEditor() throws {
        try open(try contract())
        let window = ShortcutsWindow(workspace.desk.editorShortcuts())
        window.window?.makeKeyAndOrderFront(nil)
        window.window?.layoutIfNeeded()
        let labels = descendants(window.window?.contentView, of: Label.self).map(\.stringValue)
        XCTAssertGreaterThan(labels.count, 10)
        XCTAssertEqual(Self.inSight(), [])
        window.close()
    }

    func testTheToolsAreInSightInTheNarrowestWindow() throws {
        try open(try contract(), size: NSSize(width: 720, height: 540))
        let split = try XCTUnwrap(controller.window?.contentViewController as? NSSplitViewController)
        split.splitViewItems[1].isCollapsed = false
        let tools = try XCTUnwrap(controller.window?.toolbar?.items.first { $0.itemIdentifier == .editorTools })
        settle { self.controller.window?.titleVisibility == .hidden && tools.isVisible }
        controller.goBack(nil)
        settle { self.controller.window?.titleVisibility == .visible }
    }

    func testCancellingLeavesNothing() throws {
        try open(try contract())
        choose(.signature)
        let sheet = try sheet()
        try sign(on: sheet.pad)
        try button(text("app.action.cancel"), in: sheet.view).performClick(nil)
        settle()
        XCTAssertNil(controller.window?.attachedSheet)
        XCTAssertEqual(objects.count, 0)
        XCTAssertNil(editor.signature())
    }

    func testSigningWithAnImage() throws {
        let picture = try image("signature.png", .png, size: CGSize(width: 300, height: 100))
        try open(try contract())
        choose(.signature)
        try sheet().use(picture)
        settle { self.objects.count == 1 }
        let signature = try XCTUnwrap(editor.signature())
        XCTAssertNotNil(signature.picture)
        XCTAssertGreaterThan(signature.place.cgRect.width, 0)
        _ = try save()
    }
}
