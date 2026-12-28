import AppKit
import PdfappCore

/// The options of the chosen tool, drawn from the catalogue, and the button that starts the job.
@MainActor
final class OptionsController: PanelPageController {
    let form: OptionsForm
    private let onStart: () -> Void
    private let onUnlock: () -> Void

    private let fields = NSStackView.vertical([], spacing: 18)
    private let notes = NSStackView.vertical([], spacing: 8)
    private let missing = Label("", font: .caption, color: .secondaryLabelColor)
    private let destination = NSPopUpButton()
    private var start: NSButton!
    private var rows: [OptionRow] = []
    private let grid: PageGridController
    private var pageActions: PageActionsRow?
    private var shownAdvice: [Workspace.Advice]?

    override var firstFocus: NSView? { rows.first?.focus ?? start }

    init(
        workspace: Workspace, grid: PageGridController, onStart: @escaping () -> Void, onUnlock: @escaping () -> Void
    ) {
        self.grid = grid
        form = workspace.form!
        self.onStart = onStart
        self.onUnlock = onUnlock
        super.init(workspace: workspace)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override func loadView() {
        super.loadView()
        let tool = form.tool
        let title = Label(tool.name, font: .systemFont(ofSize: 20, weight: .semibold))
        title.setAccessibilityRole(.init(rawValue: "AXHeading"))
        let header = NSStackView.vertical([backButton(text("app.tools"))], spacing: 4)
        header.setCustomSpacing(12, after: header.arrangedSubviews[0])
        header.addFullWidth(title)
        header.addFullWidth(Label(tool.description, color: .secondaryLabelColor))
        body.addFullWidth(header)
        body.setCustomSpacing(22, after: header)
        body.addFullWidth(fields)

        let place = NSStackView.vertical(
            [Label(text("app.destination"), font: .systemFont(ofSize: 13, weight: .medium), lines: 1)], spacing: 6)
        destination.setAccessibilityLabel(text("app.destination"))
        destination.onAction { [weak self] in self?.destinationChosen() }
        destination.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        place.addFullWidth(destination)

        start = largeButton(tool.name) { [weak self] in self?.onStart() }
        start.keyEquivalent = "\r"
        footer.addFullWidth(notes)
        footer.addFullWidth(place)
        footer.addFullWidth(start)
        footer.addFullWidth(missing)
        missing.alignment = .center
        footer.setCustomSpacing(8, after: start)

        showDestinations()
        NotificationCenter.default.addObserver(
            self, selector: #selector(showDestinations), name: Preferences.destinationChanged,
            object: workspace.preferences)
        workspace.observe { [weak self] change in
            guard let self, self.workspace.form === self.form else { return }
            if !change.isDisjoint(with: [.options, .files, .details, .stage]) { self.refresh() }
            if change.contains(.pageSelection) { self.pageActions?.refresh() }
            // The folder may have gone, or come back.
            if change.contains(.stage) { self.showDestinations() }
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
        let visible = form.visible.filter { $0.kind != .pageList }
        showPageActions()
        if visible.map(\.key) != rows.map(\.option.key) {
            // Only what appears is made anew: the others keep the focus and what is being typed.
            let kept = Dictionary(uniqueKeysWithValues: rows.map { ($0.option.key, $0) })
            rows.forEach { $0.removeFromSuperview() }
            rows = visible.map { kept[$0.key] ?? OptionRow(option: $0, form: form) }
            rows.forEach(fields.addFullWidth)
            view.window?.recalculateKeyViewLoop()
        }
        fields.isHidden = fields.arrangedSubviews.isEmpty
        for row in rows {
            row.follow()
            row.showProblem(form.problem(row.option, pageCount: workspace.onlyPageCount))
        }
        showNotes()

        start.isEnabled = workspace.canRun && workspace.stage == .options
        // Not twice, when a note already says it.
        let needs = workspace.whatIsMissing.flatMap { needs in
            workspace.advice.contains { $0.message == needs } ? nil : needs
        }
        missing.stringValue = needs ?? ""
        missing.isHidden = needs == nil
    }

    /// The list of pages is not written: it is made with the pages in the grid, when they can be seen.
    private func showPageActions() {
        let isNeeded = workspace.pageEditor != nil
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

    /// What to know before starting, just above the button that starts.
    private func showNotes() {
        var advice = workspace.advice
        if let failure = workspace.startFailure {
            advice.append(Workspace.Advice(kind: .signed, message: failure))
        }
        guard advice != shownAdvice else { return }
        shownAdvice = advice
        notes.arrangedSubviews.forEach { $0.removeFromSuperview() }
        for one in advice {
            let isLocked = one.kind == .locked
            let note = NoteView(
                symbol: isLocked ? "lock.fill" : "exclamationmark.triangle.fill",
                color: isLocked ? .secondaryLabelColor : .systemOrange, message: one.message)
            switch one.kind {
            case .locked: note.addButton(text("app.action.enter-password")) { [weak self] in self?.onUnlock() }
            case .failed: note.addButton(text("app.action.retry")) { [workspace] in workspace.retry() }
            default: break
            }
            notes.addFullWidth(note)
        }
        notes.isHidden = advice.isEmpty
    }

    // MARK: Destination

    @objc private func showDestinations() {
        destination.removeAllItems()
        let menu = destination.menu!
        let beside = NSMenuItem(title: text("app.destination.beside"), action: nil, keyEquivalent: "")
        menu.addItem(beside)
        if let folder = workspace.preferences.destination {
            let item = NSMenuItem(
                title: FileManager.default.displayName(atPath: folder.path), action: nil, keyEquivalent: "")
            item.image = folderIcon(folder)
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

    private func folderIcon(_ folder: URL) -> NSImage? {
        guard folder.isFolder else {
            let warning = NSImage(systemSymbolName: "exclamationmark.triangle.fill", accessibilityDescription: nil)
            return warning?.withSymbolConfiguration(.init(paletteColors: [.white, .systemOrange]))
        }
        let icon = NSWorkspace.shared.icon(forFile: folder.path)
        icon.size = NSSize(width: 16, height: 16)
        return icon
    }

    private func destinationChosen() {
        let index = destination.indexOfSelectedItem
        if index == 0 {
            setDestination(nil)
        } else if index == destination.numberOfItems - 1 {
            chooseFolder()
        }
    }

    private func setDestination(_ folder: URL?) {
        workspace.preferences.destination = folder
        // A complaint about the folder of before is no longer true.
        workspace.forgetFailure()
    }

    private func chooseFolder() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.canCreateDirectories = true
        panel.prompt = text("app.destination.use")
        panel.directoryURL = workspace.preferences.destination ?? workspace.files.first?.url.deletingLastPathComponent()
        guard let window = view.window else { return }
        panel.beginSheetModal(for: window) { [weak self] answer in
            guard let self else { return }
            if answer == .OK, let folder = panel.url { self.setDestination(folder) } else { self.showDestinations() }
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
