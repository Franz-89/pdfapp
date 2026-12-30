import AppKit
import PdfappCore

@MainActor
private func launch() throws {
    // When the app is built, it draws its own icon.
    let arguments = CommandLine.arguments
    if let index = arguments.firstIndex(of: "--write-icon"), index + 1 < arguments.count {
        return try AppIcon.write(to: URL(fileURLWithPath: arguments[index + 1]))
    }

    Unseen.prepareIfNeeded()
    // The engine starts in the background, while the window is being made.
    let shared = DeskApp.ofThisUser()
    shared.prepare()

    let app = NSApplication.shared
    let delegate = AppDelegate(shared)
    app.delegate = delegate
    if !Unseen.isOn { app.setActivationPolicy(.regular) }
    // The window does not wait for the rest of the launch; the menu comes right after.
    let first = delegate.openWindow()
    MainMenu.install()
    LaunchTime.reportIfAsked()
    PagesTime.reportIfAsked(first)
    EditorTime.reportIfAsked(first)
    #if DEBUG
        Rehearsal.beginIfAsked(first)
    #endif
    // The application does not keep its delegate alive.
    withExtendedLifetime(delegate) { app.run() }
}

try MainActor.assumeIsolated { try launch() }
