import AppKit
import PdfappCore

/// The keys of the editor of the pages. The menus show those with ⌘; the others, such as the arrows that move and turn,
/// are nowhere else.
@MainActor
final class ShortcutsWindow: NSWindowController {
    private static let width: CGFloat = 420

    init(_ groups: [EditorKeyGroup]) {
        let column = NSStackView.vertical([], spacing: 7)
        for group in groups {
            let title = Label(group.title, font: .systemFont(ofSize: 13, weight: .semibold), lines: 1)
            title.setAccessibilityRole(.init(rawValue: "AXHeading"))
            if let last = column.arrangedSubviews.last { column.setCustomSpacing(18, after: last) }
            column.addFullWidth(title)
            for row in group.rows { column.addFullWidth(Self.line(row)) }
        }
        let content = FlippedView()
        column.fill(content, insets: NSEdgeInsets(top: 18, left: 20, bottom: 20, right: 20))
        content.translatesAutoresizingMaskIntoConstraints = false
        let scroll = NSScrollView()
        scroll.documentView = content
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.drawsBackground = false
        NSLayoutConstraint.activate([
            content.widthAnchor.constraint(equalTo: scroll.contentView.widthAnchor),
            content.topAnchor.constraint(equalTo: scroll.contentView.topAnchor),
        ])
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: Self.width, height: 520), styleMask: [.titled, .closable, .resizable],
            backing: .buffered, defer: true)
        window.title = text("app.menu.shortcuts")
        window.contentMinSize = NSSize(width: Self.width, height: 240)
        window.isReleasedWhenClosed = false
        window.contentView = scroll
        window.center()
        super.init(window: window)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    private static func line(_ row: EditorKeyRow) -> NSView {
        let name = Label(row.label)
        let keys = NSTextField(labelWithString: row.keys.joined(separator: "   "))
        keys.textColor = .secondaryLabelColor
        keys.setContentCompressionResistancePriority(.required, for: .horizontal)
        keys.setContentHuggingPriority(.required, for: .horizontal)
        name.setContentHuggingPriority(.init(1), for: .horizontal)
        let line = NSStackView(views: [name, keys])
        line.alignment = .firstBaseline
        line.spacing = 16
        // One thing for a screen reader.
        line.setAccessibilityElement(true)
        line.setAccessibilityRole(.staticText)
        line.setAccessibilityLabel("\(row.label): \(row.keys.joined(separator: ", "))")
        return line
    }

    // Escape and ⌘W close it, as they do every window that only says something.
    override func cancelOperation(_ sender: Any?) { close() }
}
