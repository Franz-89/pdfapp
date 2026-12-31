import AppKit
import PdfappCore
import XCTest

@testable import Pdfapp

/// What only a window in front shows: how AppKit gives a click to a list, a key to a button, a menu to the pointer.
///
/// The window comes on the screen and takes the keyboard, so these run only on a machine of GitHub, where nobody is
/// working. Everywhere else they are left out, whatever the environment says.
@MainActor
final class RealInputTests: DocumentCase {
    nonisolated static func isAllowed(
        _ environment: [String: String] = ProcessInfo.processInfo.environment, home: String = NSHomeDirectory(),
        user: String = NSUserName()
    ) -> Bool {
        let wanted = ["PDFAPP_REAL_INPUT": "1", "PDFAPP_SEEN": "1", "CI": "true", "GITHUB_ACTIONS": "true", "RUNNER_OS": "macOS"]
        return wanted.allSatisfy { environment[$0.key] == $0.value } && home == "/Users/runner" && user == "runner"
    }

    override func setUp() async throws {
        // Before anything else: what follows opens a window.
        try XCTSkipUnless(Self.isAllowed(), "only on a machine of GitHub")
        try await super.setUp()
    }

    /// Opens a document in a window that is really in front.
    private func openInFront(_ window: MainWindowController? = nil) throws {
        try openInFront(try contract(pages: 6), window)
        try make(.rectangle, from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 160))
    }

    private func openInFront(_ document: URL, _ window: MainWindowController? = nil) throws {
        NSApp.setActivationPolicy(.regular)
        NSApp.finishLaunching()
        try open(document, in: window)
        controller.window?.setFrameOrigin(NSPoint(x: 0, y: 0))
        NSRunningApplication.current.activate(options: [.activateAllWindows])
        NSApp.activate(ignoringOtherApps: true)
        controller.window?.makeKeyAndOrderFront(nil)
        let end = Date().addingTimeInterval(10)
        while !(NSApp.isActive && controller.window?.isKeyWindow == true), Date() < end { pump(0.1) }
        try XCTSkipUnless(NSApp.isActive && controller.window?.isKeyWindow == true, "this machine does not let a window come in front")
    }

    private func pump(_ seconds: TimeInterval) {
        let end = Date().addingTimeInterval(seconds)
        while let event = NSApp.nextEvent(matching: .any, until: end, inMode: .default, dequeue: true) { NSApp.sendEvent(event) }
        settle()
    }

    /// Until it is so: this machine can be slow.
    private func pump(line: UInt = #line, until isDone: () -> Bool) {
        let end = Date().addingTimeInterval(10)
        while !isDone(), Date() < end { pump(0.05) }
        XCTAssertTrue(isDone(), "it takes too long", line: line)
    }

    private func click(_ view: NSView, _ at: NSPoint) throws {
        let place = view.convert(at, to: nil)
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] { NSApp.postEvent(try mouse(type, place), atStart: false) }
        // Longer than a double click, so that the next is another.
        pump(NSEvent.doubleClickInterval + 0.2)
    }

    func testAClickOnAPageInSmall() throws {
        try openInFront()
        let table = try XCTUnwrap(descendants(controller.editor.thumbnails.view, of: NSTableView.self).first)
        for _ in 0..<2 {
            let row = table.rect(ofRow: 1)
            try click(table, NSPoint(x: row.midX, y: row.midY))
            pump { table.selectedRow == 1 && self.controller.window?.firstResponder === self.canvas }
        }
        let before = objects[0].place.left
        try press(.rightArrow)
        XCTAssertGreaterThan(objects[0].place.left, before)
        try press("\u{7f}", code: 51)
        XCTAssertEqual(objects.count, 0)
    }

    /// The keys go through the input method of the system, which gives the letters back.
    func testWritingInALineOfTheDocument() throws {
        try openInFront(try letter())
        pump { self.pieces.contains { $0.kind == .line } }
        let at = canvas.convert(try line("euro").place.cgRect, to: nil)
        NSApp.postEvent(try mouse(.mouseMoved, NSPoint(x: at.midX, y: at.midY)), atStart: false)
        pump(0.3)
        XCTAssertEqual(editor.cursor(at: EditorPoint(canvas.convert(NSPoint(x: at.midX, y: at.midY), from: nil))), .text)
        try click(canvas, canvas.convert(NSPoint(x: at.midX, y: at.midY), from: nil))
        pump { self.editor.typing() != nil }
        XCTAssertTrue(NSTextInputContext.current?.client === canvas, "the input methods write here")
        for (letter, code) in [("\u{F72B}", 119), ("s", 1), ("!", 18)] as [(String, UInt16)] {
            for type in [NSEvent.EventType.keyDown, .keyUp] {
                let key = try XCTUnwrap(
                    NSEvent.keyEvent(
                        with: type, location: .zero, modifierFlags: letter == "\u{F72B}" ? .function : letter == "!" ? .shift : [],
                        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: controller.window!.windowNumber, context: nil,
                        characters: letter, charactersIgnoringModifiers: letter, isARepeat: false, keyCode: code))
                NSApp.postEvent(key, atStart: false)
            }
        }
        pump { self.written == Self.words[1] + "s!" }
        // And the picture of the caret is there, blinking.
        XCTAssertFalse(canvas.caret.layer.isHidden)
    }

    func testAButtonThatGoesWithTheSpaceBar() throws {
        try openInFront()
        let delete = try XCTUnwrap(
            descendants(controller.window?.contentView, of: NSButton.self).first { $0.title == text("app.menu.remove") })
        XCTAssertEqual(controller.window?.makeFirstResponder(delete), true)
        for type in [NSEvent.EventType.keyDown, .keyUp] {
            let key = try XCTUnwrap(
                NSEvent.keyEvent(
                    with: type, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: controller.window!.windowNumber, context: nil, characters: " ",
                    charactersIgnoringModifiers: " ", isARepeat: false, keyCode: 49))
            NSApp.postEvent(key, atStart: false)
        }
        pump { self.objects.isEmpty && self.controller.window?.firstResponder === self.canvas }
    }

    func testQuittingWithTheSignatureOpen() throws {
        let delegate = AppDelegate(app)
        NSApp.delegate = delegate
        MainMenu.install()
        // If it did quit, the tests would end here as if they had all passed.
        let quitting = NotificationCenter.default.addObserver(
            forName: NSApplication.willTerminateNotification, object: nil, queue: nil
        ) { _ in fatalError("the app quits without asking") }
        defer {
            NotificationCenter.default.removeObserver(quitting)
            NSApp.delegate = nil
        }
        try openInFront(delegate.openWindow())
        choose(.signature)
        pump { self.controller.signing?.pad.window?.isKeyWindow == true }
        let (window, sheet) = (try XCTUnwrap(controller.window), try XCTUnwrap(controller.signing))
        sheet.pad.signing.press(at: EditorPoint(x: 100, y: 90))
        sheet.pad.signing.moved(at: EditorPoint(x: 300, y: 60))
        sheet.pad.signing.release()
        sheet.pad.changed()

        // The system waits for the answer in a loop of its own, so somebody has to answer from inside it.
        var (isAsked, times) = (false, 0)
        let answering = Timer(timeInterval: 0.1, repeats: true) { timer in
            MainActor.assumeIsolated {
                times += 1
                self.settle()
                if let question = window.attachedSheet, !sheet.isOn(window),
                    let cancel = self.descendants(question.contentView, of: NSButton.self).first(where: { $0.title == text("app.action.cancel") })
                {
                    isAsked = true
                    timer.invalidate()
                    cancel.performClick(nil)
                } else if times > 100 {
                    timer.invalidate()
                    NSApp.reply(toApplicationShouldTerminate: false)
                }
            }
        }
        defer { answering.invalidate() }
        for mode in [RunLoop.Mode.common, .modalPanel] { RunLoop.main.add(answering, forMode: mode) }
        let key = try XCTUnwrap(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: .command, timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: try XCTUnwrap(sheet.pad.window).windowNumber, context: nil, characters: "q",
                charactersIgnoringModifiers: "q", isARepeat: false, keyCode: 12))
        NSApp.postEvent(key, atStart: false)
        pump { isAsked && sheet.isOn(window) }
        XCTAssertFalse(sheet.pad.signing.isEmpty(), "what was drawn is still on the paper")
        XCTAssertTrue(window.isVisible)
        sheet.close()
    }

    func testTheMenuOfARightClick() throws {
        try openInFront()
        var opened: NSMenu?
        let watching = NotificationCenter.default.addObserver(
            forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil
        ) { note in
            MainActor.assumeIsolated {
                opened = note.object as? NSMenu
                // The menu keeps the thread until it is closed.
                var times = 0
                let closing = Timer(timeInterval: 0.5, repeats: true) { timer in
                    times += 1
                    opened?.cancelTracking()
                    if times == 5 { timer.invalidate() }
                }
                RunLoop.main.add(closing, forMode: .common)
                RunLoop.main.add(closing, forMode: .eventTracking)
            }
        }
        defer { NotificationCenter.default.removeObserver(watching) }
        NSApp.postEvent(try mouse(.rightMouseDown, try place(0, 100, 115)), atStart: false)
        pump { opened != nil }
        XCTAssertTrue(opened?.items.contains { $0.title == text("app.editor.did.duplicate") } == true)
        XCTAssertTrue(objects[0].isSelected)
    }
}

/// That the tests above never start where somebody works.
final class RealInputGuardTests: XCTestCase {
    func testOnlyOnAMachineOfGitHub() throws {
        let there = ["PDFAPP_REAL_INPUT": "1", "PDFAPP_SEEN": "1", "CI": "true", "GITHUB_ACTIONS": "true", "RUNNER_OS": "macOS"]
        XCTAssertTrue(RealInputTests.isAllowed(there, home: "/Users/runner", user: "runner"))
        XCTAssertFalse(RealInputTests.isAllowed(there, home: "/Users/somebody", user: "somebody"))
        for key in there.keys {
            var one = there
            one[key] = nil
            XCTAssertFalse(RealInputTests.isAllowed(one, home: "/Users/runner", user: "runner"), key)
        }
    }
}
