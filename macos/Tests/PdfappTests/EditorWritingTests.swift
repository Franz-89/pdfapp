import AppKit
import PDFKit
import PdfappCore
import UniformTypeIdentifiers
import XCTest

@testable import Pdfapp

/// Writing on a page, with the keys and as the input methods of the system do.
@MainActor
final class EditorWritingTests: EditorTestCase {
    private let nowhere = NSRange(location: NSNotFound, length: 0)
    private var written: String? { editor.typing()?.text }

    private func startWriting(at: CGPoint = CGPoint(x: 100, y: 100)) throws {
        choose(.text)
        try click(0, at)
        XCTAssertTrue(editor.isWriting())
    }

    private func select(_ range: NSRange) { workspace.edit { $0.selectText(span: EditorSpan(range)!) } }

    private func type(_ text: String) throws {
        for letter in text { try press(String(letter)) }
    }

    /// The text of the saved file, as another program reads it.
    private func saved() throws -> String {
        try XCTUnwrap(PDFDocument(url: try save())?.string)
    }

    func testTypingWithTheKeys() throws {
        try open(try contract())
        XCTAssertNil(canvas.inputContext, "outside of a text the keys are commands")
        try startWriting()
        XCTAssertNotNil(canvas.inputContext)
        try type("Mario Rossi")
        XCTAssertEqual(written, "Mario Rossi")
        try press("\u{7f}", code: 51)
        try press("\r", code: 36)
        try type("2026")
        XCTAssertEqual(written, "Mario Ross\n2026")
        try press("\u{1b}", code: 53)
        XCTAssertFalse(editor.isWriting())
        XCTAssertEqual(objects.count, 1)
        XCTAssertTrue(objects[0].name.contains("Mario Ross 2026"), objects[0].name)
        // Enter on it goes on writing, with the caret at the end.
        try press("\r", code: 36)
        try type("!")
        XCTAssertEqual(written, "Mario Ross\n2026!")
        let undo = try XCTUnwrap(controller.window?.undoManager)
        undo.undo()
        XCTAssertEqual(written, "Mario Ross\n2026")
        XCTAssertTrue(try saved().contains("Mario Ross"))
    }

    func testTheCommandsOfAText() throws {
        try open(try contract())
        try startWriting()
        canvas.insertText("one two three", replacementRange: nowhere)
        func does(_ name: String) { canvas.doCommand(by: Selector((name))) }
        for (command, selected) in [
            ("moveWordLeftAndModifySelection:", NSRange(location: 8, length: 5)),
            ("moveToBeginningOfLine:", NSRange(location: 0, length: 0)),
            ("moveWordRight:", NSRange(location: 3, length: 0)),
            ("moveRightAndModifySelection:", NSRange(location: 3, length: 1)),
            ("moveToEndOfDocument:", NSRange(location: 13, length: 0)),
            ("moveToBeginningOfDocumentAndModifySelection:", NSRange(location: 0, length: 13)),
            ("moveToRightEndOfLine:", NSRange(location: 13, length: 0)),
            // The keys Home and End.
            ("scrollToBeginningOfDocument:", NSRange(location: 0, length: 0)),
            ("scrollToEndOfDocument:", NSRange(location: 13, length: 0)),
        ] {
            does(command)
            XCTAssertEqual(canvas.selectedRange(), selected, command)
        }
        does("deleteWordBackward:")
        XCTAssertEqual(written, "one two ")
        does("deleteToBeginningOfLine:")
        XCTAssertEqual(written, "")
        does("insertTab:")
        does("noop:")
        XCTAssertEqual(written, "\t")
        does("cancelOperation:")
        XCTAssertFalse(editor.isWriting())
    }

    /// As the dead keys and the Japanese keyboard do.
    func testComposing() throws {
        try open(try contract())
        try startWriting()
        canvas.insertText("Per", replacementRange: nowhere)
        canvas.setMarkedText("´", selectedRange: NSRange(location: 1, length: 0), replacementRange: nowhere)
        XCTAssertTrue(canvas.hasMarkedText())
        XCTAssertEqual(canvas.markedRange(), NSRange(location: 3, length: 1))
        canvas.insertText("é", replacementRange: nowhere)
        XCTAssertFalse(canvas.hasMarkedText())
        XCTAssertEqual(written, "Peré")
        // The accents of a key held down take the place of the letter that is already there.
        canvas.insertText("è", replacementRange: NSRange(location: 3, length: 1))
        XCTAssertEqual(written, "Perè")

        // Seen while it is composed, and told when it is confirmed: the fonts do not have it.
        canvas.setMarkedText("にほん", selectedRange: NSRange(location: 3, length: 0), replacementRange: nowhere)
        XCTAssertEqual(written, "Perèにほん")
        let marks = canvas.frameShown?.pages.flatMap(\.marks) ?? []
        XCTAssertTrue(marks.contains { if case .letters = $0 { true } else { false } })
        XCTAssertTrue(marks.contains { if case .underline = $0 { true } else { false } })
        XCTAssertNil(controller.editor.scroll.warning)
        canvas.insertText("日本", replacementRange: nowhere)
        XCTAssertEqual(written, "Perè")
        let warning = try XCTUnwrap(controller.editor.scroll.warning)
        XCTAssertTrue(warning.words.contains("日"), warning.words)
        XCTAssertTrue(controller.editor.scroll.bounds.contains(warning.frame))
        // Outside of the first plane of Unicode places are counted by twos.
        canvas.setMarkedText("😀a", selectedRange: NSRange(location: 3, length: 0), replacementRange: nowhere)
        XCTAssertEqual(canvas.markedRange(), NSRange(location: 4, length: 3))
        canvas.unmarkText()
        XCTAssertEqual(written, "Perèa")
    }

    /// Whatever comes in the middle of a composition, the input method never writes again what is already there.
    func testACommandDuringAComposition() throws {
        try open(try contract())
        let commands: [(String, () throws -> Void)] = [
            ("a click", { try self.click(0, CGPoint(x: 400, y: 450)) }),
            ("undo", { self.controller.window?.undoManager?.undo() }),
            ("a menu", { self.canvas.run(.bold) }),
            ("the focus", { self.controller.window?.makeFirstResponder(nil) }),
            ("the window", { self.controller.windowDidResignKey(Notification(name: NSWindow.didResignKeyNotification)) }),
            ("the panel", { self.workspace.edit { $0.change(change: .textSize(points: 20)) } }),
        ]
        for (name, command) in commands {
            controller.window?.makeFirstResponder(canvas)
            canvas.run(.escape)
            canvas.run(.escape)
            try startWriting()
            canvas.insertText("a", replacementRange: nowhere)
            canvas.setMarkedText("´", selectedRange: NSRange(location: 1, length: 0), replacementRange: nowhere)
            try command()
            XCTAssertFalse(canvas.hasMarkedText(), name)
            XCTAssertFalse(editor.mustFinishInputMethod(), name)
            XCTAssertNotEqual(written, "a´´", name)
        }
    }

    func testWhereTheLettersAre() throws {
        try open(try contract())
        try startWriting()
        canvas.insertText("Mario Rossi", replacementRange: nowhere)
        var actual = NSRange()
        let first = canvas.firstRect(forCharacterRange: NSRange(location: 0, length: 5), actualRange: &actual)
        let last = canvas.firstRect(forCharacterRange: NSRange(location: 6, length: 5), actualRange: nil)
        XCTAssertGreaterThan(first.width, 10)
        XCTAssertGreaterThan(last.minX, first.maxX - 1)
        XCTAssertEqual(canvas.characterIndex(for: NSPoint(x: last.minX + 1, y: last.midY)), 6)
        XCTAssertEqual(canvas.attributedSubstring(forProposedRange: NSRange(location: 6, length: 99), actualRange: &actual)?.string, "Rossi")
        XCTAssertEqual(actual, NSRange(location: 6, length: 5))
        // Over two lines the rectangle is of the first, and it says so.
        canvas.insertText("\nMilano", replacementRange: NSRange(location: 11, length: 0))
        _ = canvas.firstRect(forCharacterRange: NSRange(location: 6, length: 9), actualRange: &actual)
        XCTAssertEqual(NSIntersectionRange(actual, NSRange(location: 12, length: 6)).length, 0, "\(actual)")
        XCTAssertEqual(actual.location, 6)
        // With the pointer: a word with two clicks.
        let at = canvas.convert(controller.window!.convertPoint(fromScreen: NSPoint(x: last.midX, y: last.midY)), from: nil)
        for clicks in 1...2 {
            try send(try mouse(.leftMouseDown, canvas.convert(at, to: nil), clicks: clicks))
            try send(try mouse(.leftMouseUp, canvas.convert(at, to: nil), clicks: clicks))
        }
        XCTAssertEqual(canvas.selectedRange(), NSRange(location: 6, length: 5))
        XCTAssertFalse(canvas.caret.layer.isHidden == false, "a selection has no caret")
    }

    func testTheCaretIsThereAndGoesWithTheKeys() throws {
        try open(try contract())
        try startWriting()
        XCTAssertFalse(canvas.caret.layer.isHidden)
        XCTAssertNotNil(canvas.caret.layer.animation(forKey: "blink"))
        controller.window?.makeFirstResponder(nil)
        // The keys go elsewhere.
        settle { self.canvas.caret.layer.isHidden }
        XCTAssertTrue(editor.isWriting(), "but the text goes on")
        controller.window?.makeFirstResponder(canvas)
        settle { !self.canvas.caret.layer.isHidden }
    }

    func testTheClipboardOfAText() throws {
        try open(try contract())
        try startWriting()
        canvas.insertText("Mario Rossi", replacementRange: nowhere)
        canvas.doCommand(by: #selector(NSResponder.moveWordLeftAndModifySelection(_:)))
        canvas.cut(nil)
        XCTAssertEqual(written, "Mario ")
        XCTAssertEqual(ObjectClipboard.board.string(forType: .string), "Rossi")
        let styled = NSAttributedString(string: "Bianchi\r\nMilano", attributes: [.font: NSFont.boldSystemFont(ofSize: 40)])
        ObjectClipboard.board.clearContents()
        ObjectClipboard.board.writeObjects([styled])
        canvas.paste(nil)
        XCTAssertEqual(written, "Mario Bianchi\nMilano", "plain, and the ends of the lines alike")
        canvas.selectAll(nil)
        XCTAssertTrue(canvas.writeSelection(to: ObjectClipboard.board, types: [.string]), "services")
        XCTAssertTrue(canvas.validRequestor(forSendType: .string, returnType: .string) as AnyObject === canvas)
    }

    func testTheStyleWhileWriting() throws {
        try open(try contract())
        try startWriting()
        canvas.insertText("Mario", replacementRange: nowhere)
        let buttons = descendants(controller.window?.contentView, of: NSButton.self)
        let bold = try XCTUnwrap(buttons.first { $0.accessibilityLabel() == text("app.editor.property.bold") })
        bold.performClick(nil)
        XCTAssertEqual(bold.state, .on)
        XCTAssertEqual(editor.typing()?.font.bold, true)
        XCTAssertTrue(editor.isWriting())
        XCTAssertTrue(controller.window?.firstResponder === canvas)
        canvas.insertText("!", replacementRange: nowhere)
        XCTAssertEqual(written, "Mario!")
        let fonts = try XCTUnwrap(descendants(controller.window?.contentView, of: NSPopUpButton.self).first {
            $0.accessibilityLabel() == text("app.editor.property.font")
        } as NSControl? ?? descendants(controller.window?.contentView, of: NSSegmentedControl.self).first {
            $0.accessibilityLabel() == text("app.editor.property.font")
        })
        if let popUp = fonts as? NSPopUpButton { popUp.selectItem(at: 1) } else { (fonts as? NSSegmentedControl)?.selectedSegment = 1 }
        fonts.sendAction(fonts.action, to: fonts.target)
        XCTAssertEqual(editor.typing()?.font.family, .serif)
    }

    func testTheTextIsSaid() throws {
        try open(try contract())
        try startWriting()
        canvas.insertText("one\ntwo words", replacementRange: nowhere)
        let field = try XCTUnwrap(canvas.accessibilityFocusedUIElement as? SpokenText)
        XCTAssertEqual(field.accessibilityRole(), .textArea)
        XCTAssertEqual(field.accessibilityValue() as? String, "one\ntwo words")
        XCTAssertEqual(field.accessibilityInsertionPointLineNumber(), 1)
        XCTAssertEqual(field.accessibilityRange(forLine: 1), NSRange(location: 4, length: 9))
        XCTAssertEqual(field.accessibilityString(for: NSRange(location: 4, length: 3)), "two")
        let two = field.accessibilityFrame(for: NSRange(location: 4, length: 3))
        let one = field.accessibilityFrame(for: NSRange(location: 0, length: 3))
        XCTAssertLessThan(two.midY, one.midY, "the screen goes up")
        XCTAssertTrue(field.accessibilityFrame().insetBy(dx: -3, dy: -3).contains(one))
        XCTAssertEqual(field.accessibilityRange(for: NSPoint(x: one.minX + 1, y: one.midY)).location, 0)
        field.setAccessibilitySelectedTextRange(NSRange(location: 0, length: 3))
        XCTAssertEqual(field.accessibilitySelectedText(), "one")
        field.setAccessibilitySelectedText("1")
        XCTAssertEqual(written, "1\ntwo words")
        canvas.run(.escape)
        XCTAssertFalse(canvas.accessibilityFocusedUIElement is SpokenText)
    }

    /// The caret is where the next letter goes, at every width of the box and at every zoom, because one computation does it all.
    func testWritingManyTimes() throws {
        try open(try contract())
        for round in 0..<15 {
            try startWriting(at: CGPoint(x: 80 + round * 10, y: 80 + round * 20))
            try type("àb c\(round)")
            XCTAssertEqual(written, "àb c\(round)")
            canvas.setMarkedText("n", selectedRange: NSRange(location: 1, length: 0), replacementRange: nowhere)
            canvas.insertText("ñ", replacementRange: nowhere)
            XCTAssertEqual(written, "àb c\(round)ñ")
            canvas.run(.escape)
            XCTAssertEqual(objects.count, round + 1)
        }
    }

    // MARK: Images

    func testPicturesFromElsewhere() throws {
        try open(try contract())
        let board = ObjectClipboard.board
        // As a program that copies a picture does.
        let photo = try image("photo.jpg", .jpeg, size: CGSize(width: 80, height: 60))
        for (type, bytes) in [
            (NSPasteboard.PasteboardType.png, NSBitmapImageRep(data: try Data(contentsOf: photo))?.representation(using: .png, properties: [:])),
            (.tiff, NSImage(contentsOf: photo)?.tiffRepresentation), (CanvasView.jpeg, try Data(contentsOf: photo)),
        ] {
            board.clearContents()
            board.setData(try XCTUnwrap(bytes), forType: type)
            let before = objects.count
            canvas.paste(nil)
            settle { self.objects.count == before + 1 }
        }
        // As Finder does.
        board.clearContents()
        board.writeObjects([photo as NSURL])
        canvas.paste(nil)
        settle { self.objects.count == 4 }
        XCTAssertTrue(objects.allSatisfy { $0.name.contains(text("app.editor.object.image")) })
    }

    /// As the system does while something is dragged over the page.
    func testAPictureIsLetGoOnThePage() throws {
        try open(try contract())
        let drag = Drag(controller.window!, name: "pdfapp-drag-\(getpid())")
        drag.draggingPasteboard.clearContents()
        drag.draggingPasteboard.writeObjects([try image("logo.png", .png, size: CGSize(width: 60, height: 40)) as NSURL])
        drag.draggingLocation = try place(0, 300, 250)
        XCTAssertEqual(canvas.draggingEntered(drag), .copy)
        XCTAssertEqual(canvas.draggingUpdated(drag), .copy)
        XCTAssertTrue(canvas.performDragOperation(drag))
        settle { self.objects.count == 1 }
        let box = try box(objects[0])
        XCTAssertEqual(box.midX, 300, accuracy: 1)
        XCTAssertEqual(box.midY, 250, accuracy: 1)

        drag.draggingPasteboard.clearContents()
        drag.draggingPasteboard.writeObjects([try pdf("other.pdf") as NSURL])
        XCTAssertEqual(canvas.draggingEntered(drag), [], "one document at a time")
        drag.draggingPasteboard.clearContents()
        drag.draggingPasteboard.setString("words", forType: .string)
        XCTAssertEqual(canvas.draggingEntered(drag), [])
    }

    func testAPhotoOfAPhone() throws {
        let photo = try image("photo.heic", .heic, size: CGSize(width: 400, height: 300))
        try open(try contract())
        workspace.edit { $0.addImages(paths: [photo.path], at: nil) }
        settle { self.objects.count == 1 }
        let box = try box(objects[0])
        XCTAssertEqual(box.width / box.height, 4.0 / 3, accuracy: 0.05)
        _ = try save()
    }

    func testAPictureOfAnotherKindFromAFile() throws {
        let scan = try image("scan.tiff", .tiff, size: CGSize(width: 300, height: 200))
        try open(try contract())
        let board = ObjectClipboard.board
        board.clearContents()
        board.writeObjects([scan as NSURL])
        XCTAssertTrue(canvas.drop(board, at: EditorPoint(canvas.convert(try place(0, 300, 250), from: nil))))
        settle { self.objects.count == 1 }
        XCTAssertEqual(try box(objects[0]).midX, 300, accuracy: 1)
        canvas.paste(nil)
        settle { self.objects.count == 2 }
        _ = try save()
        // One that is not what its name says is told, and not lost in silence.
        let fake = folder.appendingPathComponent("fake.tiff")
        try Data("not a picture".utf8).write(to: fake)
        canvas.addImages([fake], at: nil)
        let toast = try XCTUnwrap(descendants(controller.editor.view, of: ToastView.self).first)
        settle { !toast.isHidden }
        XCTAssertEqual(objects.count, 2)
    }

    /// After a letter only what is new is asked for: what is spoken, and the small picture, have to follow all the same.
    func testWhatFollowsTheLettersIsNotLeftBehind() throws {
        try open(try contract())
        try startWriting()
        try type("one")
        let first = try XCTUnwrap(canvas.accessibilityFocusedUIElement as? SpokenText)
        try type(" two")
        XCTAssertTrue(canvas.accessibilityFocusedUIElement as? SpokenText === first, "who listens keeps their place")
        XCTAssertEqual(first.accessibilityValue() as? String, "one two")
        XCTAssertEqual(first.accessibilitySelectedTextRange(), NSRange(location: 7, length: 0))
        let small = try XCTUnwrap(controller.editor.thumbnails.addedForTests(0))
        settle { self.controller.editor.thumbnails.addedForTests(0) != small }

        canvas.run(.escape)
        try startWriting(at: CGPoint(x: 100, y: 400))
        try type("three")
        let second = try XCTUnwrap(canvas.accessibilityFocusedUIElement as? SpokenText)
        XCTAssertFalse(second === first)
        // From a text straight to the other.
        try click(0, CGPoint(x: 104, y: 106), clicks: 2)
        try type("x")
        XCTAssertTrue(written?.contains("x") == true && written?.contains("three") == false, written ?? "nothing")
        XCTAssertEqual((canvas.accessibilityFocusedUIElement as? SpokenText)?.accessibilityValue() as? String, written)
    }

    /// ⌃T, ⌃K and ⌃Y.
    func testTheKeysOfTheOldTerminals() throws {
        try open(try contract())
        try startWriting()
        func does(_ name: String) { canvas.doCommand(by: Selector((name))) }
        canvas.insertText("teh", replacementRange: nowhere)
        does("transpose:")
        XCTAssertEqual(written, "the", "at the end, the two before")
        select(NSRange(location: 1, length: 0))
        does("transpose:")
        XCTAssertEqual(written, "hte")
        XCTAssertEqual(canvas.selectedRange(), NSRange(location: 2, length: 0), "after both")
        select(NSRange(location: 0, length: 0))
        does("transpose:")
        XCTAssertEqual(written, "hte", "there is nothing before")
        canvas.selectAll(nil)
        canvas.insertText("ae\u{301}", replacementRange: nowhere)
        does("transpose:")
        XCTAssertEqual(written, "e\u{301}a", "a letter of two parts is one")

        canvas.selectAll(nil)
        canvas.insertText("one two\nthree", replacementRange: nowhere)
        select(NSRange(location: 3, length: 0))
        does("deleteToEndOfParagraph:")
        XCTAssertEqual(written, "one\nthree")
        does("moveToEndOfDocument:")
        does("yank:")
        XCTAssertEqual(written, "one\nthree two")
        does("deleteWordBackward:")
        does("yank:")
        XCTAssertEqual(written, "one\nthree  two", "one word is not kept")

        // Twice one after the other, and then after something else.
        canvas.selectAll(nil)
        canvas.insertText("one\ntwo\nthree", replacementRange: nowhere)
        does("moveToBeginningOfDocument:")
        for _ in 0..<2 { does("deleteToEndOfParagraph:") }
        XCTAssertEqual(written, "two\nthree", "at the end of a line, only its end")
        does("deleteToEndOfParagraph:")
        XCTAssertEqual(written, "\nthree")
        does("yank:")
        XCTAssertEqual(written, "one\ntwo\nthree", "all the pieces")
        does("moveToBeginningOfDocument:")
        does("deleteToEndOfParagraph:")
        does("moveToEndOfDocument:")
        does("deleteToBeginningOfParagraph:")
        does("yank:")
        XCTAssertEqual(written, "\ntwo\nthree", "only the last")
    }

    func testNothingIsCutWithoutTheClipboard() throws {
        try open(try contract())
        try make(.ellipse, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
        let free = ObjectClipboard.board
        let busy = NSPasteboard(name: .init("pdfapp-tests-busy-\(getpid())"))
        object_setClass(busy, BusyPasteboard.self)
        ObjectClipboard.board = busy
        canvas.cut(nil)
        XCTAssertEqual(objects.count, 1, "it would be nowhere")
        let toast = try XCTUnwrap(descendants(controller.editor.view, of: ToastView.self).first)
        XCTAssertFalse(toast.isHidden)
        try startWriting(at: CGPoint(x: 100, y: 300))
        canvas.insertText("Mario", replacementRange: nowhere)
        canvas.selectAll(nil)
        canvas.cut(nil)
        XCTAssertEqual(written, "Mario")

        ObjectClipboard.board = free
        canvas.cut(nil)
        XCTAssertEqual(written, "")
        XCTAssertEqual(free.string(forType: .string), "Mario")
        canvas.run(.escape)
        workspace.edit { _ = $0.focus(id: $0.objects().added[0].id) }
        canvas.cut(nil)
        XCTAssertEqual(objects.count, 0)
        controller.window?.undoManager?.undo()
        XCTAssertEqual(objects.count, 1, "the cut is one step")
    }

    func testWhatIsNotAPictureIsTold() throws {
        let fake = folder.appendingPathComponent("false.png")
        try Data("not a picture".utf8).write(to: fake)
        try open(try contract())
        workspace.edit { $0.addImages(paths: [fake.path], at: nil) }
        settle()
        XCTAssertEqual(objects.count, 0)
        let toast = try XCTUnwrap(descendants(controller.editor.view, of: ToastView.self).first)
        XCTAssertFalse(toast.isHidden)
    }

    func testTheToolForPicturesOpensThePanel() throws {
        try open(try contract())
        choose(.image)
        settle { self.controller.window?.attachedSheet is NSOpenPanel }
        XCTAssertEqual(Self.inSight(), [])
        controller.window?.attachedSheet.map { controller.window?.endSheet($0) }
    }
}

/// Something dragged over the window.
@MainActor
private final class Drag: NSObject, @preconcurrency NSDraggingInfo {
    let draggingPasteboard: NSPasteboard
    let draggingDestinationWindow: NSWindow?
    var draggingLocation = NSPoint.zero
    let draggingSourceOperationMask: NSDragOperation = .copy
    let draggedImage: NSImage? = nil
    var draggedImageLocation: NSPoint { draggingLocation }
    let draggingSource: Any? = nil
    let draggingSequenceNumber = 1
    var draggingFormation = NSDraggingFormation.default
    var animatesToDestination = false
    var numberOfValidItemsForDrop = 1
    let springLoadingHighlight = NSSpringLoadingHighlight.none

    init(_ window: NSWindow, name: String) {
        draggingDestinationWindow = window
        draggingPasteboard = NSPasteboard(name: .init(name))
    }

    func slideDraggedImage(to point: NSPoint) {}
    func resetSpringLoading() {}
    func enumerateDraggingItems(
        options: NSDraggingItemEnumerationOptions, for view: NSView?, classes: [AnyClass],
        searchOptions: [NSPasteboard.ReadingOptionKey: Any], using block: (NSDraggingItem, Int, UnsafeMutablePointer<ObjCBool>) -> Void
    ) {}
}

/// Another program is keeping it.
private final class BusyPasteboard: NSPasteboard {
    override func setString(_ string: String, forType type: NSPasteboard.PasteboardType) -> Bool { false }
}
