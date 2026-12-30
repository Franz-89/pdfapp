import AppKit
import PdfappCore

/// What came out of the job, and what to do with it.
@MainActor
final class SummaryController: PanelPageController {
    private let summary: JobSummary
    private var reveal: NSButton?

    override var firstFocus: NSView? { reveal }

    override init(workspace: Workspace) {
        summary = workspace.desk.summary()!
        super.init(workspace: workspace)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override func loadView() {
        super.loadView()
        let header = NSStackView.vertical([backButton(summary.tool.name)], spacing: 4)
        header.setCustomSpacing(12, after: header.arrangedSubviews[0])
        let title = Label(summary.title, font: .systemFont(ofSize: 20, weight: .semibold))
        title.setAccessibilityRole(.init(rawValue: "AXHeading"))
        header.addFullWidth(title)
        header.addFullWidth(Label(summary.detail, color: .secondaryLabelColor))
        if let place = place() {
            header.setCustomSpacing(12, after: header.arrangedSubviews[header.arrangedSubviews.count - 1])
            header.addFullWidth(place)
        }
        body.addFullWidth(header)

        if let saving = summary.saving { body.addFullWidth(SavingView(saving)) }
        showProblems()
        for note in summary.notes {
            body.addFullWidth(
                NoteView(symbol: "info.circle", color: .secondaryLabelColor, title: note.files, message: note.message))
        }
        body.arrangedSubviews.dropFirst().dropLast().forEach { body.setCustomSpacing(8, after: $0) }

        if !summary.created.isEmpty { showActions() }
        announce("\(summary.title). \(summary.detail)")
    }

    /// Where the results are.
    private func place() -> NSView? {
        let folders = summary.folders.map { URL(fileURLWithPath: $0, isDirectory: true) }
        guard let first = folders.first else { return nil }
        let icon = NSImageView(image: NSWorkspace.shared.icon(forFile: first.path))
        icon.setAccessibilityElement(false)
        icon.widthAnchor.constraint(equalToConstant: 16).isActive = true
        icon.heightAnchor.constraint(equalToConstant: 16).isActive = true
        let label = Label(
            folders.count == 1
                ? text("app.result.folder", FileManager.default.displayName(atPath: first.path))
                : text("app.result.folders", folders.count.formatted()), lines: 2)
        let line = NSStackView(views: [icon, label])
        line.alignment = .centerY
        line.spacing = 7
        line.toolTip = folders.prefix(20).map(\.path).joined(separator: "\n")
        return line
    }

    private func showProblems() {
        for problem in summary.problems {
            body.addFullWidth(
                NoteView(
                    symbol: "exclamationmark.triangle.fill", color: .systemOrange, title: problem.file,
                    message: problem.message))
        }
        if let more = summary.moreProblems {
            body.addFullWidth(Label(more, font: .caption, color: .secondaryLabelColor))
        }
    }

    private func showActions() {
        let created = summary.created.map { URL(fileURLWithPath: $0) }
        let reveal = largeButton(text("app.menu.reveal")) {
            NSWorkspace.shared.activateFileViewerSelecting(created)
        }
        reveal.keyEquivalent = "\r"
        self.reveal = reveal
        footer.addFullWidth(reveal)
        if created.count == 1 {
            footer.addFullWidth(largeButton(text("app.menu.open")) { NSWorkspace.shared.open(created[0]) })
        }
        footer.addFullWidth(
            largeButton(text("app.action.continue")) { [workspace] in workspace.act { $0.continueWithResults() } })
        footer.spacing = 8
    }
}

/// How much smaller the files have become.
private final class SavingView: NSView {
    init(_ saving: JobSaving) {
        super.init(frame: .zero)
        let percent = Label(
            saving.percent, font: .monospacedDigitSystemFont(ofSize: 44, weight: .light), lines: 1)
        percent.setAccessibilityLabel(saving.spoken)
        let bar = SavingBar(fraction: 1 - saving.fraction)
        bar.heightAnchor.constraint(equalToConstant: 8).isActive = true
        let sizes = Label(saving.sizes, color: .secondaryLabelColor, lines: 1)
        let column = NSStackView.vertical([], spacing: 8)
        column.addFullWidth(percent)
        column.addFullWidth(bar)
        column.addFullWidth(sizes)
        column.setCustomSpacing(6, after: percent)
        column.fill(self, insets: NSEdgeInsets(top: 0, left: 0, bottom: 6, right: 0))
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }
}

/// The new size as a part of the old one.
private final class SavingBar: NSView {
    private let fraction: Double
    private let part = CALayer()

    init(fraction: Double) {
        self.fraction = fraction
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = 4
        part.cornerRadius = 4
        layer?.addSublayer(part)
        setAccessibilityElement(false)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var wantsUpdateLayer: Bool { true }

    override func updateLayer() {
        layer?.backgroundColor = NSColor.tertiarySystemFill.cgColor
        part.backgroundColor = NSColor.controlAccentColor.cgColor
    }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        part.frame = CGRect(x: 0, y: 0, width: max(8, bounds.width * fraction), height: bounds.height)
        CATransaction.commit()
    }
}
