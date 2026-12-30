import AppKit
import PdfappCore
import XCTest

@testable import Pdfapp

/// Quick changes while scrolling, in a window that is really on screen.
///
/// AppKit aborts the whole program when a collection view gets a change while the previous one is being animated
/// and the view has been scrolled meanwhile (macOS 27.3). It cannot be caught: a failure here ends the tests.
@MainActor
final class StressTests: DeskTestCase {
    private func open(_ id: String, _ files: [URL]) throws -> (MainWindowController, DeskCollectionView) {
        // With the threads of the real app: what is drawn arrives while the pages move.
        try withThreads()
        let controller = makeWindow()
        let workspace = controller.workspace
        workspace.add(files)
        while workspace.files.count < files.count || workspace.files.contains(where: { $0.state == .checking }) { spin(0.01) }
        workspace.choose(id)
        controller.window?.orderFrontRegardless()
        controller.window?.layoutIfNeeded()
        spin(0.2)
        let view = try XCTUnwrap(descendants(controller.window?.contentView, of: DeskCollectionView.self).first)
        controller.window?.makeFirstResponder(view)
        return (controller, view)
    }

    private func spin(_ seconds: TimeInterval) { RunLoop.main.run(until: Date().addingTimeInterval(seconds)) }

    /// Scrolls to any place at once, while the last change would still be animated, and then waits a little.
    private func disturb(_ view: DeskCollectionView, _ step: Int) {
        let last = max(1, view.frame.height - view.enclosingScrollView!.contentView.bounds.height)
        view.scroll(NSPoint(x: 0, y: CGFloat.random(in: 0...last)))
        spin([0.02, 0.05, 0.1, 0.15][step % 4])
    }

    /// More of them when asked, to look for what happens rarely.
    private var changes: Int { ProcessInfo.processInfo.environment["PDFAPP_STRESS"].flatMap(Int.init) ?? 60 }

    func testChangingPagesWhileScrolling() throws {
        let (controller, view) = try open("organize", [try pdf("a.pdf", pages: 46)])
        defer { controller.window?.orderOut(nil) }
        let workspace = controller.workspace
        func pages() -> [UInt32] { workspace.desk.pageTiles().map(\.id) }
        for step in 0..<changes {
            let some = Array(Set((0..<3).compactMap { _ in pages().randomElement() }))
            switch step % 8 {
            case 3: _ = workspace.act { $0.doWithPages(command: .duplicate, ids: some) }
            case 5: workspace.undo.undo()
            case 6:
                let position = UInt32.random(in: 0...UInt32(pages().count))
                _ = workspace.act { $0.movePages(ids: some, position: position) }
            default: _ = workspace.act { $0.doWithPages(command: .delete, ids: some) }
            }
            disturb(view, step)
            if pages().count < 20 {
                _ = workspace.act { $0.doWithPages(command: .reset, ids: []) }
                disturb(view, step)
            }
        }
        spin(0.5)
        XCTAssertEqual(view.numberOfItems(inSection: 0), pages().count)
    }

    func testChangingFilesWhileScrolling() throws {
        let one = try Data(contentsOf: try pdf("one.pdf"))
        func some(_ names: [String]) throws -> [URL] {
            try names.map { name in
                let url = folder.appendingPathComponent("\(name).pdf")
                try one.write(to: url)
                return url
            }
        }
        let (controller, view) = try open("merge", try some((10..<56).map(String.init)))
        defer { controller.window?.orderOut(nil) }
        let workspace = controller.workspace
        for step in 0..<changes {
            let shown = workspace.desk.shown()
            let chosen = Array(Set((0..<3).compactMap { _ in shown.randomElement() }))
            switch step % 8 {
            case 3: workspace.add(try some(["new \(step) a", "new \(step) b"]), at: step % 20)
            case 5: workspace.undo.undo()
            case 6: workspace.act { $0.moveTo(ids: chosen, position: UInt32.random(in: 0...UInt32(shown.count))) }
            default: workspace.act { $0.remove(ids: chosen) }
            }
            disturb(view, step)
            if workspace.desk.shown().count < 20 {
                workspace.add(try some((0..<30).map { "more \(step) \($0)" }))
                disturb(view, step)
            }
        }
        spin(0.5)
        XCTAssertEqual(view.numberOfItems(inSection: 0), workspace.desk.shown().count)
    }
}
