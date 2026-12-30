import AppKit
import PdfappCore
import XCTest

@testable import Pdfapp

/// The tests, the rehearsal and the measures must not disturb who is working on the computer.
@MainActor
final class UnseenTests: DeskTestCase {
    func testNothingComesOnTheScreen() throws {
        try XCTSkipUnless(Unseen.isOn, "PDFAPP_SEEN is set")
        var seen: [String] = []
        func watch(_ what: String) {
            for _ in 0..<40 {
                RunLoop.main.run(until: Date().addingTimeInterval(0.01))
                seen += Self.inSight().map { "\(what) \($0)" }
            }
        }
        let controller = makeWindow()
        let window = try XCTUnwrap(controller.window)
        // All the ways that the app and the tests have of showing a window.
        window.makeKeyAndOrderFront(nil)
        watch("window")
        window.orderFrontRegardless()
        window.setContentSize(NSSize(width: 1500, height: 1000))
        window.center()
        window.setFrameTopLeftPoint(NSPoint(x: 100, y: 800))
        window.setFrame(NSRect(x: 50, y: 50, width: 900, height: 600), display: true, animate: true)
        watch("moved")
        add([try pdf("locked.pdf", password: "x")], to: controller.workspace)
        controller.workspace.act { $0.askPasswords() }
        XCTAssertNotNil(window.attachedSheet)
        watch("sheet")
        controller.workspace.act { $0.giveUpPassword() }
        window.attachedSheet.map(window.endSheet)
        controller.askToStop { _ in }
        XCTAssertNotNil(window.attachedSheet)
        watch("alert")
        window.attachedSheet.map(window.endSheet)

        // What the editor of the pages can show besides.
        NSColorPanel.shared.orderFront(nil)
        watch("colours")
        NSColorPanel.shared.orderOut(nil)
        XCTAssertFalse(NSMenu(title: "menu").popUp(positioning: nil, at: .zero, in: window.contentView))
        watch("menu")
        NSApp.orderFrontCharacterPalette(nil)
        watch("characters")

        XCTAssertTrue(window.isVisible, "it is there, and drawn")
        XCTAssertEqual(seen, [])
        XCTAssertEqual(NSApp.activationPolicy(), .prohibited, "no icon in the Dock and no menus")
        XCTAssertFalse(NSApp.isActive)
        XCTAssertNotEqual(NSWorkspace.shared.frontmostApplication?.processIdentifier, getpid())
        window.orderOut(nil)
    }
}
