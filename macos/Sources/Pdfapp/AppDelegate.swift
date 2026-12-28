import AppKit
import PdfappCore

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    private let service: PdfService
    private let executor = QueueExecutor()
    private let preferences = Preferences.ofThisUser()
    private lazy var thumbnails = Thumbnails(service: service, executor: executor)
    private(set) var windows: [MainWindowController] = []

    init(service: PdfService) {
        self.service = service
    }

    // MARK: Windows

    @discardableResult
    func openWindow() -> MainWindowController {
        let workspace = Workspace(service: service, executor: executor, preferences: preferences)
        let controller = MainWindowController(workspace: workspace, thumbnails: thumbnails)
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
        NSApp.activate()
        DispatchQueue.global(qos: .utility).async { PrivateFolder.sweep() }
    }

    /// Coming back from another program, which may have changed the files.
    func applicationDidBecomeActive(_ notification: Notification) { windows.forEach { $0.workspace.lookAgain() } }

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
        let free = ordered.first { $0.workspace.files.isEmpty && $0.workspace.stage != .running }
        let target = free ?? openWindow()
        target.workspace.add(files)
        target.window?.makeKeyAndOrderFront(nil)
    }

    // MARK: Quitting

    /// With jobs in progress it asks once, and quits when all of them have removed their temporary files.
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        let busy = windows.filter { $0.workspace.stage == .running }
        guard let first = busy.first else { return .terminateNow }
        first.askToStop { isStopping in
            guard isStopping else { return sender.reply(toApplicationShouldTerminate: false) }
            var left = busy.count
            for window in busy {
                window.workspace.stop {
                    left -= 1
                    if left == 0 { sender.reply(toApplicationShouldTerminate: true) }
                }
            }
        }
        return .terminateLater
    }

    func applicationWillTerminate(_ notification: Notification) {
        preferences.flush()
        PrivateFolder.removeAll()
    }

    // MARK: Menu

    @objc func installCommandLine(_ sender: Any?) {
        let front = windows.first { $0.window?.isMainWindow == true } ?? windows.last ?? openWindow()
        guard let window = front.window, window.attachedSheet == nil else { return NSSound.beep() }
        window.makeKeyAndOrderFront(nil)
        CommandLineSheet.show(.bundled(name: appName()), over: window)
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
