import AppKit
import PdfappCore

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    /// What the windows share.
    private let shared: DeskApp
    private(set) var windows: [MainWindowController] = []

    init(_ shared: DeskApp) {
        self.shared = shared
    }

    // MARK: Windows

    @discardableResult
    func openWindow() -> MainWindowController {
        let controller = MainWindowController(workspace: Workspace(app: shared))
        controller.onClose = { [weak self] closed in self?.windows.removeAll { $0 === closed } }
        if let last = windows.last?.window, let window = controller.window {
            window.setFrame(last.frame, display: false)
            window.setFrameTopLeftPoint(last.cascadeTopLeft(from: NSPoint(x: last.frame.minX + 24, y: last.frame.maxY - 24)))
        }
        windows.append(controller)
        controller.window?.makeKeyAndOrderFront(nil)
        return controller
    }

    @objc func newWindow(_ sender: Any?) { openWindow() }

    func applicationDidFinishLaunching(_ notification: Notification) {
        if !Unseen.isOn { NSApp.activate() }
    }

    /// Coming back from another program, which may have changed the files.
    func applicationDidBecomeActive(_ notification: Notification) {
        windows.forEach { $0.workspace.act { $0.lookAgain() } }
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        if windows.isEmpty { openWindow() }
        return true
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    /// Files from Finder, "Open with" and the Dock. They go to an empty window, or to a new one: work in
    /// progress is never mixed with them.
    func application(_ application: NSApplication, open urls: [URL]) {
        let files = urls.filter(\.isFileURL)
        guard !files.isEmpty else { return }
        let ordered = windows.sorted { $0.window?.isKeyWindow ?? false && !($1.window?.isKeyWindow ?? false) }
        let free = ordered.first { controller in
            let desk = controller.workspace.desk!
            return desk.shown().isEmpty && !desk.isAdding() && desk.canAddFiles()
        }
        let target = free ?? openWindow()
        target.workspace.add(files)
        target.window?.makeKeyAndOrderFront(nil)
    }

    // MARK: Quitting

    /// With jobs in progress it asks once, and quits when all of them have removed their temporary files.
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        windows.forEach { $0.workspace.confirmTyped() }
        let busy = windows.filter { $0.workspace.desk.mustAskToClose() }
        guard let first = busy.first else { return leaveEdits(sender) ? .terminateLater : .terminateNow }
        first.askToStop { [weak self] isStopping in
            guard isStopping else { return sender.reply(toApplicationShouldTerminate: false) }
            var left = busy.count
            for window in busy {
                window.workspace.stop {
                    left -= 1
                    if left == 0, self?.leaveEdits(sender) != true { sender.reply(toApplicationShouldTerminate: true) }
                }
            }
        }
        return .terminateLater
    }

    /// Asks about what was added and not saved, one window after the other: the first that stays open stops it. False
    /// when there is nothing to ask.
    private func leaveEdits(_ sender: NSApplication) -> Bool {
        guard let next = windows.first(where: { $0.workspace.desk.hasUnsavedEdits() }) else { return false }
        next.window?.makeKeyAndOrderFront(nil)
        next.workspace.stop { [weak self] in
            next.window?.close()
            if self?.leaveEdits(sender) != true { sender.reply(toApplicationShouldTerminate: true) }
        } stayed: {
            sender.reply(toApplicationShouldTerminate: false)
        }
        return true
    }

    func applicationWillTerminate(_ notification: Notification) {
        shared.finish()
    }

    // MARK: Menu

    @objc func installCommandLine(_ sender: Any?) {
        let front = windows.first { $0.window?.isMainWindow == true } ?? windows.last ?? openWindow()
        guard let window = front.window, window.attachedSheet == nil else { return NSSound.beep() }
        window.makeKeyAndOrderFront(nil)
        CommandLineSheet.show(.bundled(name: appName()), over: window)
    }

    private(set) var shortcuts: ShortcutsWindow?

    @objc func showShortcuts(_ sender: Any?) {
        let window = shortcuts ?? (windows.last ?? openWindow()).workspace.desk.map { ShortcutsWindow($0.editorShortcuts()) }
        shortcuts = window
        window?.window?.makeKeyAndOrderFront(nil)
    }

    /// The licenses of what is inside the app.
    @objc func showLicenses(_ sender: Any?) {
        // The list is selected among the folders with the texts, because it says which is which.
        guard let list = Bundle.main.url(forResource: "README", withExtension: "txt", subdirectory: "Licenses") else {
            return NSSound.beep()
        }
        NSWorkspace.shared.activateFileViewerSelecting([list])
    }
}
