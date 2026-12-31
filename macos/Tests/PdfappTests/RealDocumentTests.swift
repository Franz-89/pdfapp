import AppKit
import PdfappCore
import XCTest

@testable import Pdfapp

/// Real documents, one after the other, in the window: a line written, one moved, an image turned, and then what is seen
/// against the saved file. With `PDFAPP_CORPUS=folder`; `PDFAPP_CORPUS_PART=2/10` does the second tenth of them.
/// The files are opened only by the worker.
@MainActor
final class RealDocumentTests: DocumentCase {
    func testWhatIsSeenIsWhatIsSaved() throws {
        let environment = ProcessInfo.processInfo.environment
        guard let corpus = environment["PDFAPP_CORPUS"] else { throw XCTSkip("PDFAPP_CORPUS is not set") }
        let part = environment["PDFAPP_CORPUS_PART"]?.split(separator: "/").compactMap { Int($0) } ?? [1, 1]
        let files = try FileManager.default.contentsOfDirectory(at: URL(fileURLWithPath: corpus), includingPropertiesForKeys: nil)
            .filter { $0.pathExtension == "pdf" }.sorted { $0.path < $1.path }
        var (compared, told) = (0, [String]())
        for (number, original) in files.enumerated() where number % part[1] == part[0] - 1 {
            let name = original.lastPathComponent
            let file = folder.appendingPathComponent(name)
            try FileManager.default.copyItem(at: original, to: file)
            let outcome = try autoreleasepool { try play(file) }
            print("REAL \(name): \(outcome ?? "the same")")
            if outcome == nil { compared += 1 } else if outcome!.hasPrefix("DIFFERENT") { told.append(name + " " + outcome!) }
            controller?.window?.orderOut(nil)
            try? FileManager.default.removeItem(at: file)
        }
        print("REAL \(compared) the same as the saved file")
        XCTAssertEqual(told, [])
    }

    private func waited(_ seconds: Double, _ isDone: () -> Bool) -> Bool {
        let limit = Date().addingTimeInterval(seconds)
        while !isDone(), Date() < limit {
            settle()
            RunLoop.main.run(until: Date().addingTimeInterval(0.005))
        }
        return isDone()
    }

    private var isInPage: Bool {
        canvas.frameShown?.pages.allSatisfy { $0.sheet == .drawn && $0.marks.allSatisfy { if case .object = $0 { false } else { true } } } == true
    }

    /// `nil` when what is seen is what is saved. Otherwise what happened.
    private func play(_ file: URL) throws -> String? {
        controller = makeWindow()
        controller.window?.setContentSize(Self.large)
        controller.window?.makeKeyAndOrderFront(nil)
        workspace.choose("edit")
        workspace.add([file])
        guard waited(8, { self.canvas.frameShown?.pages.first?.sheet == .drawn }) else { 
            return "cannot be opened or drawn, \(workspace.files.first.map { "\($0.state)" } ?? "no file")"
        }
        guard editor.pageCount() <= 12 else { return "too many pages to draw all" }
        guard let sheet = canvas.frameShown?.pages.first?.place.cgRect, max(sheet.width, sheet.height) > 0 else { return "no page" }
        workspace.edit { $0.goTo(page: 0) }
        canvas.run(.zoom(zoom: 150.0 / 72 / Double(canvas.pixels)))
        workspace.edit { $0.goTo(page: 0) }
        guard waited(5, { self.isInPage && self.pieces.contains { $0.page == 0 } }) else { return "nothing to change" }
        func reached(_ kind: EditorObjectKind) -> [EditorObject] {
            pieces.filter { $0.page == 0 && $0.kind == kind && canvas.bounds.contains($0.place.cgRect) && $0.place.cgRect.width > 6 }
        }
        guard let place = canvas.frameShown?.pages.first(where: { $0.page == 0 })?.place.cgRect, canvas.bounds.contains(place) else {
            return "larger than the window"
        }
        // Another line each time, and not always the first.
        let lines = reached(.line)
        if !lines.isEmpty {
            workspace.edit { _ = $0.focus(id: lines[lines.count / 2].id) }
            if editor.can(command: .editText) {
                canvas.run(.editText)
                _ = waited(3) { self.editor.typing() != nil }
                canvas.insertText(" a1", replacementRange: nowhere)
                canvas.run(.escape)
            }
            workspace.edit { _ = $0.focus(id: lines[lines.count / 3].id) }
            if editor.can(command: .nudge(x: 3, y: 5)) { canvas.run(.nudge(x: 3, y: 5)) }
        }
        if let image = reached(.picture).first {
            workspace.edit { _ = $0.focus(id: image.id) }
            if editor.can(command: .turn(degrees: 10)) { canvas.run(.turn(degrees: 10)) }
        }
        canvas.run(.escape)
        canvas.run(.escape)
        guard workspace.desk.canRun() else { return "nothing was changed" }
        guard waited(8, { self.isInPage }) else { return "DIFFERENT: the page never comes" }
        settleSharp()
        let layers = try painted(0)
        workspace.start()
        guard waited(20, { self.workspace.stage == .results }), let summary = workspace.desk.summary() else { return "DIFFERENT: the save never ends" }
        guard let made = summary.created.first else { return "cannot be saved, " + summary.problems.map(\.message).joined(separator: " ") }
        guard let real = try? drawnByTheEngine(URL(fileURLWithPath: made), dpi: 150).first else { return "the saved file cannot be drawn" }
        guard layers.width == real.width, layers.height == real.height else { return "another size: \(layers.width)x\(layers.height), \(real.width)x\(real.height)" }
        let found = layers.difference(from: real)
        guard !found.isNothing else { return nil }
        // PDFium puts a slanted line, or an image a little turned, on other pixels when it draws a page in parts. So the
        // saved file is also opened in the editor, which draws it in the same parts.
        let there = try drawnInParts(URL(fileURLWithPath: made))
        let apart = there.map(layers.apart(from:))
        guard apart?.most != 0 else { return nil }
        layers.write("real-\(file.lastPathComponent)-layers")
        real.write("real-\(file.lastPathComponent)-engine")
        there?.write("real-\(file.lastPathComponent)-parts")
        return "DIFFERENT: \(found), in parts \(apart.map { "\($0)" } ?? "not drawn")"
    }

    private func drawnInParts(_ saved: URL) throws -> Painted? {
        let before = controller
        defer {
            controller.window?.orderOut(nil)
            controller = before
        }
        controller = makeWindow()
        controller.window?.setContentSize(Self.large)
        controller.window?.makeKeyAndOrderFront(nil)
        workspace.choose("edit")
        workspace.add([saved])
        guard waited(8, { self.canvas.frameShown?.pages.first?.sheet == .drawn }) else { return nil }
        show(0, dpi: 150)
        return try painted(0)
    }
}
