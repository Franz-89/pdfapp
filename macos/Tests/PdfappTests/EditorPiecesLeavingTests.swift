import AppKit
import PDFKit
import PdfappCore
import XCTest

@testable import Pdfapp

/// A line half written when something else happens: the window closes, the app quits, the file is saved.
@MainActor
final class EditorPiecesLeavingTests: DocumentCase {
    private func answer(_ key: String) throws {
        let sheet = try XCTUnwrap(controller.window?.attachedSheet)
        let button = try XCTUnwrap(descendants(sheet.contentView, of: NSButton.self).first { $0.title == text(key) })
        button.performClick(nil)
        settle { self.controller.window?.attachedSheet !== sheet }
    }

    private func saved() throws -> [String] {
        let files = try FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)
        return files.filter { $0.pathExtension == "pdf" && $0.lastPathComponent != "letter.pdf" }.compactMap { PDFDocument(url: $0)?.string }
    }

    /// `isReady` is whether the letters of the line have come before the person goes on.
    private func startWriting(isReady: Bool) throws {
        try openDocument(try letter())
        try click(0, try middle(try line("euro")))
        if isReady { settle { self.editor.typing() != nil } } else { XCTAssertNil(editor.typing()) }
        try press(.end)
        try type(" now")
    }

    func testClosingWithALineHalfWritten() throws {
        for isReady in [true, false] {
            try startWriting(isReady: isReady)
            let window = try XCTUnwrap(controller.window)
            XCTAssertFalse(controller.windowShouldClose(window), "it asks, ready: \(isReady)")
            try answer("app.action.cancel")
            XCTAssertTrue(window.isVisible)
            settle { self.pieces.contains { $0.name.contains("euro now") } }
            XCTAssertFalse(controller.windowShouldClose(window))
            try answer("app.editor.unsaved.save")
            settle { !window.isVisible }
            let text = try XCTUnwrap(saved().first)
            XCTAssertTrue(text.contains("1250 euro now"), text)
            for file in try FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)
            where file.pathExtension == "pdf" { try FileManager.default.removeItem(at: file) }
        }
    }

    func testClosingWithoutSavingALineHalfWritten() throws {
        try startWriting(isReady: false)
        let window = try XCTUnwrap(controller.window)
        XCTAssertFalse(controller.windowShouldClose(window))
        try answer("app.editor.unsaved.discard")
        settle { !window.isVisible }
        XCTAssertEqual(try saved(), [])
    }

    /// ⌘S while writing, also before the letters have come.
    func testSavingALineHalfWritten() throws {
        for isReady in [true, false] {
            try startWriting(isReady: isReady)
            // The button can be pressed when the letters have come.
            XCTAssertEqual(workspace.desk.canRun(), isReady)
            settle { self.workspace.desk.canRun() }
            workspace.start()
            settle { self.workspace.stage == .results }
            let path = try XCTUnwrap(workspace.desk.summary()?.created.first)
            XCTAssertTrue(PDFDocument(url: URL(fileURLWithPath: path))?.string?.contains("1250 euro now") == true, "ready: \(isReady)")
        }
    }

    /// The keys go elsewhere in the middle of a composition: what is there stays.
    func testLosingTheKeyboardInTheMiddleOfAComposition() throws {
        try startWriting(isReady: true)
        canvas.setMarkedText(" gi", selectedRange: NSRange(location: 3, length: 0), replacementRange: nowhere)
        controller.window?.makeFirstResponder(nil)
        settle()
        XCTAssertFalse(canvas.hasMarkedText())
        XCTAssertEqual(written, Self.words[1] + " now gi")
    }

    /// A letter that the font of the document does not have is lent by a similar one and marked; one that no font has is
    /// left out, and it is said.
    func testMissingLetters() throws {
        try openDocument(try letter())
        try writeIn("euro")
        try press(.end)
        func marks() -> Int {
            (canvas.frameShown?.pages.first?.marks ?? []).filter { if case .underline = $0 { true } else { false } }.count
        }
        XCTAssertEqual(marks(), 0)
        canvas.insertText(" Ω", replacementRange: nowhere)
        XCTAssertGreaterThan(marks(), 0, "dots under what is lent")
        canvas.insertText("\u{1F600}", replacementRange: nowhere)
        XCTAssertNotNil(editor.warning())
        XCTAssertEqual(written, Self.words[1] + " Ω")
    }
}
