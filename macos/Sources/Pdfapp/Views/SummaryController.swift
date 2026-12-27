import AppKit
import PdfappCore

/// What came out of the job, and what to do with it.
@MainActor
final class SummaryController: PanelPageController {
    private let summary: Summary
    private var reveal: NSButton?

    override var firstFocus: NSView? { reveal }

    override init(workspace: Workspace) {
        summary = workspace.summary!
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

        if let saving = summary.saving { body.addFullWidth(SavingView(summary, saving: saving)) }
        if !summary.isNotReady { showProblems() }
        for note in summary.notes {
            let title = note.files > 1 ? counted("app.files", note.files) : nil
            body.addFullWidth(
                NoteView(symbol: "info.circle", color: .secondaryLabelColor, title: title, message: note.message))
        }
        body.arrangedSubviews.dropFirst().dropLast().forEach { body.setCustomSpacing(8, after: $0) }

        if !summary.created.isEmpty { showActions() }
        announce("\(summary.title). \(summary.detail)")
    }

    /// Where the results are.
    private func place() -> NSView? {
        let folders = summary.folders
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
        // Ten are enough to understand: the others are marked on the desk.
        for problem in summary.problems.prefix(10) {
            body.addFullWidth(
                NoteView(
                    symbol: "exclamationmark.triangle.fill", color: .systemOrange, title: problem.file,
                    message: problem.message))
        }
        let others = summary.problems.count - 10
        if others > 0 {
            body.addFullWidth(
                Label(counted("app.result.more-problems", others), font: .caption, color: .secondaryLabelColor))
        }
    }

    private func showActions() {
        let created = summary.created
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
            largeButton(text("app.action.continue")) { [workspace] in workspace.continueWithResults() })
        footer.spacing = 8
    }
}

/// How much smaller the files have become.
private final class SavingView: NSView {
    init(_ summary: Summary, saving: Double) {
        super.init(frame: .zero)
        let percent = Label(
            "−" + saving.formatted(.percent.precision(.fractionLength(0))),
            font: .monospacedDigitSystemFont(ofSize: 44, weight: .light), lines: 1)
        percent.setAccessibilityLabel(
            text("app.result.smaller", saving.formatted(.percent.precision(.fractionLength(0)))))
        let bar = SavingBar(fraction: 1 - saving)
        bar.heightAnchor.constraint(equalToConstant: 8).isActive = true
        let sizes = Label(
            text("app.result.sizes", fileSize(summary.bytesBefore), fileSize(summary.bytesAfter)),
            color: .secondaryLabelColor, lines: 1)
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
