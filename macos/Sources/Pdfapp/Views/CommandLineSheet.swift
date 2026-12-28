import AppKit
import PdfappCore

/// "Install Command Line Tool…": does what it can without a password, and otherwise gives the command to type.
/// The app never asks for the password.
@MainActor
enum CommandLineSheet {
    static func show(_ tool: CommandLineTool, over window: NSWindow) {
        let place = tool.link.path
        switch tool.state {
        case .temporary:
            tell("app.cli.move.title", "app.cli.move.detail", appName(), over: window)
        case .absent, .stale:
            do {
                try tool.install()
                tell("app.cli.installed.title", "app.cli.installed.detail", tool.link.lastPathComponent, over: window)
            } catch {
                let folder = tool.link.deletingLastPathComponent().path
                give(
                    tool.installCommand, title: text("app.cli.manual.title"),
                    detail: text("app.cli.manual.detail", folder), over: window)
            }
        case .installed:
            offerToRemove(tool, over: window)
        case .taken(let occupant):
            let detail: String
            switch occupant {
            case .link(let target): detail = text("app.cli.taken.link", place, target)
            case .file: detail = text("app.cli.taken.file", place)
            case .folder: detail = text("app.cli.taken.folder", place)
            }
            let alert = alert(text("app.cli.taken.title", place), detail)
            alert.addButton(withTitle: text("app.cli.done"))
            alert.beginSheetModal(for: window)
        }
    }

    private static func offerToRemove(_ tool: CommandLineTool, over window: NSWindow) {
        let alert = alert(text("app.cli.already.title"), text("app.cli.already.detail", tool.link.path))
        alert.addButton(withTitle: text("app.cli.done"))
        alert.addButton(withTitle: text("app.cli.remove")).hasDestructiveAction = true
        alert.beginSheetModal(for: window) { answer in
            guard answer == .alertSecondButtonReturn else { return }
            do {
                try tool.remove()
                tell("app.cli.removed.title", nil, "", over: window)
            } catch {
                give(tool.removeCommand, title: text("app.cli.manual-remove.title"), detail: "", over: window)
            }
        }
    }

    private static func alert(_ title: String, _ detail: String) -> NSAlert {
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = detail
        return alert
    }

    private static func tell(_ title: String, _ detail: String?, _ value: String, over window: NSWindow) {
        let alert = alert(text(title, value), detail.map { text($0, value) } ?? "")
        alert.addButton(withTitle: text("app.cli.done"))
        alert.beginSheetModal(for: window)
    }

    /// The command, to be read, selected or copied.
    private static func give(_ command: String, title: String, detail: String, over window: NSWindow) {
        let alert = alert(title, detail)
        let words = NSTextField(wrappingLabelWithString: command)
        words.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
        words.isSelectable = true
        words.lineBreakMode = .byCharWrapping
        let copy = NSButton(title: text("app.cli.copy"), target: nil, action: nil)
        copy.onAction { [weak copy] in
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(command, forType: .string)
            copy?.title = text("app.cli.copied")
            announce(text("app.cli.copied"))
        }
        let stack = NSStackView.vertical([], spacing: 8)
        stack.addFullWidth(words)
        stack.addArrangedSubview(copy)
        let width: CGFloat = 300
        words.preferredMaxLayoutWidth = width
        stack.widthAnchor.constraint(equalToConstant: width).isActive = true
        stack.frame = NSRect(origin: .zero, size: stack.fittingSize)
        alert.accessoryView = stack
        alert.addButton(withTitle: text("app.cli.done"))
        alert.beginSheetModal(for: window)
    }
}
