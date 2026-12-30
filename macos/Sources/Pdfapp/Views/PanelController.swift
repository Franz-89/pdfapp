import AppKit
import PdfappCore

/// The right side of the window: what to do with the documents. It goes from the list of the tools to the
/// options of one, to the progress, to the results.
@MainActor
final class PanelController: NSViewController {
    static let width: CGFloat = 316
    static let margin: CGFloat = 20

    private let workspace: Workspace
    private let drop: DropHandler
    private let tools: ToolListController
    private let grid: PageGridController
    private var current: NSViewController?
    private var shown: Stage?
    private var waiting: DispatchWorkItem?
    /// What the panel of the editor asks for.
    var onEditor: ((EditorPanelController) -> Void)?

    init(workspace: Workspace, drop: DropHandler, grid: PageGridController) {
        self.workspace = workspace
        self.grid = grid
        self.drop = drop
        tools = ToolListController(workspace: workspace)
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override func loadView() {
        let root = DropView(handler: drop)
        root.color = .panel
        view = root
        view.widthAnchor.constraint(greaterThanOrEqualToConstant: Self.width).isActive = true
        workspace.observe { [weak self] change in
            guard let self else { return }
            if change.contains(.stage) || self.workspace.isEditing != (self.current is EditorPanelController) { self.showStage() }
        }
        showStage()
    }

    private func showStage() {
        waiting?.cancel()
        let stage = workspace.desk.stage()
        // The same beside a file being saved and beside the new one: those are told above the pages.
        if workspace.isEditing {
            guard !(current is EditorPanelController) else { return }
            let panel = EditorPanelController(workspace: workspace)
            onEditor?(panel)
            shown = .options
            return replace(with: panel, isForward: true)
        }
        if current is EditorPanelController {
            shown = .results
            ColorPicker.shared.close()
        }
        guard stage == .running else { return show(stage) }
        // Most jobs end before anyone could read a progress bar: it appears only for the others.
        let work = DispatchWorkItem { [weak self] in
            guard let self, self.workspace.desk.stage() == .running else { return }
            self.show(.running)
        }
        waiting = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.25, execute: work)
    }

    private func show(_ stage: Stage) {
        // Choosing another tool replaces the options of the previous one, but a job that could not start
        // leaves the same options where they were.
        if stage == shown, stage != .options { return }
        if stage == .options, let page = current as? OptionsController, page.tool == workspace.desk.tool() { return }
        let order: [Stage] = [.tools, .options, .running, .results]
        let from = shown.flatMap { order.firstIndex(of: $0) }
        let to = order.firstIndex(of: stage)!
        shown = stage

        let next: NSViewController
        switch stage {
        case .tools: next = tools
        case .options:
            next = OptionsController(workspace: workspace, grid: grid)
        case .running: next = ProgressController(workspace: workspace)
        case .results: next = SummaryController(workspace: workspace)
        }
        replace(with: next, isForward: from.map { to >= $0 })
    }

    private func replace(with next: NSViewController, isForward: Bool?) {
        let previous = current
        guard previous !== next else { return }
        current = next
        addChild(next)
        next.view.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(next.view)
        let guide = view.safeAreaLayoutGuide
        let leading = next.view.leadingAnchor.constraint(equalTo: guide.leadingAnchor)
        NSLayoutConstraint.activate([
            leading, next.view.widthAnchor.constraint(equalTo: guide.widthAnchor),
            next.view.topAnchor.constraint(equalTo: guide.topAnchor),
            next.view.bottomAnchor.constraint(equalTo: guide.bottomAnchor),
        ])

        let window = view.window
        let hadFocus = previous.map { contains(window?.firstResponder, in: $0.view) } ?? false
        func finish() {
            previous?.view.removeFromSuperview()
            previous?.removeFromParent()
        }
        // The one leaving must not be reached with the keyboard or by VoiceOver meanwhile.
        if let isForward, window != nil, !Motion.isReduced, let previous {
            view.layoutSubtreeIfNeeded()
            let distance: CGFloat = isForward ? 28 : -28
            leading.constant = distance
            next.view.alphaValue = 0
            view.layoutSubtreeIfNeeded()
            previous.view.removeFromSuperview()
            previous.removeFromParent()
            previous.view.alphaValue = 1
            Motion.animate(0.18) {
                leading.animator().constant = 0
                next.view.animator().alphaValue = 1
            }
        } else {
            next.view.alphaValue = 1
            finish()
        }

        if hadFocus || window?.firstResponder === window, let focus = (next as? PanelPage)?.firstFocus {
            // Without the keyboard navigation of the system, a ring around a button would only be noise.
            window?.makeFirstResponder(focus.canBecomeKeyView ? focus : nil)
        }
    }

    private func contains(_ responder: NSResponder?, in view: NSView) -> Bool {
        var next = responder as? NSView
        // A field being edited is represented by the shared editor of the window.
        if let editor = next as? NSTextView, editor.isFieldEditor { next = editor.delegate as? NSView }
        return next?.isDescendant(of: view) ?? false
    }

    var firstFocus: NSView? { tools.firstFocus }

    /// See `EditorPanelController.confirmTyped`.
    func confirmTyped() { (current as? EditorPanelController)?.confirmTyped() }

    /// Moves from the search field to the list.
    func focusTools() { tools.focus() }

    func chooseFirstTool() { tools.chooseFirst() }

    #if DEBUG
        func rehearseOptions() { (current as? OptionsController)?.rebuild() }
    #endif
}

/// A page of the panel.
@MainActor
protocol PanelPage: NSViewController {
    var firstFocus: NSView? { get }
}

/// The parts the pages of the panel share: a header that goes back, a body that scrolls, a footer that stays.
@MainActor
class PanelPageController: NSViewController, PanelPage {
    let workspace: Workspace
    let body = NSStackView.vertical([], spacing: 18)
    let footer = NSStackView.vertical([], spacing: 12)

    var firstFocus: NSView? { nil }

    init(workspace: Workspace) {
        self.workspace = workspace
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override func loadView() {
        view = NSView()
        let margin = PanelController.margin
        let content = FlippedView()
        body.fill(content, insets: NSEdgeInsets(top: 8, left: margin, bottom: 16, right: margin))

        let scroll = NSScrollView()
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.automaticallyAdjustsContentInsets = false
        scroll.documentView = content
        content.translatesAutoresizingMaskIntoConstraints = false
        for part in [scroll, footer] {
            part.translatesAutoresizingMaskIntoConstraints = false
            view.addSubview(part)
        }
        NSLayoutConstraint.activate([
            scroll.topAnchor.constraint(equalTo: view.topAnchor),
            scroll.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            scroll.bottomAnchor.constraint(equalTo: footer.topAnchor, constant: -12),
            content.widthAnchor.constraint(equalTo: scroll.contentView.widthAnchor),
            content.topAnchor.constraint(equalTo: scroll.contentView.topAnchor),
            footer.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: margin),
            footer.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -margin),
            footer.bottomAnchor.constraint(equalTo: view.bottomAnchor, constant: -margin),
        ])
    }

    /// "‹ Tools", small, above the title.
    func backButton(_ title: String) -> NSButton {
        let button = NSButton(title: title, target: nil, action: nil)
        button.image = NSImage(systemSymbolName: "chevron.left", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: 11, weight: .semibold))
        button.imagePosition = .imageLeading
        button.isBordered = false
        button.contentTintColor = .controlAccentColor
        button.font = .systemFont(ofSize: NSFont.systemFontSize)
        button.onAction { [workspace] in workspace.act { $0.goBack() } }
        return button
    }

    func largeButton(_ title: String, _ run: @escaping () -> Void) -> NSButton {
        let button = NSButton(title: title, target: nil, action: nil)
        button.bezelStyle = .push
        button.controlSize = .large
        button.lineBreakMode = .byTruncatingTail
        button.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        button.onAction(run)
        return button
    }
}

/// While the job runs.
final class ProgressController: PanelPageController {
    private let bar = NSProgressIndicator()
    private let percent = Label("", font: .monospacedDigitSystemFont(ofSize: 34, weight: .light), lines: 1)
    private var stop: NSButton!

    override var firstFocus: NSView? { stop }

    override func loadView() {
        super.loadView()
        body.edgeInsets.top = 22
        body.spacing = 10
        let tool = workspace.desk.tool()?.name ?? ""
        body.addFullWidth(Label(tool, font: .systemFont(ofSize: 20, weight: .semibold)))
        body.addFullWidth(percent)
        bar.isIndeterminate = false
        bar.minValue = 0
        bar.maxValue = 1
        bar.setAccessibilityLabel(tool)
        body.addFullWidth(bar)
        body.addFullWidth(
            Label(text("app.progress.originals"), font: .caption, color: .secondaryLabelColor))

        stop = largeButton(text("app.action.stop")) { [workspace] in workspace.act { $0.stop() } }
        stop.keyEquivalent = "\u{1b}"
        footer.addFullWidth(stop)
        workspace.observe { [weak self] in if $0.contains(.progress) { self?.refresh() } }
        refresh()
    }

    private func refresh() {
        let (progress, isStopping) = (workspace.desk.progress(), workspace.desk.isStopping())
        bar.doubleValue = progress
        percent.stringValue = progressInWords(progress: progress)
        stop.isEnabled = !isStopping
        if isStopping { stop.title = text("app.progress.stopping") }
    }
}
