import AppKit

/// What can be done to the selected pages: it takes the place of the option with their list.
@MainActor
final class PageActionsRow: NSStackView {
    private weak var grid: PageGridController?
    private var buttons: [(button: NSButton, command: PageGridController.Command)] = []

    init(grid: PageGridController) {
        self.grid = grid
        super.init(frame: .zero)
        orientation = .vertical
        alignment = .leading
        spacing = 8
        addFullWidth(Label(text("app.pages.hint"), font: .caption, color: .secondaryLabelColor))
        setCustomSpacing(14, after: arrangedSubviews[0])
        addPair(("app.pages.rotate-left", "rotate.left", .rotateLeft), ("app.pages.rotate-right", "rotate.right", .rotateRight))
        addPair(("app.pages.duplicate", "plus.square.on.square", .duplicate), ("app.pages.delete", "trash", .delete))
        addFullWidth(button("app.pages.insert", "plus.rectangle.on.rectangle", .insert))
        addFullWidth(button("app.pages.reset", "arrow.counterclockwise", .reset))
        refresh()
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    var focus: NSView? { buttons.first?.button }

    func refresh() { buttons.forEach { $0.button.isEnabled = grid?.can($0.command) ?? false } }

    private typealias Entry = (key: String, symbol: String, command: PageGridController.Command)

    private func addPair(_ first: Entry, _ second: Entry) {
        let pair = NSStackView(views: [button(first.key, first.symbol, first.command), button(second.key, second.symbol, second.command)])
        pair.distribution = .fillEqually
        pair.spacing = 8
        addFullWidth(pair)
    }

    private func button(_ key: String, _ symbol: String, _ command: PageGridController.Command) -> NSButton {
        // The space keeps the words away from the symbol.
        let button = NSButton(title: " " + text(key), target: nil, action: nil)
        button.setAccessibilityLabel(text(key))
        button.bezelStyle = .push
        button.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)
        button.imagePosition = .imageLeading
        button.imageHugsTitle = true
        button.lineBreakMode = .byTruncatingTail
        button.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        button.onAction { [weak grid] in grid?.perform(command) }
        buttons.append((button, command))
        return button
    }
}
