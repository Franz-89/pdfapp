import AppKit
import PdfappCore

/// The tools that take the documents on the desk: in groups, or, while searching, in one list without
/// headings, the best first.
@MainActor
final class ToolListController: NSViewController, NSTableViewDataSource, NSTableViewDelegate, PanelPage {
    private enum Row: Equatable {
        case group(String)
        case tool(Tool)
    }

    private let workspace: Workspace
    private let table = ToolTableView()
    private let nothing = Label(text("app.search.nothing"), color: .secondaryLabelColor)
    private var rows: [Row] = []

    var firstFocus: NSView? { table }

    init(workspace: Workspace) {
        self.workspace = workspace
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override func loadView() {
        view = NSView()
        table.addTableColumn(NSTableColumn(identifier: .init("tool")))
        table.headerView = nil
        table.style = .inset
        table.backgroundColor = .clear
        table.intercellSpacing = NSSize(width: 0, height: 0)
        table.floatsGroupRows = false
        table.allowsEmptySelection = true
        table.dataSource = self
        table.delegate = self
        table.setAccessibilityLabel(text("app.tools"))
        table.onChoose = { [weak self] in self?.choose($0) }

        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.automaticallyAdjustsContentInsets = false
        scroll.contentInsets = NSEdgeInsets(top: 4, left: 0, bottom: 12, right: 0)
        scroll.fill(view)

        nothing.alignment = .center
        nothing.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(nothing)
        NSLayoutConstraint.activate([
            nothing.topAnchor.constraint(equalTo: view.topAnchor, constant: 32),
            nothing.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 20),
            nothing.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -20),
        ])
        workspace.observe { [weak self] in
            if !$0.isDisjoint(with: [.files, .tools, .stage]) { self?.refresh() }
        }
        refresh()
    }

    private func refresh() {
        guard workspace.stage == .tools else { return }
        let offered = workspace.offeredTools
        let next =
            workspace.isSearching
            ? offered.map(Row.tool)
            : Catalogue.grouped(offered).flatMap { group in [Row.group(group.title)] + group.tools.map(Row.tool) }
        nothing.isHidden = !next.isEmpty
        guard next != rows else { return }
        let isFirst = rows.isEmpty || next.isEmpty
        let old = rows
        rows = next
        guard !isFirst, view.window != nil, !Motion.isReduced else { return table.reloadData() }
        table.beginUpdates()
        for change in next.difference(from: old, by: ==) {
            switch change {
            case .remove(let index, _, _): table.removeRows(at: [index], withAnimation: .effectFade)
            case .insert(let index, _, _): table.insertRows(at: [index], withAnimation: .effectFade)
            }
        }
        table.endUpdates()
    }

    private func choose(_ row: Int) {
        guard rows.indices.contains(row), case .tool(let tool) = rows[row] else { return }
        workspace.choose(tool)
        table.deselectAll(nil)
    }

    /// Return in the search field takes the first tool found.
    func chooseFirst() {
        if let first = rows.firstIndex(where: { if case .tool = $0 { true } else { false } }) { choose(first) }
    }

    func focus() {
        view.window?.makeFirstResponder(table)
        table.selectFirst()
    }

    func numberOfRows(in tableView: NSTableView) -> Int { rows.count }

    func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat {
        if case .group = rows[row] { row == 0 ? 26 : 38 } else { 34 }
    }

    func tableView(_ tableView: NSTableView, shouldSelectRow row: Int) -> Bool {
        if case .tool = rows[row] { true } else { false }
    }

    func tableView(_ tableView: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
        if case .tool = rows[row] { HoverRowView() } else { nil }
    }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        switch rows[row] {
        case .group(let title):
            let label = Label(
                title, font: .systemFont(ofSize: 11, weight: .semibold), color: .secondaryLabelColor, lines: 1)
            let cell = NSTableCellView()
            label.translatesAutoresizingMaskIntoConstraints = false
            cell.addSubview(label)
            NSLayoutConstraint.activate([
                label.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: 2),
                label.trailingAnchor.constraint(equalTo: cell.trailingAnchor),
                label.bottomAnchor.constraint(equalTo: cell.bottomAnchor, constant: -5),
            ])
            return cell
        case .tool(let tool): return ToolCellView(tool)
        }
    }

    func tableView(_ tableView: NSTableView, typeSelectStringFor column: NSTableColumn?, row: Int) -> String? {
        if case .tool(let tool) = rows[row] { tool.name } else { nil }
    }
}

/// A list where one click, Return or Space chooses.
final class ToolTableView: NSTableView {
    var onChoose: ((Int) -> Void)?

    override func keyDown(with event: NSEvent) {
        if event.specialKey == .carriageReturn || event.specialKey == .enter || event.characters == " " {
            onChoose?(selectedRow)
        } else {
            super.keyDown(with: event)
        }
    }

    override func mouseDown(with event: NSEvent) {
        super.mouseDown(with: event)
        let row = row(at: convert(event.locationInWindow, from: nil))
        // `super` returns when the button is released: leaving the row before that changes nothing.
        if row >= 0, row == selectedRow { onChoose?(row) }
    }

    func selectFirst() {
        guard selectedRow < 0 else { return }
        for row in 0..<numberOfRows where delegate?.tableView?(self, shouldSelectRow: row) ?? true {
            selectRowIndexes([row], byExtendingSelection: false)
            return
        }
    }

    override func becomeFirstResponder() -> Bool {
        if NSApp.currentEvent?.type == .keyDown { selectFirst() }
        return super.becomeFirstResponder()
    }

    override func accessibilityPerformPress() -> Bool {
        onChoose?(selectedRow)
        return true
    }
}

private final class ToolCellView: NSTableCellView {
    private let symbol: NSImageView
    private let name: Label

    init(_ tool: Tool) {
        symbol = symbolView(Catalogue.symbol(for: tool.id), size: 15, weight: .medium, color: .controlAccentColor)
        name = Label(tool.name, font: .systemFont(ofSize: 14), lines: 1)
        super.init(frame: .zero)
        toolTip = tool.description
        setAccessibilityHelp(tool.description)
        for view in [symbol, name] {
            view.translatesAutoresizingMaskIntoConstraints = false
            addSubview(view)
        }
        textField = name
        NSLayoutConstraint.activate([
            symbol.centerXAnchor.constraint(equalTo: leadingAnchor, constant: 14),
            symbol.centerYAnchor.constraint(equalTo: centerYAnchor),
            name.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 36),
            name.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -4),
            name.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var backgroundStyle: NSView.BackgroundStyle {
        didSet { symbol.contentTintColor = backgroundStyle == .emphasized ? .white : .controlAccentColor }
    }
}

/// A row that answers to the pointer.
private final class HoverRowView: NSTableRowView {
    private var isHovered = false { didSet { needsDisplay = true } }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(
            NSTrackingArea(
                rect: .zero, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    override func mouseEntered(with event: NSEvent) { isHovered = true }
    override func mouseExited(with event: NSEvent) { isHovered = false }

    override func drawBackground(in dirtyRect: NSRect) {
        guard isHovered, !isSelected else { return }
        NSColor.quaternarySystemFill.setFill()
        NSBezierPath(roundedRect: bounds.insetBy(dx: 10, dy: 0), xRadius: 8, yRadius: 8).fill()
    }
}
