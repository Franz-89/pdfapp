import AppKit

/// Asks for the password of a protected file, and stays until it is right or the person gives up.
@MainActor
final class PasswordSheet: NSObject {
    private let window: NSWindow
    private let field: SecretField
    private let problem = Label(text("error.wrong-password"), font: .caption, color: .systemRed)
    private let open: NSButton
    private let cancel: NSButton
    private let spinner = NSProgressIndicator()
    private let item: DocumentItem
    private let workspace: Workspace
    private var done: ((Bool) -> Void)?

    static func ask(
        for item: DocumentItem, in workspace: Workspace, over parent: NSWindow, then done: @escaping (Bool) -> Void
    ) {
        let sheet = PasswordSheet(item, workspace)
        sheet.done = done
        parent.beginSheet(sheet.window) { _ in
            // Keeps the sheet alive while it is on screen.
            withExtendedLifetime(sheet) {}
        }
        sheet.window.makeFirstResponder(sheet.field.input)
    }

    private init(_ item: DocumentItem, _ workspace: Workspace) {
        self.item = item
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
        let title = Label(text("app.password.title", item.name), font: .systemFont(ofSize: 14, weight: .semibold), lines: 3)
        let detail = Label(text("app.password.detail"), color: .secondaryLabelColor)
        problem.isHidden = true
        spinner.style = .spinning
        spinner.controlSize = .small
        spinner.isDisplayedWhenStopped = false
        open.keyEquivalent = "\r"
        open.isEnabled = false
        cancel.keyEquivalent = "\u{1b}"
        open.onAction { [weak self] in self?.tryPassword() }
        cancel.onAction { [weak self] in self?.close(false) }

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
        workspace.unlock(item, with: password) { [weak self] isRight in
            guard let self else { return }
            self.spinner.stopAnimation(nil)
            if isRight { return self.close(true) }
            self.problem.isHidden = false
            self.open.isEnabled = true
            self.window.setContentSize(self.window.contentView?.fittingSize ?? self.window.frame.size)
            self.window.makeFirstResponder(self.field.input)
            announce(self.problem.stringValue)
        }
    }

    private func close(_ isUnlocked: Bool) {
        guard let done else { return }
        self.done = nil
        window.sheetParent?.endSheet(window)
        done(isUnlocked)
    }
}
