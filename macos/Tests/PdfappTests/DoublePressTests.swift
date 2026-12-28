import AppKit
import PdfappCore
import XCTest

@testable import Pdfapp

/// A second click, or a second Return, that arrives when the window has already changed under it.
@MainActor
final class DoublePressTests: XCTestCase {
    private var controller: MainWindowController!
    private var service: FakeService!
    private var workspace: Workspace { controller.workspace }
    private var window: NSWindow { controller.window! }

    override func setUp() async throws {
        service = FakeService()
        let workspace = try makeWorkspace(service)
        controller = MainWindowController(
            workspace: workspace, thumbnails: Thumbnails(service: service, executor: ImmediateExecutor()))
        window.makeKeyAndOrderFront(nil)
        workspace.add(files("a.pdf"))
        wait(0.3)
    }

    override func tearDown() async throws {
        controller.window?.orderOut(nil)
        controller = nil
    }

    private func wait(_ seconds: TimeInterval) {
        RunLoop.main.run(until: Date().addingTimeInterval(seconds))
        window.layoutIfNeeded()
    }

    private func buttons(_ view: NSView? = nil) -> [NSButton] {
        (view ?? window.contentView!).subviews.flatMap { [$0 as? NSButton].compactMap { $0 } + buttons($0) }
    }

    private func button(_ title: String) throws -> NSButton {
        try XCTUnwrap(buttons().first { $0.title == title }, "no button \(title)")
    }

    private func middle(of view: NSView, in rect: NSRect? = nil) -> NSPoint {
        let rect = rect ?? view.bounds
        return view.convert(NSPoint(x: rect.midX, y: rect.midY), to: nil)
    }

    /// The event is sent to the window. AppKit gives no click to the window of a test, which cannot be in front:
    /// what the window lets through is given here to what is under it.
    private func click(_ point: NSPoint, count: Int) throws {
        func mouse(_ type: NSEvent.EventType) throws -> NSEvent {
            try XCTUnwrap(
                NSEvent.mouseEvent(
                    with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: count, pressure: 1))
        }
        try XCTUnwrap(window as? SteadyWindow).delivery = { [window] event in
            var view = window.contentView?.superview?.hitTest(event.locationInWindow)
            while let next = view, !(next is NSButton || next is NSTableView) { view = next.superview }
            if let button = view as? NSButton { return button.performClick(nil) }
            guard let list = view as? NSTableView else { return }
            let row = list.row(at: list.convert(event.locationInWindow, from: nil))
            guard row >= 0 else { return }
            list.selectRowIndexes([row], byExtendingSelection: false)
            _ = list.accessibilityPerformPress()
        }
        window.sendEvent(try mouse(.leftMouseDown))
        wait(0.01)
    }

    /// As the application does: a key equivalent first, then the window.
    private func press(_ character: String, isRepeat: Bool = false) throws {
        let event = try XCTUnwrap(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, characters: character,
                charactersIgnoringModifiers: character, isARepeat: isRepeat, keyCode: character == "\r" ? 36 : 49))
        if !window.performKeyEquivalent(with: event) { window.sendEvent(event) }
        wait(0.01)
    }

    /// `after` is the time until the results can be seen.
    private func finishTheJob(after: TimeInterval = 0.3) {
        service.listener?.fileDone(outcome: outcome("/files/a.pdf", ["/files/a-rotated.pdf"]))
        service.listener?.finished(cancelled: false)
        wait(after)
    }

    private func chooseRotate() throws {
        workspace.choose(try tool("rotate"))
        wait(0.4)
    }

    func testADoubleClickOnStartDoesNotStopTheJob() throws {
        try chooseRotate()
        let point = middle(of: try button(try tool("rotate").name))
        try click(point, count: 1)
        XCTAssertEqual(workspace.stage, .running)
        // Long enough for the progress to appear, short enough for a double click.
        wait(0.35)
        _ = try button(text("app.action.stop"))
        try click(point, count: 2)
        XCTAssertFalse(workspace.isStoppingJob)
        XCTAssertFalse(service.job.isCancelled)
        // A click of its own does stop it.
        try click(point, count: 1)
        XCTAssertTrue(service.job.isCancelled)
    }

    func testADoubleClickOnStartDoesNotReachTheResults() throws {
        try chooseRotate()
        let point = middle(of: try button(try tool("rotate").name))
        try click(point, count: 1)
        finishTheJob()
        XCTAssertEqual(workspace.stage, .results)
        try click(point, count: 2)
        XCTAssertEqual(workspace.stage, .results)
    }

    func testADoubleClickOnAToolDoesNothingOnItsOptions() throws {
        func table(_ view: NSView) -> NSTableView? {
            view as? NSTableView ?? view.subviews.lazy.compactMap(table).first
        }
        for id in ["merge", "rotate", "split", "compress", "protect", "repair"] {
            while workspace.stage != .tools { workspace.goBack() }
            wait(0.4)
            let list = try XCTUnwrap(table(window.contentView!))
            let row = try XCTUnwrap(
                (0..<list.numberOfRows).first { row in
                    guard let cell = list.view(atColumn: 0, row: row, makeIfNecessary: true) else { return false }
                    func says(_ view: NSView) -> Bool {
                        (view as? NSTextField)?.stringValue == (try? tool(id).name) || view.subviews.contains(where: says)
                    }
                    return says(cell)
                })
            list.scrollRowToVisible(row)
            let point = middle(of: list, in: list.rect(ofRow: row))
            try click(point, count: 1)
            XCTAssertEqual(workspace.stage, .options, id)
            wait(0.05)
            let before = workspace.form?.request
            try click(point, count: 2)
            XCTAssertEqual(workspace.stage, .options, id)
            XCTAssertEqual(workspace.tool?.id, id)
            XCTAssertEqual(workspace.form?.request, before, id)
        }
    }

    func testTheReturnThatStartedAJobGoesNoFurther() throws {
        try chooseRotate()
        try press("\r")
        XCTAssertEqual(workspace.stage, .running)
        try press("\r")
        XCTAssertFalse(service.job.isCancelled)
        // Over within the time of a double press.
        finishTheJob(after: 0.05)

        var shown = 0
        let reveal = try button(text("app.menu.reveal"))
        reveal.onAction { shown += 1 }
        // Pressed again at once, and held down.
        try press("\r")
        try press("\r", isRepeat: true)
        XCTAssertEqual(shown, 0)
        wait(NSEvent.doubleClickInterval + 0.1)
        try press("\r")
        XCTAssertEqual(shown, 1)
    }

    func testASecondReturnDoesNotStartTheToolThatTheFirstChose() throws {
        controller.window?.makeFirstResponder(nil)
        func table(_ view: NSView) -> NSTableView? {
            view as? NSTableView ?? view.subviews.lazy.compactMap(table).first
        }
        let list = try XCTUnwrap(table(window.contentView!))
        window.makeFirstResponder(list)
        // Rotate, after the title of the group and four tools: it can start with one file.
        list.selectRowIndexes([5], byExtendingSelection: false)
        try press("\r")
        XCTAssertEqual(workspace.tool?.id, "rotate")
        wait(0.05)
        try press("\r")
        XCTAssertEqual(workspace.stage, .options)
    }
}
