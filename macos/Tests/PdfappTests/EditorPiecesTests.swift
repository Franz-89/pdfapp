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

    /// The editor gets it as pixels, because a PDF holds no TIFF.
    func testReplacingAnImageWithATiff() throws {
        try openDocument(try letter())
        try click(0, try middle(try picture()))
        workspace.edit { _ = $0.run(command: .replaceImage) }
        controller.window?.attachedSheet.map { controller.window?.endSheet($0, returnCode: .cancel) }
        canvas.addImages([try otherPicture("other.tiff", .tiff)], at: nil)
        settle { self.undo.canUndo }
        XCTAssertEqual(objects.count, 0, "nothing was added")
        XCTAssertEqual(undo.undoActionName, text("app.editor.did.replace"))
    }

    /// Let go on the image that is selected it takes its place; anywhere else it is something more.
    func testAFileLetGoOnAnImage() throws {
        try openDocument(try letter())
        let drag = Drag(controller.window!, name: "pdfapp-drag-\(getpid())")
        for (name, type) in [("other.png", .png), ("other.tiff", .tiff)] as [(String, NSBitmapImageRep.FileType)] {
            drag.draggingPasteboard.clearContents()
            drag.draggingPasteboard.writeObjects([try otherPicture(name, type) as NSURL])
            let middle = try middle(try picture())
            drag.draggingLocation = try place(0, middle.x, middle.y)
            canvas.run(.escape)
            XCTAssertEqual(canvas.draggingEntered(drag), .copy)
            XCTAssertFalse(canvas.over.isTaken, "it is not selected")
            try click(0, middle)
            XCTAssertEqual(canvas.draggingUpdated(drag), .copy)
            XCTAssertTrue(canvas.over.isTaken)
            XCTAssertTrue(canvas.performDragOperation(drag))
            XCTAssertFalse(canvas.over.isTaken)
            settle { self.undo.canUndo }
            XCTAssertEqual(objects.count, 0)
            XCTAssertEqual(undo.undoActionName, text("app.editor.did.replace"))
            undo.undo()
        }
        // Beside it.
        drag.draggingLocation = try place(0, 480, 560)
        XCTAssertEqual(canvas.draggingUpdated(drag), .copy)
        XCTAssertFalse(canvas.over.isTaken)
        XCTAssertTrue(canvas.performDragOperation(drag))
        settle { self.objects.count == 1 }
        // Two are always added.
        undo.undo()
        try click(0, try middle(try picture()))
        drag.draggingPasteboard.clearContents()
        drag.draggingPasteboard.writeObjects([try otherPicture() as NSURL, try otherPicture("third.tiff", .tiff) as NSURL])
        let there = try middle(try picture())
        drag.draggingLocation = try place(0, there.x, there.y)
        XCTAssertEqual(canvas.draggingUpdated(drag), .copy)
        XCTAssertFalse(canvas.over.isTaken)
        XCTAssertTrue(canvas.performDragOperation(drag))
        settle { self.objects.count == 2 }
        // Gone away without letting go.
        canvas.draggingExited(drag)
        XCTAssertFalse(canvas.over.isTaken)
    }

    func testCopyingAndCuttingALine() throws {
        try openDocument(try letter())
        try writeIn("euro")
        canvas.run(.escape)
        XCTAssertTrue(menuBar(#selector(CanvasView.copy(_:))))
        XCTAssertEqual(ObjectClipboard.board.string(forType: .string), Self.words[1])
        XCTAssertTrue(menuBar(#selector(CanvasView.paste(_:))))
        XCTAssertEqual(objects.count, 1, "a text like it")
        undo.undo()
        try writeIn("euro")
        canvas.run(.escape)
        XCTAssertTrue(menuBar(#selector(CanvasView.cut(_:))))
        XCTAssertEqual(pieces.count, 4)
        // In the line of another, as words.
        try writeIn("Mario")
        try press(.end)
        canvas.paste(nil)
        XCTAssertEqual(written, Self.words[0] + Self.words[1])
    }

    func testCopyingAnImage() throws {
        try openDocument(try letter())
        try click(0, try middle(try picture()))
        ObjectClipboard.board.clearContents()
        canvas.copy(nil)
        settle { ObjectClipboard.board.data(forType: .png) != nil }
        let copied = try XCTUnwrap(NSBitmapImageRep(data: try XCTUnwrap(ObjectClipboard.board.data(forType: .png))))
        XCTAssertEqual([copied.pixelsWide, copied.pixelsHigh], [240, 160], "all the pixels that it has in the document")
        let corner = try XCTUnwrap(copied.colorAt(x: copied.pixelsWide / 4, y: copied.pixelsHigh / 4)?.usingColorSpace(.sRGB))
        XCTAssertGreaterThan(corner.blueComponent, 0.7, "blue is above on the left, as on the page: \(corner)")
        canvas.paste(nil)
        settle { self.objects.count == 1 }
        XCTAssertEqual(objects[0].kind, .image)
        XCTAssertEqual(pieces.count, 5)
        try click(0, CGPoint(x: Self.image.minX + 3, y: Self.image.minY + 3))
        canvas.cut(nil)
        settle { self.pieces.count == 4 || self.objects.isEmpty }
    }

    /// The pixels of an image come from the engine after the keys, and the person has copied something else meanwhile, in
    /// this program or in another.
    func testSomethingNewerInTheClipboardStays() throws {
        for command in [.copy, .cut] as [EditorCommand] {
            try openDocument(try letter())
            try click(0, try middle(try picture()))
            canvas.run(command)
            ObjectClipboard.board.clearContents()
            ObjectClipboard.board.setString("newer", forType: .string)
            let toast = try XCTUnwrap(descendants(controller.editor.view, of: ToastView.self).first)
            settle { !toast.isHidden }
            settle()
            XCTAssertEqual(descendants(toast, of: NSTextField.self).first?.stringValue, text("app.editor.image-not-copied-meanwhile"))
            XCTAssertEqual(ObjectClipboard.board.string(forType: .string), "newer", "\(command)")
            XCTAssertNil(ObjectClipboard.board.data(forType: .png))
            XCTAssertEqual(pieces.count, 5, "it is still on the page")
            XCTAssertFalse(undo.canUndo)
            // Again, and nothing else happens.
            canvas.run(command)
            settle { ObjectClipboard.board.data(forType: .png) != nil }
            XCTAssertEqual(pieces.count, command == .cut ? 4 : 5)
        }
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

    /// Where the input method puts its window: on the letters, at every size and also when they go down the page.
    func testWhereTheLettersOfALineAre() throws {
        try openDocument(try letter())
        for (page, zoom) in [(0, 0.6), (0, 1.7), (1, 0.6), (1, 1.7)] as [(UInt32, Double)] {
            canvas.run(.zoom(zoom: zoom))
            workspace.edit { $0.goTo(page: page) }
            settle { self.pieces.contains { $0.page == page } }
            let piece = try XCTUnwrap(pieces.first { $0.page == page && $0.name.contains("fox") })
            workspace.edit { _ = $0.focus(id: piece.id) }
            canvas.run(.editText)
            settle { self.editor.typing() != nil }
            let there = try XCTUnwrap(pieces.first { $0.id == piece.id }).place.cgRect
            let whole = controller.window!.convertToScreen(canvas.convert(there, to: nil))
            let all = canvas.firstRect(forCharacterRange: NSRange(location: 0, length: Self.words[2].count), actualRange: nil)
            assertEqual(all, whole, 2)
            canvas.setMarkedText("xy", selectedRange: NSRange(location: 2, length: 0), replacementRange: NSRange(location: 0, length: 3))
            let marked = canvas.firstRect(forCharacterRange: canvas.markedRange(), actualRange: nil)
            XCTAssertTrue(whole.insetBy(dx: -2, dy: -2).contains(marked), "\(marked) in \(whole)")
            // The words begin on the left, or above on the page that is turned.
            if page == 0 { XCTAssertEqual(marked.minX, whole.minX, accuracy: 3) } else { XCTAssertEqual(marked.maxY, whole.maxY, accuracy: 3) }
            XCTAssertEqual(canvas.characterIndex(for: NSPoint(x: whole.midX, y: page == 0 ? whole.midY : whole.minY + 1)) > 10, true)
            canvas.unmarkText()
            canvas.run(.escape)
            while undo.canUndo { undo.undo() }
        }
    }

    func testTheMenuOfALineAndOfAnImage() throws {
        try openDocument(try letter())
        func titles(_ piece: EditorObject) throws -> [String] {
            let at = try middle(piece)
            let event = try mouse(.rightMouseDown, try place(0, at.x, at.y))
            let menu = try XCTUnwrap(canvas.menu(for: event))
            return menu.items.filter(\.isEnabled).map(\.title)
        }
        func label(_ command: EditorCommand) throws -> String { try XCTUnwrap(editor.item(command: command)?.label) }
        let ofLine = try titles(try line("euro"))
        XCTAssertTrue(try line("euro").isSelected)
        for command in [.cut, .copy, .delete] as [EditorCommand] { XCTAssertTrue(ofLine.contains(try label(command)), "\(ofLine)") }
        XCTAssertFalse(ofLine.contains(try label(.replaceImage)))
        let ofImage = try titles(try picture())
        for command in [.replaceImage, .copy, .delete, .turn(degrees: 90)] as [EditorCommand] {
            XCTAssertTrue(ofImage.contains(try label(command)), "\(ofImage)")
        }
    }

    /// The pictures of what was in the hand are not kept.
    func testTheMemoryComesBack() throws {
        try openDocument(try letter())
        settleSharp()
        for step in 0..<6 { try pull(try picture(), by: CGPoint(x: step % 2 == 0 ? 20 : -20, y: 0)) }
        settleInPage()
        let limit = Date().addingTimeInterval(8)
        while canvas.painter.keptImages > 0, Date() < limit { RunLoop.main.run(until: Date().addingTimeInterval(0.1)) }
        XCTAssertEqual(canvas.painter.keptImages, 0)
    }
}
