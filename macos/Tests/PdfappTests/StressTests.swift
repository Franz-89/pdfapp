import AppKit
import PdfappCore
import XCTest

@testable import Pdfapp

/// Quick changes while scrolling, in a window that is really on screen.
///
/// AppKit aborts the whole program when a collection view gets a change while the previous one is being animated
/// and the view has been scrolled meanwhile (macOS 27.3). It cannot be caught: a failure here ends the tests.
@MainActor
final class StressTests: XCTestCase {
    private func descendants(_ view: NSView?) -> [DeskCollectionView] {
        guard let view else { return [] }
        return view.subviews.flatMap { [$0 as? DeskCollectionView].compactMap { $0 } + descendants($0) }
    }

    private func open(_ id: String, _ files: [String: Int]) throws -> (MainWindowController, DeskCollectionView) {
        let service = FakeService()
        for (name, count) in files { service.documents[name] = FakeService.document(pages: count) }
        let workspace = try makeWorkspace(service, executor: QueueExecutor())
        let controller = MainWindowController(
            workspace: workspace, thumbnails: Thumbnails(service: service, executor: QueueExecutor()))
        workspace.add(files.keys.sorted().map { URL(fileURLWithPath: "/files/\($0)") })
        while workspace.isChecking { spin(0.01) }
        workspace.choose(try tool(id))
        controller.window?.orderFrontRegardless()
        controller.window?.layoutIfNeeded()
        spin(0.2)
        let view = try XCTUnwrap(descendants(controller.window?.contentView).first)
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
        let (controller, view) = try open("organize", ["a.pdf": 46])
        defer { controller.window?.orderOut(nil) }
        let editor = try XCTUnwrap(controller.workspace.pageEditor)
        for step in 0..<changes {
            let some = Set((0..<3).compactMap { _ in editor.pages.randomElement()?.id })
            switch step % 8 {
            case 3: editor.duplicate(some)
            case 5: editor.undo.undo()
            case 6: editor.move(some, to: Int.random(in: 0...editor.pages.count))
            default: editor.remove(some)
            }
            disturb(view, step)
            if editor.pages.count < 20 {
                editor.reset()
                disturb(view, step)
            }
        }
        spin(0.5)
        XCTAssertEqual(view.numberOfItems(inSection: 0), editor.pages.count)
    }

    func testChangingFilesWhileScrolling() throws {
        let names = Dictionary(uniqueKeysWithValues: (10..<56).map { ("\($0).pdf", 1) })
        let (controller, view) = try open("merge", names)
        defer { controller.window?.orderOut(nil) }
        let workspace = controller.workspace
        for step in 0..<changes {
            let some = Set((0..<3).compactMap { _ in workspace.files.randomElement()?.id })
            switch step % 8 {
            case 3: workspace.add(files("new \(step) a.pdf", "new \(step) b.pdf"), at: step % 20)
            case 5: workspace.undo.undo()
            case 6: workspace.move(some, to: Int.random(in: 0...workspace.files.count))
            default: workspace.remove(some)
            }
            disturb(view, step)
            if workspace.files.count < 20 {
                workspace.add((0..<30).map { URL(fileURLWithPath: "/files/more \(step) \($0).pdf") })
                disturb(view, step)
            }
        }
        spin(0.5)
        XCTAssertEqual(view.numberOfItems(inSection: 0), workspace.files.count)
    }
}
