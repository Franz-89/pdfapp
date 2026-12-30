import AppKit
import PdfappCore

/// The options of the chosen tool, drawn from the catalogue, and the button that starts the job.
@MainActor
final class OptionsController: PanelPageController {
    let tool: DeskTool

    private let fields = NSStackView.vertical([], spacing: 18)
    private let notes: AdviceList
    private let missing = Label("", font: .caption, color: .secondaryLabelColor)
    private let destination: DestinationRow
    private var start: NSButton!
    private var rows: [OptionRow] = []
    private let grid: PageGridController
    private var pageActions: PageActionsRow?

    override var firstFocus: NSView? { rows.first?.focus ?? start }

    init(workspace: Workspace, grid: PageGridController) {
        self.grid = grid
        tool = workspace.desk.tool()!
        notes = AdviceList(workspace)
        destination = DestinationRow(workspace)
        super.init(workspace: workspace)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override func loadView() {
        super.loadView()
        let title = Label(tool.name, font: .systemFont(ofSize: 20, weight: .semibold))
        title.setAccessibilityRole(.init(rawValue: "AXHeading"))
        let header = NSStackView.vertical([backButton(text("app.tools"))], spacing: 4)
        header.setCustomSpacing(12, after: header.arrangedSubviews[0])
        header.addFullWidth(title)
        header.addFullWidth(Label(tool.description, color: .secondaryLabelColor))
        body.addFullWidth(header)
        body.setCustomSpacing(22, after: header)
        body.addFullWidth(fields)

        start = largeButton(tool.name) { [workspace] in workspace.act { $0.start() } }
        start.keyEquivalent = "\r"
        footer.addFullWidth(notes)
        footer.addFullWidth(destination)
        footer.addFullWidth(start)
        footer.addFullWidth(missing)
        missing.alignment = .center
        footer.setCustomSpacing(8, after: start)

        workspace.observe { [weak self] change in
            guard let self, self.workspace.desk.tool() == self.tool else { return }
            if !change.isDisjoint(with: [.options, .files, .details, .stage]) { self.refresh() }
            if change.contains(.pageSelection) { self.pageActions?.refresh() }
            // The folder may have gone, or come back, or another window may have chosen it.
            if !change.isDisjoint(with: [.stage, .destination]) { self.destination.refresh() }
        }
        refresh()
    }

    // MARK: Options

    #if DEBUG
        /// Shows values that did not come from the controls.
        func rebuild() {
            rows.forEach { $0.removeFromSuperview() }
            rows = []
            refresh()
        }
    #endif

    private func refresh() {
        let desk = workspace.desk!
        let options = desk.options()
        showPageActions()
        if options.map(\.key) != rows.map(\.key) {
            // Only what appears is made anew: the others keep the focus and what is being typed.
            let kept = Dictionary(uniqueKeysWithValues: rows.map { ($0.key, $0) })
            rows.forEach { $0.removeFromSuperview() }
            rows = options.map { kept[$0.key] ?? OptionRow($0, workspace: workspace) }
            rows.forEach(fields.addFullWidth)
            view.window?.recalculateKeyViewLoop()
        }
        fields.isHidden = fields.arrangedSubviews.isEmpty
        zip(rows, options).forEach { $0.follow($1) }
        notes.refresh()

        start.isEnabled = desk.canRun()
        let needs = desk.needs()
        missing.stringValue = needs ?? ""
        missing.isHidden = needs == nil
    }

    /// The list of pages is not written: it is made with the pages in the grid, when they can be seen.
    private func showPageActions() {
        let isNeeded = workspace.desk.pageGrid()?.isArranging == true
        if isNeeded, pageActions == nil {
            let actions = PageActionsRow(grid: grid)
            pageActions = actions
            fields.addFullWidth(actions)
        } else if !isNeeded {
            pageActions?.removeFromSuperview()
            pageActions = nil
        }
        pageActions?.refresh()
    }
}

/// What to know before starting, just above the button that starts.
@MainActor
final class AdviceList: NSStackView {
    private let workspace: Workspace
    private var shown: [Advice]?

    init(_ workspace: Workspace) {
        self.workspace = workspace
        super.init(frame: .zero)
        orientation = .vertical
        alignment = .leading
        spacing = 8
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    func refresh() {
        let advice = workspace.desk.notes()
        guard advice != shown else { return }
        shown = advice
        arrangedSubviews.forEach { $0.removeFromSuperview() }
        for one in advice {
            let isLocked = one.kind == .locked
            let note = NoteView(
                symbol: isLocked ? "lock.fill" : "exclamationmark.triangle.fill",
                color: isLocked ? .secondaryLabelColor : .systemOrange, message: one.message)
            switch one.kind {
            case .locked: note.addButton(text("app.action.enter-password")) { [workspace] in
                workspace.act { $0.askPasswords() }
            }
            case .failed: note.addButton(text("app.action.retry")) { [workspace] in
                workspace.act { $0.retry() }
            }
            default: break
            }
            addFullWidth(note)
        }
        isHidden = advice.isEmpty
    }
}

/// Where the results go.
@MainActor
final class DestinationRow: NSStackView {
    private let workspace: Workspace
    private let destination = NSPopUpButton()

    init(_ workspace: Workspace) {
        self.workspace = workspace
        super.init(frame: .zero)
        orientation = .vertical
        alignment = .leading
        spacing = 6
        addFullWidth(Label(text("app.destination"), font: .systemFont(ofSize: 13, weight: .medium), lines: 1))
        destination.setAccessibilityLabel(text("app.destination"))
        destination.onAction { [weak self] in self?.chosen() }
        destination.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        addFullWidth(destination)
        refresh()
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    func refresh() {
        destination.removeAllItems()
        let menu = destination.menu!
        let beside = NSMenuItem(title: text("app.destination.beside"), action: nil, keyEquivalent: "")
        menu.addItem(beside)
        if let place = workspace.desk.destination() {
            let folder = URL(fileURLWithPath: place.folder, isDirectory: true)
            let item = NSMenuItem(
                title: FileManager.default.displayName(atPath: folder.path), action: nil, keyEquivalent: "")
            item.image = folderIcon(folder, isMissing: place.isMissing)
            item.toolTip = folder.path
            item.representedObject = folder
            menu.addItem(item)
            destination.select(item)
            destination.toolTip = folder.path
        } else {
            destination.toolTip = nil
        }
        menu.addItem(.separator())
        menu.addItem(NSMenuItem(title: text("app.destination.choose"), action: nil, keyEquivalent: ""))
    }

    private func folderIcon(_ folder: URL, isMissing: Bool) -> NSImage? {
        guard !isMissing else {
            let warning = NSImage(systemSymbolName: "exclamationmark.triangle.fill", accessibilityDescription: nil)
            return warning?.withSymbolConfiguration(.init(paletteColors: [.white, .systemOrange]))
        }
        let icon = NSWorkspace.shared.icon(forFile: folder.path)
        icon.size = NSSize(width: 16, height: 16)
        return icon
    }

    private func chosen() {
        let index = destination.indexOfSelectedItem
        if index == 0 {
            setDestination(nil)
        } else if index == destination.numberOfItems - 1 {
            chooseFolder()
        }
    }

    private func setDestination(_ folder: URL?) {
        workspace.act { $0.setDestination(folder: folder?.path) }
        // Also when it is the same as before.
        refresh()
    }

    private func chooseFolder() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.canCreateDirectories = true
        panel.prompt = text("app.destination.use")
        panel.directoryURL = workspace.desk.folderToStartFrom().map { URL(fileURLWithPath: $0, isDirectory: true) }
        guard let window else { return }
        panel.beginSheetModal(for: window) { [weak self] answer in
            guard let self else { return }
            if answer == .OK, let folder = panel.url { self.setDestination(folder) } else { self.refresh() }
        }
    }
}

/// Something to know, with its symbol, in a quiet box.
final class NoteView: NSView {
    private let column: NSStackView

    init(symbol: String, color: NSColor, title: String? = nil, message: String) {
        column = .vertical([], spacing: 6)
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = 9
        layer?.cornerCurve = .continuous
        let icon = symbolView(symbol, size: 12, weight: .medium, color: color)
        for view in [icon, column] as [NSView] {
            view.translatesAutoresizingMaskIntoConstraints = false
            addSubview(view)
        }
        if let title {
            column.addFullWidth(Label(title, font: .systemFont(ofSize: 12, weight: .medium), lines: 2))
            column.setCustomSpacing(2, after: column.arrangedSubviews[0])
        }
        column.addFullWidth(Label(message, font: .systemFont(ofSize: 12)))
        NSLayoutConstraint.activate([
            icon.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 11),
            icon.topAnchor.constraint(equalTo: topAnchor, constant: 10),
            icon.widthAnchor.constraint(equalToConstant: 16),
            column.leadingAnchor.constraint(equalTo: icon.trailingAnchor, constant: 8),
            column.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -11),
            column.topAnchor.constraint(equalTo: topAnchor, constant: 9),
            column.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -10),
        ])
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var wantsUpdateLayer: Bool { true }
    override func updateLayer() { layer?.backgroundColor = NSColor.quaternarySystemFill.cgColor }

    func addButton(_ title: String, _ run: @escaping () -> Void) {
        let button = NSButton(title: title, target: nil, action: nil)
        button.bezelStyle = .push
        button.controlSize = .small
        button.onAction(run)
        column.addArrangedSubview(button)
    }
}
