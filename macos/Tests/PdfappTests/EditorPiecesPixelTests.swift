import AppKit
import PdfappCore
import XCTest

@testable import Pdfapp

/// What is seen is what is saved, for what was already in a document: the page in the window, at rest after a change,
/// beside the same page of the saved file, drawn whole by the engine with nothing of the editor in it. Pixel by pixel,
/// because both are the work of the same engine.
@MainActor
final class EditorPiecesPixelTests: DocumentCase {
    private func change(_ change: EditorChange) { workspace.edit { $0.change(change: change) } }

    private func on(_ page: UInt32, _ words: String) throws -> EditorObject {
        try XCTUnwrap(pieces.first { $0.page == page && $0.name.contains(words) }, "\(pieces.map(\.name))")
    }

    /// How the layers and the window differ from the saved file, at a sharpness. The sides of an image that is a little
    /// turned have steps, and PDFium does not put them on the same pixels when it draws a part of a page and all of it:
    /// with `isTurned` they can be a pixel away.
    private func faults(_ real: Painted, _ page: UInt32, dpi: Int, _ name: String, isTurned: Bool = false) throws -> [String] {
        show(page, dpi: dpi)
        // A passing message can be over the page.
        descendants(controller.window?.contentView, of: ToastView.self).forEach { $0.isHidden = true }
        let (layers, window) = (try painted(page), try seen(page))
        layers.write("\(name)-\(page)-\(dpi)-layers")
        window.write("\(name)-\(page)-\(dpi)-window")
        real.write("\(name)-\(page)-\(dpi)-engine")
        // One level, for the size of the page that is not a whole number of pixels.
        let inLayers = layers.apart(from: real)
        let isRight = isTurned ? layers.difference(from: real).isNothing : inLayers.most <= 1
        if ProcessInfo.processInfo.environment["PDFAPP_EDITOR_PICTURES"] != nil { print("APART \(name) \(page) \(dpi) \(inLayers)") }
        let onScreen = window.difference(from: try real.asOnTheScreen(window.screen), exactness: Painted.ofAScreen)
        return [isRight ? nil : "layers: \(inLayers)", onScreen.isNothing ? nil : "window: \(onScreen)"].compactMap { $0 }
    }

    private func check(_ name: String, _ page: UInt32, isTurned: Bool = false, line: UInt = #line, _ edit: () throws -> Void) throws {
        try openDocument(try letter("\(name).pdf"), size: Self.large)
        show(page, dpi: Self.sharpnesses[0])
        settle { self.pieces.contains { $0.page == page } }
        try edit()
        settleInPage()
        let saved = try save()
        workspace.goBack()
        for dpi in Self.sharpnesses {
            let real = try drawnByTheEngine(saved, dpi: dpi)[Int(page)]
            let found = try faults(real, page, dpi: dpi, name, isTurned: isTurned)
            XCTAssertEqual(found, [], "\(name), page \(page + 1), \(dpi) dpi", line: line)
        }
        controller.window?.orderOut(nil)
    }

    private func write(_ page: UInt32, _ words: String, _ more: String) throws {
        let piece = try on(page, words)
        try click(Int(page), try middle(piece))
        settle { self.editor.typing() != nil }
        try press(.end)
        try type(more)
    }

    func testALineCorrected() throws {
        for page in [0, 1] as [UInt32] { try check("corrected", page) { try write(page, "euro", " and 20 cents") } }
    }

    func testALineMovedScaledAndColoured() throws {
        for page in [0, 1] as [UInt32] {
            try check("restyled", page) {
                try pull(try on(page, "fox"), by: page == 0 ? CGPoint(x: 20, y: 330) : CGPoint(x: -330, y: 20))
                change(.textSize(points: 23))
                change(.color(color: EditorColor(red: 190, green: 20, blue: 120)))
            }
        }
    }

    func testALineDeleted() throws {
        for page in [0, 1] as [UInt32] {
            try check("deleted", page) {
                try click(Int(page), try middle(try on(page, "Mario")))
                settle { self.editor.typing() != nil }
                canvas.run(.escape)
                XCTAssertTrue(editor.can(command: .delete), "Escape leaves the line selected")
                canvas.run(.delete)
            }
        }
    }

    func testAnImageMovedTurnedAndReplaced() throws {
        for page in [0, 1] as [UInt32] {
            try check("image", page, isTurned: true) {
                try pull(try picture(page), by: CGPoint(x: 40, y: -30))
                canvas.run(.turn(degrees: 25))
            }
            try check("replaced", page) {
                try click(Int(page), try middle(try picture(page)))
                workspace.edit { _ = $0.run(command: .replaceImage) }
                controller.window?.attachedSheet.map { controller.window?.endSheet($0, returnCode: .cancel) }
                canvas.addImages([try otherPicture()], at: nil)
                settle { self.controller.window?.undoManager?.canUndo == true }
            }
            try check("image-deleted", page) {
                try click(Int(page), try middle(try picture(page)))
                canvas.run(.delete)
            }
        }
    }

    /// The comparison is worth something only if it sees what is wrong: the saved file has one change, and the window
    /// another, a little different.
    func testEveryFaultIsNoticed() throws {
        try openDocument(try letter("faults.pdf"), size: Self.large)
        show(0, dpi: 150)
        try write(0, "euro", "s")
        settleInPage()
        try pull(try picture(), by: CGPoint(x: 30, y: 20))
        settleInPage()
        let real = try drawnByTheEngine(try save(), dpi: 150)[0]
        workspace.goBack()
        XCTAssertEqual(try faults(real, 0, dpi: 150, "faults"), [])
        let undo = try XCTUnwrap(controller.window?.undoManager)
        let pixel = 72.0 / 150
        for (name, words, fault) in [
            ("a letter missing", "euro", { self.canvas.doCommand(by: #selector(NSResponder.deleteBackward(_:))) }),
            ("a line one pixel aside", "fox", { self.canvas.run(.nudge(x: pixel, y: 0)) }),
            ("a line a little larger", "fox", { self.change(.textSize(points: 18.5)) }),
            ("a line of another colour", "fox", { self.change(.color(color: EditorColor(red: 40, green: 0, blue: 0))) }),
            ("a line missing", "Mario", { self.canvas.run(.delete) }),
            ("the image one pixel aside", nil, { self.canvas.run(.nudge(x: pixel, y: 0)) }),
            ("the image a little turned", nil, { self.canvas.run(.turn(degrees: 1)) }),
            ("the image missing", nil, { self.canvas.run(.delete) }),
        ] as [(String, String?, () -> Void)] {
            let piece = try words.map { try on(0, $0) } ?? picture()
            workspace.edit { _ = $0.focus(id: piece.id) }
            if name.hasPrefix("a letter") {
                canvas.run(.editText)
                settle { self.editor.typing() != nil }
            }
            fault()
            settleInPage()
            XCTAssertNotEqual(try faults(real, 0, dpi: 150, "fault"), [], "nobody would notice: \(name)")
            undo.undo()
            settleInPage()
            XCTAssertEqual(try faults(real, 0, dpi: 150, "undone"), [], "\(name) is not undone")
        }
    }
}
