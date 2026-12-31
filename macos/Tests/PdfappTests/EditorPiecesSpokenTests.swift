import AppKit
import PdfappCore
import XCTest

@testable import Pdfapp

/// The lines and the images of a document for who does not see the screen, and for the services of the Mac.
@MainActor
final class EditorPiecesSpokenTests: DocumentCase {
    private func said(_ page: Int = 0) throws -> [SpokenObject] {
        let pages = try XCTUnwrap(canvas.accessibilityChildren() as? [NSAccessibilityElement])
        return try XCTUnwrap(pages[page].accessibilityChildren() as? [SpokenObject])
    }

    private func onScreen(_ piece: EditorObject) -> NSRect {
        controller.window!.convertToScreen(canvas.convert(piece.place.cgRect, to: nil))
    }

    func testEveryLineAndImageIsSaid() throws {
        try openDocument(try letter())
        let there = pieces.filter { $0.page == 0 }
        let said = try said()
        XCTAssertEqual(said.map { $0.accessibilityLabel() }, there.map(\.name))
        XCTAssertTrue(said[0].accessibilityLabel()?.contains(Self.words[0]) == true)
        for (element, piece) in zip(said, there) {
            assertEqual(element.accessibilityFrame(), onScreen(piece))
            let middle = NSPoint(x: element.accessibilityFrame().midX, y: element.accessibilityFrame().midY)
            XCTAssertTrue(canvas.accessibilityHitTest(middle) as AnyObject === element)
        }
        XCTAssertEqual(said.map { $0.accessibilityRole() }, there.map { $0.kind == .line ? .staticText : .image })
        // It follows the pages, and is the same element.
        workspace.edit { $0.scrollBy(x: 0, y: 80) }
        assertEqual(said[1].accessibilityFrame(), onScreen(try line("euro")))
        canvas.run(.zoom(zoom: 0.5))
        assertEqual(said[1].accessibilityFrame(), onScreen(try line("euro")))
        XCTAssertTrue(try self.said()[1] === said[1])
    }

    /// From an image to the next, without going through the lines.
    func testTheImagesOneAfterTheOther() throws {
        try openDocument(try letter())
        try make(.rectangle, from: CGPoint(x: 400, y: 300), to: CGPoint(x: 450, y: 340))
        canvas.addImages([try otherPicture()], at: nil)
        settle { self.objects.count == 2 }
        let rotor = try XCTUnwrap(canvas.accessibilityCustomRotors().first)
        XCTAssertEqual(rotor.type, .image)
        func found(from: Any?, _ way: NSAccessibilityCustomRotor.SearchDirection, _ words: String = "") -> SpokenObject? {
            let search = NSAccessibilityCustomRotor.SearchParameters()
            search.currentItem = (from as? SpokenObject).map { NSAccessibilityCustomRotor.ItemResult(targetElement: $0) }
            (search.searchDirection, search.filterString) = (way, words)
            return rotor.itemSearchDelegate?.rotor(rotor, resultFor: search)?.targetElement as? SpokenObject
        }
        let first = try XCTUnwrap(found(from: nil, .next))
        XCTAssertEqual(first.object.kind, .image)
        let second = try XCTUnwrap(found(from: first, .next))
        XCTAssertEqual(second.object.kind, .picture)
        XCTAssertNil(found(from: second, .next))
        XCTAssertTrue(found(from: second, .previous) === first)
        XCTAssertTrue(found(from: nil, .previous) === second)
        XCTAssertNil(found(from: nil, .next, "nothing like this"))
    }

    func testWritingInALineIsAField() throws {
        try openDocument(try letter())
        let element = try said()[1]
        XCTAssertTrue(element.accessibilityPerformPress())
        settle { self.editor.typing() != nil }
        let field = try XCTUnwrap(canvas.accessibilityFocusedUIElement as? SpokenText)
        XCTAssertEqual(field.accessibilityValue() as? String, Self.words[1])
        XCTAssertEqual(field.accessibilityRole(), .textField)
        field.setAccessibilitySelectedTextRange(NSRange(location: 0, length: 5))
        // As who dictates from another program does.
        field.setAccessibilitySelectedText("Sum")
        XCTAssertEqual(written, "Sum to pay: 1250 euro")
        XCTAssertTrue(field.accessibilityFrame().insetBy(dx: -3, dy: -3).contains(field.accessibilityFrame(for: NSRange(location: 4, length: 2))))
        canvas.run(.escape)
        XCTAssertFalse(canvas.accessibilityFocusedUIElement is SpokenText)
        let delete = try XCTUnwrap(try said()[1].accessibilityCustomActions()?.first { $0.name == text("app.menu.remove") })
        XCTAssertEqual(delete.handler?(), true)
        XCTAssertEqual(pieces.count, 4)
        XCTAssertEqual(element.accessibilityFrame(), .zero, "it is no longer there")
    }

    /// What VoiceOver is told while a person clicks, writes and scrolls.
    func testWhoListensIsToldOnlyWhatHasChanged() throws {
        try openDocument(try letter())
        _ = try said()
        var told: [(element: Any, what: NSAccessibility.Notification)] = []
        canvas.spoken.tell = { told.append(($0, $1)) }
        try writeIn("euro")
        settle()
        let focus = told.filter { $0.what == .focusedUIElementChanged }
        XCTAssertTrue(focus.last?.element is SpokenText, "the field, when its letters have come: \(told)")
        told = []
        canvas.insertText("x", replacementRange: nowhere)
        settle()
        XCTAssertTrue(told.contains { $0.what == .valueChanged && $0.element is SpokenText })
        XCTAssertFalse(told.contains { $0.what == .focusedUIElementChanged })
        canvas.run(.escape)
        XCTAssertTrue(told.last { $0.what == .focusedUIElementChanged }.map { !($0.element is SpokenText) } == true)
        settleInPage()
        told = []
        for _ in 0..<5 { workspace.edit { $0.scrollBy(x: 0, y: 10) } }
        XCTAssertEqual(told.count, 0, "nothing for a movement: \(told)")
        // One that goes is told, once.
        try click(0, try middle(try line("fox")))
        settleInPage()
        workspace.edit { _ = $0.focus(id: try! self.line("fox").id) }
        canvas.run(.delete)
        XCTAssertEqual(told.filter { $0.what == .uiElementDestroyed }.count, 1)
    }

    /// Who reads the screen asks for all the elements at once, and then for each. And nobody pays when nobody asks.
    func testAPageWithTwoThousandLines() throws {
        try openDocument(try crowded())
        XCTAssertEqual(pieces.count, 2000)
        let yard = try Self.yardstick()
        func cost(_ work: () throws -> Void) rethrows -> Double {
            let start = Self.worked()
            try work()
            return (Self.worked() - start) / yard
        }
        func scrolled() { for step in 0..<20 { workspace.edit { $0.scrollBy(x: 0, y: step % 2 == 0 ? 3 : -3) } } }
        let silent = cost(scrolled)
        var elements: [SpokenObject] = []
        let first = try cost { elements = try self.said() }
        XCTAssertEqual(elements.count, 2000)
        let frames = cost { elements.forEach { _ = ($0.accessibilityFrame(), $0.accessibilityLabel(), $0.isAccessibilityFocused()) } }
        let heard = cost(scrolled)
        let selecting = try cost { try self.click(0, try self.middle(try self.line("n 777"))) }
        XCTAssertLessThan(first, 10)
        XCTAssertLessThan(frames, 5)
        XCTAssertLessThan(heard, silent * 2 + 2, "a movement makes the list again")
    }

    func testTheWordUnderThePointer() throws {
        try openDocument(try letter())
        try writeIn("fox")
        let fox = (Self.words[2] as NSString).range(of: "brown")
        let there = try XCTUnwrap(editor.textQuads(span: EditorSpan(fox)!).first?.bounds)
        let found = try XCTUnwrap(canvas.wordToLookUp(at: EditorPoint(CGPoint(x: there.midX, y: there.midY))))
        XCTAssertEqual(found.words.string, "brown")
        XCTAssertEqual(found.baseline.x, there.minX, accuracy: 0.5)
        XCTAssertGreaterThan(found.baseline.y, there.midY)
        XCTAssertLessThan(found.baseline.y, there.maxY)
        XCTAssertNil(canvas.wordToLookUp(at: EditorPoint(CGPoint(x: there.midX, y: there.maxY + 60))))
        workspace.edit { $0.selectText(span: EditorSpan(start: 4, end: 19)) }
        XCTAssertEqual(canvas.wordToLookUp(at: EditorPoint(CGPoint(x: there.midX, y: there.midY)))?.words.string, "quick brown fox")
        // The services take it and give it back.
        XCTAssertTrue(canvas.validRequestor(forSendType: .string, returnType: .string) as AnyObject === canvas)
        XCTAssertTrue(canvas.writeSelection(to: ObjectClipboard.board, types: [.string]))
        XCTAssertEqual(ObjectClipboard.board.string(forType: .string), "quick brown fox")
        ObjectClipboard.board.clearContents()
        ObjectClipboard.board.setString("slow\ngrey fox", forType: .string)
        XCTAssertTrue(canvas.readSelection(from: ObjectClipboard.board))
        XCTAssertEqual(written, "The slow grey fox jumps over the lazy dog", "one line")
    }

    /// What the system does when a key is held, when somebody dictates and when a word is corrected: a letter is already
    /// there, and another takes its place.
    func testAccentsDictationAndCorrections() throws {
        try openDocument(try letter())
        workspace.edit { $0.scrollBy(x: 0, y: 400) }
        try writeIn("Thank")
        try press(.end)
        canvas.insertText(" e", replacementRange: nowhere)
        let end = canvas.selectedRange().location
        canvas.insertText("è", replacementRange: NSRange(location: end - 1, length: 1))
        XCTAssertEqual(written, Self.words[3] + " è")
        // Dictation: words that change while they are heard, and then stay.
        canvas.setMarkedText("so", selectedRange: NSRange(location: 2, length: 0), replacementRange: nowhere)
        canvas.setMarkedText(" sooner", selectedRange: NSRange(location: 7, length: 0), replacementRange: nowhere)
        XCTAssertTrue(canvas.hasMarkedText())
        let place = canvas.firstRect(forCharacterRange: canvas.markedRange(), actualRange: nil)
        XCTAssertGreaterThan(place.width, 10, "the window of the letters knows where to be")
        canvas.insertText(" sooner", replacementRange: nowhere)
        XCTAssertFalse(canvas.hasMarkedText())
        XCTAssertEqual(written, Self.words[3] + " è sooner")
        let first = (written! as NSString).range(of: "Thank")
        canvas.insertText("Bless", replacementRange: first)
        XCTAssertTrue(written?.hasPrefix("Bless you") == true)
        settleInPage()
        // The letter that the font of the document does not have comes from a similar one.
        XCTAssertTrue(try textOfSaved().contains("è"))
    }
}
