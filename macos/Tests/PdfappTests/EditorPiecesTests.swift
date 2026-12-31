import AppKit
import PDFKit
import PdfappCore
import XCTest

@testable import Pdfapp

/// Changing the lines and the images that were already in a document, through the window.
@MainActor
final class EditorPiecesTests: DocumentCase {
    private var undo: UndoManager { controller.window!.undoManager! }

    func testAClickWritesInALine() throws {
        try openDocument(try letter())
        XCTAssertEqual(pieces.count, 5, "\(pieces.map(\.name))")
        try writeIn("Mario")
        XCTAssertEqual(written, Self.words[0])
        XCTAssertFalse(canvas.caret.layer.isHidden)
        XCTAssertNotNil(canvas.inputContext)
        try press(.end)
        try type(" jr")
        XCTAssertEqual(written, Self.words[0] + " jr")
        // Enter ends it: a line never wraps.
        try press("\r", code: 36)
        XCTAssertFalse(editor.isWriting())
        XCTAssertTrue(try textOfSaved().contains("Mario Rossi jr"))
        workspace.goBack()
        undo.undo()
        settleInPage()
        XCTAssertTrue(try line("Mario").name.contains(Self.words[0] + ","))
        XCTAssertFalse(workspace.desk.canRun(), "there is nothing left to save")
    }

    func testLettersTypedBeforeTheLineIsReady() throws {
        try openDocument(try letter())
        let at = try middle(try line("euro"))
        try click(0, at)
        // The engine has not answered: the background is done by hand.
        XCTAssertNil(editor.typing())
        XCTAssertTrue(editor.isWriting())
        XCTAssertNotNil(canvas.inputContext)
        try press(.home)
        try type("The ")
        settle { self.editor.typing() != nil }
        XCTAssertEqual(written, "The " + Self.words[1])
    }

    func testMovingScalingColouringAndDeletingALine() throws {
        try openDocument(try letter())
        let start = try box(try line("euro"))
        try pull(try line("euro"), by: CGPoint(x: 60, y: 250))
        settle()
        let moved = try box(try line("euro"))
        XCTAssertEqual(moved.minX - start.minX, 60, accuracy: 1)
        XCTAssertEqual(moved.minY - start.minY, 250, accuracy: 1)
        workspace.edit { $0.change(change: .textSize(points: 36)) }
        XCTAssertEqual(try box(try line("euro")).height, start.height * 2, accuracy: 2)
        workspace.edit { $0.change(change: .color(color: EditorColor(red: 200, green: 0, blue: 0))) }
        try press("\u{7f}", code: 51)
        XCTAssertEqual(pieces.count, 4)
        settleInPage()
        XCTAssertFalse(try textOfSaved(page: 0).contains("1250"))
        workspace.goBack()
        for _ in 0..<4 { undo.undo() }
        XCTAssertEqual(try box(try line("euro")).minY, start.minY, accuracy: 0.5)
    }

    func testMovingTurningAndDeletingAnImage() throws {
        try openDocument(try letter())
        XCTAssertEqual(try box(try picture()).minX, Self.image.minX, accuracy: 1)
        try pull(try picture(), by: CGPoint(x: 40, y: 30))
        XCTAssertTrue(try picture().isSelected)
        XCTAssertEqual(try box(try picture()).minX, Self.image.minX + 40, accuracy: 1)
        canvas.run(.turn(degrees: 90))
        let turned = try box(try picture())
        XCTAssertEqual(turned.width, Self.image.height, accuracy: 1)
        settleInPage()
        try click(0, try middle(try picture()))
        canvas.delete(nil)
        XCTAssertEqual(pieces.count, 4)
        undo.undo()
        XCTAssertEqual(try box(try picture()).width, turned.width, accuracy: 1)
    }

    /// The panel has the button, and the image chosen takes the place of the old one.
    func testReplacingAnImageFromThePanel() throws {
        try openDocument(try letter())
        try click(0, try middle(try picture()))
        let title = try XCTUnwrap(editor.item(command: .replaceImage)?.label)
        let button = try XCTUnwrap(descendants(controller.window?.contentView, of: NSButton.self).first { $0.title == title })
        XCTAssertTrue(button.isEnabled)
        workspace.edit { _ = $0.run(command: .replaceImage) }
        XCTAssertNotNil(controller.window?.attachedSheet, "the panel of the files")
        controller.window?.attachedSheet.map { controller.window?.endSheet($0, returnCode: .cancel) }
        canvas.addImages([try otherPicture()], at: nil)
        settle { self.undo.undoActionName == text("app.editor.did.replace") }
        XCTAssertEqual(objects.count, 0, "nothing was added")
    }

    /// A photo that somebody copied is something more: the image that happens to be selected is not lost.
    func testPastingAlwaysAdds() throws {
        try openDocument(try letter())
        try click(0, try middle(try picture()))
        ObjectClipboard.board.clearContents()
        ObjectClipboard.board.setData(try Data(contentsOf: try otherPicture()), forType: .png)
        canvas.paste(nil)
        settle { self.objects.count == 1 }
        XCTAssertNoThrow(try picture())
    }

    func testAScanNeedsTwoClicks() throws {
        try openDocument(try letter(scan: true))
        try click(0, CGPoint(x: 300, y: 300))
        XCTAssertFalse(try picture().isSelected)
        try click(0, CGPoint(x: 300, y: 300), clicks: 2)
        XCTAssertTrue(try picture().isSelected)
    }

    func testTheShapeOfThePointerOverALineAndAnImage() throws {
        try openDocument(try letter())
        func pointer(_ at: CGPoint) throws -> EditorCursor { editor.cursor(at: EditorPoint(canvas.convert(try place(0, at.x, at.y), from: nil))) }
        XCTAssertEqual(try pointer(try middle(try line("euro"))), .text)
        XCTAssertEqual(try pointer(try middle(try picture())), .move)
        XCTAssertEqual(try pointer(CGPoint(x: 500, y: 500)), .arrow)
    }

    /// Everything above, on the page that is turned.
    func testATurnedPage() throws {
        try openDocument(try letter())
        workspace.edit { $0.goTo(page: 1) }
        settle { self.pieces.contains { $0.page == 1 } }
        settleSharp()
        let one = try XCTUnwrap(pieces.first { $0.page == 1 && $0.name.contains("euro") })
        XCTAssertGreaterThan(try box(one).height, try box(one).width, "the words go down")
        try click(1, try middle(one))
        settle { self.editor.typing() != nil }
        try press(.end)
        try type("s")
        XCTAssertEqual(written, Self.words[1] + "s")
        // The caret is across the words, which go down.
        let caret = try XCTUnwrap(editor.textQuads(span: try XCTUnwrap(editor.selectedSpan())).first?.bounds)
        XCTAssertGreaterThan(caret.width, caret.height)
        settleInPage()
        XCTAssertTrue(try textOfSaved().contains("euros"))
    }
}
