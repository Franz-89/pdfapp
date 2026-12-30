import AppKit
import PdfappCore

/// Asks for the password of a protected file, and stays until it is right or the person gives up.
@MainActor
final class PasswordSheet: NSObject {
    private let window: NSWindow
    private let field: SecretField
    private let problem = Label(text("error.wrong-password"), font: .caption, color: .systemRed)
    private let open: NSButton
    private let cancel: NSButton
    private let spinner = NSProgressIndicator()
    /// The number of the file asked about.
    let file: UInt32
    private let workspace: Workspace
    private var onEnd: (() -> Void)?

    /// Shows the question. `onEnd` is called when it goes away, whatever the answer.
    static func ask(
        for file: DeskFile, in workspace: Workspace, over parent: NSWindow, onEnd: @escaping () -> Void
    ) -> PasswordSheet {
        let sheet = PasswordSheet(file, workspace)
        sheet.onEnd = onEnd
        parent.beginSheet(sheet.window) { _ in
            // Keeps the sheet alive while it is on screen.
            withExtendedLifetime(sheet) {}
        }
        sheet.window.makeFirstResponder(sheet.field.input)
        return sheet
    }

    private init(_ file: DeskFile, _ workspace: Workspace) {
        self.file = file.id
        self.workspace = workspace
        window = NSWindow(contentRect: .zero, styleMask: [.titled], backing: .buffered, defer: true)
        open = NSButton(title: text("app.password.open"), target: nil, action: nil)
        cancel = NSButton(title: text("app.action.cancel"), target: nil, action: nil)
        var changed: () -> Void = {}
        field = SecretField(label: text("app.password")) { _ in changed() }
        super.init()
        changed = { [weak self] in
            self?.problem.isHidden = true
            self?.open.isEnabled = self?.field.string.isEmpty == false
        }

        let icon = symbolView("lock.fill", size: 26, weight: .medium, color: .controlAccentColor)
        let title = Label(text("app.password.title", file.displayName), font: .systemFont(ofSize: 14, weight: .semibold), lines: 3)
        let detail = Label(text("app.password.detail"), color: .secondaryLabelColor)
        problem.isHidden = true
        spinner.style = .spinning
        spinner.controlSize = .small
        spinner.isDisplayedWhenStopped = false
        open.keyEquivalent = "\r"
        open.isEnabled = false
        cancel.keyEquivalent = "\u{1b}"
        open.onAction { [weak self] in self?.tryPassword() }
        cancel.onAction { [weak self] in self?.giveUp() }

        let words = NSStackView.vertical([], spacing: 6)
        words.addFullWidth(title)
        words.addFullWidth(detail)
        words.addFullWidth(field)
        words.addFullWidth(problem)
        words.setCustomSpacing(14, after: detail)
        let space = NSView()
        space.setContentHuggingPriority(.init(1), for: .horizontal)
        let buttons = NSStackView(views: [space, spinner, cancel, open])
        words.addFullWidth(buttons)
        words.setCustomSpacing(18, after: field)
        words.setCustomSpacing(12, after: problem)

        let content = NSView()
        for view in [icon, words] as [NSView] {
            view.translatesAutoresizingMaskIntoConstraints = false
            content.addSubview(view)
        }
        NSLayoutConstraint.activate([
            icon.leadingAnchor.constraint(equalTo: content.leadingAnchor, constant: 22),
            icon.topAnchor.constraint(equalTo: content.topAnchor, constant: 22),
            icon.widthAnchor.constraint(equalToConstant: 32),
            words.leadingAnchor.constraint(equalTo: icon.trailingAnchor, constant: 14),
            words.trailingAnchor.constraint(equalTo: content.trailingAnchor, constant: -20),
            words.topAnchor.constraint(equalTo: content.topAnchor, constant: 22),
            words.bottomAnchor.constraint(equalTo: content.bottomAnchor, constant: -18),
            words.widthAnchor.constraint(equalToConstant: 330),
        ])
        window.contentView = content
        // Nothing is lost by quitting here.
        window.preventsApplicationTerminationWhenModal = false
        window.setContentSize(content.fittingSize)
    }

    private func tryPassword() {
        let password = field.string
        guard !password.isEmpty else { return }
        open.isEnabled = false
        spinner.startAnimation(nil)
        workspace.act { $0.unlock(file: file, password: password) }
    }

    /// The desk has tried the password. When it is not right the question stays.
    func answered(_ isRight: Bool) {
        spinner.stopAnimation(nil)
        if isRight { return leave() }
        problem.isHidden = false
        open.isEnabled = true
        window.setContentSize(window.contentView?.fittingSize ?? window.frame.size)
        window.makeFirstResponder(field.input)
        announce(problem.stringValue)
    }

    private func giveUp() {
        leave()
        workspace.act { $0.giveUpPassword() }
    }

    func leave() {
        guard let onEnd else { return }
        self.onEnd = nil
        window.sheetParent?.endSheet(window)
        onEnd()
    }
}
