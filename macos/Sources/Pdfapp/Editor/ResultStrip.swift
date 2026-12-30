import AppKit
import PdfappCore

/// Above the pages: how the saving goes, where the new file is, or that the document has changed on the disk.
@MainActor
final class ResultStrip: NSView {
    private enum Content: Equatable {
        case nothing
        case running
        case result(JobSummary)
        case outdated(String)
    }

    private let workspace: Workspace
    private let column = NSStackView.vertical([], spacing: 4)
    private let line = CALayer()
    private var shown = Content.nothing
    private var waiting: DispatchWorkItem?
    private weak var bar: NSProgressIndicator?
    private weak var stop: NSButton?
    private var empty: NSLayoutConstraint!

    init(_ workspace: Workspace) {
        self.workspace = workspace
        super.init(frame: .zero)
        wantsLayer = true
        layer?.addSublayer(line)
        empty = heightAnchor.constraint(equalToConstant: 0)
        empty.isActive = true
        isHidden = true
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var wantsUpdateLayer: Bool { true }

    override func updateLayer() {
        layer?.backgroundColor = NSColor.panel.cgColor
        line.backgroundColor = NSColor.separatorColor.cgColor
    }

    override func layout() {
        super.layout()
        line.frame = CGRect(x: 0, y: 0, width: bounds.width, height: 1)
    }

    func refresh() {
        let content = content()
        if content == .running, shown == .running {
            bar?.doubleValue = workspace.desk.progress()
            stop?.isEnabled = !workspace.desk.isStopping()
        }
        guard content != shown else { return }
        waiting?.cancel()
        shown = content
        // Most files are saved before anyone could read it.
        guard content == .running else { return show() }
        let work = DispatchWorkItem { [weak self] in self?.show() }
        waiting = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.25, execute: work)
    }

    private func content() -> Content {
        if let text = workspace.canvas.outdatedText() { return .outdated(text) }
        switch workspace.desk.stage() {
        case .running: return .running
        case .results: return workspace.desk.summary().map(Content.result) ?? .nothing
        case .tools, .options: return .nothing
        }
    }

    private func show() {
        subviews.forEach { $0.removeFromSuperview() }
        column.arrangedSubviews.forEach { $0.removeFromSuperview() }
        isHidden = shown == .nothing
        empty.isActive = isHidden
        guard !isHidden else { return }
        let row = NSStackView()
        row.spacing = 10
        row.alignment = .centerY
        // What says something takes the room, and the buttons stay at the end.
        row.distribution = .fill
        switch shown {
        case .nothing: return
        case .running: showProgress(row)
        case .outdated(let text): showOutdated(text, row)
        case .result(let summary): showResult(summary, row)
        }
        row.fill(self, insets: NSEdgeInsets(top: 9, left: 16, bottom: 10, right: 10))
        window?.recalculateKeyViewLoop()
    }

    private func button(_ title: String, _ run: @escaping () -> Void) -> NSButton {
        let button = NSButton(title: title, target: nil, action: nil)
        button.bezelStyle = .push
        button.controlSize = .small
        button.setContentCompressionResistancePriority(.required, for: .horizontal)
        button.setContentHuggingPriority(.required, for: .horizontal)
        button.onAction(run)
        return button
    }

    private func showProgress(_ row: NSStackView) {
        let bar = NSProgressIndicator()
        bar.isIndeterminate = false
        bar.maxValue = 1
        bar.doubleValue = workspace.desk.progress()
        bar.controlSize = .small
        bar.setAccessibilityLabel(workspace.desk.tool()?.name)
        let stop = button(text("app.action.stop")) { [workspace] in workspace.act { $0.stop() } }
        [bar, stop].forEach(row.addArrangedSubview)
        self.bar = bar
        self.stop = stop
    }

    private func showOutdated(_ message: String, _ row: NSStackView) {
        row.addArrangedSubview(symbolView("exclamationmark.triangle.fill", size: 14, color: .systemOrange))
        row.addArrangedSubview(Label(message, font: .systemFont(ofSize: 12)))
        row.addArrangedSubview(button(text("app.editor.outdated.accept")) { [workspace] in workspace.act { $0.acceptNewDocument() } })
    }

    private func showResult(_ summary: JobSummary, _ row: NSStackView) {
        let isGood = !summary.created.isEmpty
        row.addArrangedSubview(
            isGood
                ? symbolView("checkmark.circle.fill", size: 16, color: .controlAccentColor)
                : symbolView("exclamationmark.triangle.fill", size: 14, color: .systemOrange))
        let title = Label(summary.title, font: .systemFont(ofSize: 13, weight: .semibold), lines: 1)
        column.addFullWidth(title)
        let files = summary.created.map { FileManager.default.displayName(atPath: $0) }
        var lines = files.isEmpty ? [summary.detail] : files
        lines += summary.problems.map(\.message) + [summary.moreProblems].compactMap { $0 }
        lines += summary.notes.map(\.message)
        for line in lines { column.addFullWidth(Label(line, font: .systemFont(ofSize: 12), color: .secondaryLabelColor, lines: 3)) }
        column.toolTip = summary.created.first
        column.setHuggingPriority(.init(1), for: .horizontal)
        column.setClippingResistancePriority(.defaultLow, for: .horizontal)
        row.addArrangedSubview(column)
        if isGood {
            let created = summary.created.map { URL(fileURLWithPath: $0) }
            row.addArrangedSubview(button(text("app.menu.reveal")) { NSWorkspace.shared.activateFileViewerSelecting(created) })
            row.addArrangedSubview(button(text("app.menu.open")) { created.forEach { NSWorkspace.shared.open($0) } })
            row.addArrangedSubview(button(text("app.action.continue")) { [workspace] in workspace.act { $0.continueWithResults() } })
        }
        let close = NSButton()
        close.isBordered = false
        close.image = NSImage(systemSymbolName: "xmark", accessibilityDescription: text("app.menu.close"))?
            .withSymbolConfiguration(.init(pointSize: 11, weight: .semibold))
        close.contentTintColor = .secondaryLabelColor
        close.toolTip = text("app.menu.close")
        close.setAccessibilityLabel(text("app.menu.close"))
        close.widthAnchor.constraint(equalToConstant: 24).isActive = true
        close.heightAnchor.constraint(equalToConstant: 24).isActive = true
        close.onAction { [workspace] in workspace.act { $0.goBack() } }
        row.addArrangedSubview(close)
        announce(([summary.title] + lines).joined(separator: ". "))
    }
}
