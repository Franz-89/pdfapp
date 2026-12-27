import AppKit
import PdfappCore

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    private let service: PdfService
    private let executor = QueueExecutor()
    private let preferences = Preferences.ofThisUser()
    private lazy var thumbnails = Thumbnails(service: service, executor: executor)
    private(set) var windows: [MainWindowController] = []
    private var hasFinishedLaunching = false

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
        hasFinishedLaunching = true
        NSApp.activate()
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
        let free = ordered.first { $0.workspace.files.isEmpty && $0.workspace.stage != .running }
        let target = free ?? openWindow()
        target.workspace.add(files)
        target.window?.makeKeyAndOrderFront(nil)
    }

    // MARK: Quitting

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard let busy = windows.first(where: { $0.workspace.stage == .running }) else { return .terminateNow }
        busy.askToStop { [weak self] in
            busy.workspace.stop()
            busy.window?.close()
            // There may be other jobs, each with its question.
            if self?.windows.isEmpty == false { NSApp.terminate(nil) }
        }
        return .terminateCancel
    }

    func applicationWillTerminate(_ notification: Notification) { preferences.flush() }

    // MARK: Menu

    /// The licenses of what is inside the app.
    @objc func showLicenses(_ sender: Any?) {
        if let folder = Bundle.main.url(forResource: "Licenses", withExtension: nil) { NSWorkspace.shared.open(folder) }
    }
}
