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
