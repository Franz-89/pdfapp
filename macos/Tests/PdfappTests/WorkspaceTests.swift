import AppKit
import PdfappCore
import XCTest

@testable import Pdfapp

/// What the Mac adds to the desk. What a desk does has its tests in `crates/pdfapp-desk/tests`.
@MainActor
final class WorkspaceTests: DeskTestCase {
    /// As Finder shows them: what looks like a file there, such as an app, is not opened.
    func testAFolderGivesItsFilesInOrder() throws {
        let inside = folder.appendingPathComponent("dropped")
        for path in ["inner", "Some.app/Contents"] {
            try FileManager.default.createDirectory(
                at: inside.appendingPathComponent(path), withIntermediateDirectories: true)
        }
        for path in ["page 10.pdf", "page 2.pdf", ".hidden.pdf", "readme.txt", "inner/z.png", "Some.app/Contents/a.pdf"] {
            try Data().write(to: inside.appendingPathComponent(path))
        }
        let workspace = makeWorkspace()
        workspace.add([URL(fileURLWithPath: inside.path, isDirectory: true)])
        var told: [String] = []
        workspace.onSkipped = { told.append($0) }
        settle { !workspace.files.isEmpty }
        XCTAssertEqual(workspace.names, ["z.png", "page 2.pdf", "page 10.pdf"])
        XCTAssertEqual(told.count, 1, "the text and the app")
    }

    /// It can lead back to the folder itself, or into something that looks like a file.
    func testAFolderThatIsOnlyLinkedIsLeftOutAndTold() throws {
        let inside = folder.appendingPathComponent("dropped")
        let package = folder.appendingPathComponent("Doc.rtfd")
        for url in [inside, package] { try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true) }
        try Data(contentsOf: try pdf("a.pdf")).write(to: inside.appendingPathComponent("a.pdf"))
        try Data(contentsOf: try pdf("b.pdf")).write(to: package.appendingPathComponent("inner.pdf"))
        for (name, target) in [("parent", inside), ("package", package), ("looks like one.pdf", package)] {
            try FileManager.default.createSymbolicLink(at: inside.appendingPathComponent(name), withDestinationURL: target)
        }
        // Putting files together takes the same one more than once.
        for tool in ["merge", "organize"] {
            let workspace = makeWorkspace()
            var told: [String] = []
            workspace.onSkipped = { told.append($0) }
            workspace.choose(tool)
            workspace.add([URL(fileURLWithPath: inside.path, isDirectory: true)])
            settle { !told.isEmpty }
            XCTAssertEqual(workspace.names, ["a.pdf"], tool)
            XCTAssertEqual(told, [counted("app.skipped", 3)], tool)
        }
    }

    /// The numbers of the desk and those of the views are written in the same way, whatever the region.
    func testAWindowHasOneWayOfWritingNumbers() throws {
        let controller = makeWindow()
        add([try pdf("long.pdf", pages: 1200)], to: controller.workspace)
        controller.workspace.choose("extract")
        controller.window?.layoutIfNeeded()
        let pages = counted("app.pages", 1200)
        XCTAssertEqual(controller.window?.subtitle, pages)
        let words = descendants(controller.window?.contentView, of: NSTextField.self).map(\.stringValue)
        XCTAssertTrue(words.contains { $0.hasSuffix(" · \(pages)") }, "the bar under the pages")

        // `formatted()` follows the region: nothing else in the sources can write a number.
        let sources = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
            .appendingPathComponent("../../Sources/Pdfapp").standardizedFileURL
        let found = FileManager.default.enumerator(at: sources, includingPropertiesForKeys: nil)
        for file in (found?.allObjects as? [URL] ?? []) where file.pathExtension == "swift" {
            let code = try String(contentsOf: file, encoding: .utf8)
            for word in [".formatted(", "NumberFormatter(", "ByteCountFormatter"] {
                XCTAssertFalse(code.contains(word), "\(word) in \(file.lastPathComponent)")
            }
        }
    }

    /// The Edit menu says what the desk would take back, also when nothing has told it.
    func testTheMenuOfUndoFollowsTheDesk() throws {
        let workspace = makeWorkspace()
        let undo = workspace.undo
        XCTAssertFalse(undo.canUndo || undo.canRedo)
        workspace.choose("merge")
        add(try pdfs("a.pdf", "b.pdf", "c.pdf"), to: workspace)
        workspace.act { $0.moveTo(ids: [$0.shown()[2]], position: 0) }
        workspace.act { $0.remove(ids: [$0.shown()[1]]) }
        XCTAssertEqual(workspace.names, ["c.pdf", "b.pdf"])
        XCTAssertEqual(undo.undoActionName, text("app.action.remove"))
        XCTAssertEqual(undo.undoMenuItemTitle, UndoManager().undoMenuTitle(forUndoActionName: text("app.action.remove")))
        undo.undo()
        XCTAssertEqual(workspace.names, ["c.pdf", "a.pdf", "b.pdf"])
        XCTAssertEqual(undo.redoActionName, text("app.action.remove"))
        XCTAssertEqual(undo.undoActionName, text("app.action.reorder"))
        undo.undo()
        XCTAssertEqual(workspace.names, ["a.pdf", "b.pdf", "c.pdf"])
        undo.redo()
        undo.redo()
        XCTAssertEqual(workspace.names, ["c.pdf", "b.pdf"])
        XCTAssertFalse(undo.canRedo)
        XCTAssertEqual(undo.redoMenuItemTitle, UndoManager().redoMenuItemTitle)
    }

    /// What is typed in a field has an undo of its own, made by the system.
    func testAFieldHasItsOwnUndo() throws {
        let controller = makeWindow()
        let window = try XCTUnwrap(controller.window)
        add(try pdfs("a.pdf"), to: controller.workspace)
        controller.workspace.choose("protect")
        window.layoutIfNeeded()
        let field = try XCTUnwrap(descendants(window.contentView, of: SecretField.self).first)
        window.makeFirstResponder(nil)
        XCTAssertTrue(window.undoManager === controller.workspace.undo)
        XCTAssertTrue(window.makeFirstResponder(field.input))
        XCTAssertFalse(window.undoManager === controller.workspace.undo)
    }

    func testLeavingWaitsForTheEndOfTheJob() throws {
        let workspace = makeWorkspace()
        var isOver = 0
        workspace.stop { isOver += 1 }
        XCTAssertEqual(isOver, 1, "nothing to wait for")
        add(try pdfs("a.pdf"), to: workspace)
        workspace.choose("rotate")
        workspace.start()
        workspace.stop { isOver += 1 }
        XCTAssertTrue(workspace.desk.isStopping())
        XCTAssertEqual(isOver, 1, "it may still have to clean up")
        settle { isOver == 2 }
        XCTAssertEqual(workspace.stage, .options)
    }

    /// The file with the habits is the one that the app has always written.
    func testTheHabitsOfAnOlderAppAreKept() throws {
        let settings = folder.appendingPathComponent("habits/settings.json")
        try FileManager.default.createDirectory(
            at: settings.deletingLastPathComponent(), withIntermediateDirectories: true)
        let old = """
            {
              "destination": "/results",
              "options": {
                "compress": { "level": "strong" },
                "rotate": { "angle": "270" }
              }
            }
            """
        try old.replacingOccurrences(of: "/results", with: folder.path).write(to: settings, atomically: true, encoding: .utf8)
        try withThreads()
        let workspace = makeWorkspace()
        XCTAssertEqual(workspace.desk.destination()?.folder, folder.path)
        workspace.choose("rotate")
        XCTAssertEqual(workspace.typed("angle"), "270")
        workspace.choose("compress")
        XCTAssertEqual(workspace.typed("level"), "strong")
    }
}
