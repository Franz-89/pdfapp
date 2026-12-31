import AppKit
import PdfappCore

/// The left side of the window while the pages of a document are edited: the pages in small, the pages in large, the
/// number of the page and the zoom below them, and above them what came of saving.
@MainActor
final class EditorController: NSViewController {
    private let workspace: Workspace
    private let drop: DropHandler
    let canvas: CanvasView
    let scroll: CanvasScrollView
    let thumbnails: ThumbnailsController
    private let strip: ResultStrip
    private let toast = ToastView(seconds: 6)
    private let bar: EditorBar
    private var thumbnailsWidth: NSLayoutConstraint!

    /// Less room than this is all for the large pages.
    private static let narrow: CGFloat = 520

    init(workspace: Workspace, drop: DropHandler) {
        self.workspace = workspace
        self.drop = drop
        canvas = CanvasView(workspace)
        scroll = CanvasScrollView(canvas)
        thumbnails = ThumbnailsController(workspace: workspace, painter: canvas.painter)
        strip = ResultStrip(workspace)
        bar = EditorBar(workspace)
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override func loadView() {
        let root = DropView(handler: drop)
        root.isHighlightShown = true
        root.color = .desk
        view = root
        addChild(thumbnails)
        for part in [strip, thumbnails.view, scroll, bar, toast] as [NSView] {
            part.translatesAutoresizingMaskIntoConstraints = false
            root.addSubview(part)
        }
        let safe = root.safeAreaLayoutGuide
        thumbnailsWidth = thumbnails.view.widthAnchor.constraint(equalToConstant: ThumbnailsController.width)
        NSLayoutConstraint.activate([
            strip.topAnchor.constraint(equalTo: safe.topAnchor),
            strip.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            strip.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            thumbnails.view.topAnchor.constraint(equalTo: strip.bottomAnchor),
            thumbnails.view.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            thumbnails.view.bottomAnchor.constraint(equalTo: bar.topAnchor),
            thumbnailsWidth,
            scroll.topAnchor.constraint(equalTo: strip.bottomAnchor),
            scroll.leadingAnchor.constraint(equalTo: thumbnails.view.trailingAnchor),
            scroll.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            scroll.bottomAnchor.constraint(equalTo: bar.topAnchor),
            bar.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            bar.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            bar.bottomAnchor.constraint(equalTo: root.bottomAnchor),
            bar.heightAnchor.constraint(equalToConstant: EditorBar.height),
            toast.centerXAnchor.constraint(equalTo: scroll.centerXAnchor),
            toast.bottomAnchor.constraint(equalTo: scroll.bottomAnchor, constant: -16),
            toast.widthAnchor.constraint(lessThanOrEqualTo: scroll.widthAnchor, constant: -32),
        ])
        workspace.onTold = { [weak self] in self?.canvas.finishInputMethod() }
        thumbnails.onEscape = { [weak self] in self?.focus() }
        strip.onDone = { [weak self] in self?.focusAfterPointer() }
        thumbnails.onDone = { [weak self] in self?.focusAfterPointer() }
        bar.onDone = { [weak self] in self?.focusAfterPointer() }
        bar.onTyped = { [weak self] in self?.focus() }
        workspace.observe { [weak self] in self?.update($0) }
        refresh()
    }

    override func viewDidLayout() {
        super.viewDidLayout()
        let isNarrow = view.bounds.width < Self.narrow
        if thumbnails.view.isHidden != isNarrow {
            thumbnails.view.isHidden = isNarrow
            thumbnailsWidth.constant = isNarrow ? 0 : ThumbnailsController.width
        }
    }

    override func viewWillAppear() {
        super.viewWillAppear()
        refresh()
    }

    /// The keys go to the pages.
    func focus() { view.window?.makeFirstResponder(canvas) }

    /// After something was done around the pages. One rule for all: what was done with the pointer gives the keyboard
    /// back to the pages, and what was done with the keyboard leaves it where it is, for the next press.
    func focusAfterPointer() {
        switch NSApp.currentEvent?.type {
        case .keyDown, .keyUp: focusIfNobody()
        default: focus()
        }
    }

    /// A control that goes away, such as a button for something that is no longer selected, leaves the keyboard to
    /// nobody: it goes to the pages.
    func focusIfNobody() {
        guard let window = view.window, window.attachedSheet == nil else { return }
        let isLost = window.firstResponder === window || (window.firstResponder as? NSView)?.isHiddenOrHasHiddenAncestor == true
        if isLost { focus() }
    }

    override func viewDidDisappear() {
        super.viewDidDisappear()
        canvas.leave()
        thumbnails.clear()
    }

    private func update(_ change: Workspace.Change) {
        if !change.isDisjoint(with: [.files, .details]) { thumbnails.isOld = true }
        guard workspace.isEditing, view.window != nil else { return }
        if !change.isDisjoint(with: [.stage, .progress, .editor]) { strip.refresh() }
        if change.contains(.editor) {
            canvas.refresh()
            // While something is dragged only the pages follow the hand.
            if !workspace.canvas.isDragging() { followFrame() }
        }
        if change.contains(.previews) { thumbnails.showDrawn() }
        if !change.isDisjoint(with: [.stage, .progress]) { focusIfNobody() }
    }

    private func refresh() {
        guard workspace.isEditing else { return }
        thumbnails.isOld = true
        strip.refresh()
        canvas.tellScreen()
        canvas.refresh()
        followFrame()
    }

    private func followFrame() {
        bar.refresh()
        let isWriting = canvas.writtenNow != nil
        thumbnails.refresh(current: Int(canvas.frameShown?.currentPage ?? 0), added: !isWriting)
        later?.cancel()
        later = nil
        if isWriting {
            let refresh = DispatchWorkItem { [weak self] in
                guard let self, self.workspace.isEditing else { return }
                self.thumbnails.refresh(current: Int(self.canvas.frameShown?.currentPage ?? 0))
            }
            later = refresh
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.5, execute: refresh)
        }
        canvas.sayFocus()
    }

    /// The small pictures, when the person stops writing.
    private var later: DispatchWorkItem?

    /// A passing message.
    func tell(_ message: String) {
        toast.show(message)
        announce(message)
    }
}

/// Below the pages: which one is in sight, and how large it is.
@MainActor
final class EditorBar: NSView, NSMenuDelegate, NSTextFieldDelegate {
    static let height: CGFloat = 34

    private let workspace: Workspace
    private let page = NSButton()
    private let typed = NSTextField()
    private let zoom = NSPopUpButton(frame: .zero, pullsDown: true)
    private let smaller = NSButton()
    private let larger = NSButton()
    /// The person has finished here, with a button or by typing.
    var onDone: (() -> Void)?
    var onTyped: (() -> Void)?

    init(_ workspace: Workspace) {
        self.workspace = workspace
        super.init(frame: .zero)
        wantsLayer = true
        page.isBordered = false
        page.font = .monospacedDigitSystemFont(ofSize: 12, weight: .regular)
        page.contentTintColor = .secondaryLabelColor
        page.onAction { [weak self] in self?.askPage() }
        typed.isHidden = true
        typed.alignment = .center
        typed.font = .monospacedDigitSystemFont(ofSize: 12, weight: .regular)
        typed.bezelStyle = .roundedBezel
        typed.controlSize = .small
        typed.delegate = self
        zoom.isBordered = false
        zoom.font = .monospacedDigitSystemFont(ofSize: 12, weight: .regular)
        zoom.menu?.delegate = self
        zoom.menu?.autoenablesItems = false
        (zoom.cell as? NSPopUpButtonCell)?.arrowPosition = .arrowAtBottom
        for (button, command, symbol) in [(smaller, EditorCommand.zoomOut, "minus"), (larger, .zoomIn, "plus")] {
            button.isBordered = false
            button.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)?
                .withSymbolConfiguration(.init(pointSize: 12, weight: .medium))
            button.contentTintColor = .secondaryLabelColor
            button.onAction { [weak self] in
                self?.workspace.edit { _ = $0.run(command: command) }
                self?.onDone?()
            }
        }
        let zooms = NSStackView(views: [smaller, zoom, larger])
        zooms.spacing = 6
        for part in [page, typed, zooms] as [NSView] {
            part.translatesAutoresizingMaskIntoConstraints = false
            addSubview(part)
            part.centerYAnchor.constraint(equalTo: centerYAnchor).isActive = true
        }
        NSLayoutConstraint.activate([
            page.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 16),
            typed.leadingAnchor.constraint(equalTo: page.leadingAnchor),
            typed.widthAnchor.constraint(equalToConstant: 64),
            zooms.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -16),
            smaller.widthAnchor.constraint(equalToConstant: 22),
            smaller.heightAnchor.constraint(equalToConstant: 22),
            larger.widthAnchor.constraint(equalToConstant: 22),
            larger.heightAnchor.constraint(equalToConstant: 22),
        ])
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var wantsUpdateLayer: Bool { true }
    override func updateLayer() { layer?.backgroundColor = NSColor.desk.cgColor }

    override func layout() {
        super.layout()
        if line.superlayer == nil { layer?.addSublayer(line) }
        effectiveAppearance.performAsCurrentDrawingAppearance { line.backgroundColor = NSColor.separatorColor.cgColor }
        line.frame = CGRect(x: 0, y: bounds.height - 1, width: bounds.width, height: 1)
    }

    private let line = CALayer()

    func refresh() {
        let canvas = workspace.canvas!
        let words = canvas.pageWords()
        if page.title != words { page.title = words }
        for (button, command) in [(smaller, EditorCommand.zoomOut), (larger, .zoomIn)] {
            guard let item = canvas.item(command: command) else { continue }
            button.isEnabled = item.isEnabled
            button.toolTip = [item.label, item.shortcut?.words].compactMap { $0 }.joined(separator: "  ")
            button.setAccessibilityLabel(item.label)
        }
        let size = canvas.zoomWords()
        if zoom.numberOfItems == 0 { zoom.addItem(withTitle: size) }
        if zoom.item(at: 0)?.title != size { zoom.item(at: 0)?.title = size }
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        while menu.numberOfItems > 1 { menu.removeItem(at: 1) }
        for entry in workspace.canvas.zoomMenu() {
            menu.addItem(.of(entry, target: self, action: #selector(run)))
        }
    }

    @objc private func run(_ sender: NSMenuItem) {
        guard let command = sender.representedObject as? EditorCommand else { return }
        workspace.edit { _ = $0.run(command: command) }
        onDone?()
    }

    // MARK: The number of a page

    private func askPage() {
        page.isHidden = true
        typed.isHidden = false
        typed.setAccessibilityLabel(page.title)
        typed.stringValue = ""
        typed.placeholderString = "\(workspace.canvas.pageCount())"
        window?.makeFirstResponder(typed)
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy command: Selector) -> Bool {
        switch command {
        case #selector(NSResponder.insertNewline(_:)):
            guard workspace.edit({ $0.goToTyped(typed: typed.stringValue) }) else {
                textView.selectAll(nil)
                return true
            }
        case #selector(NSResponder.cancelOperation(_:)): break
        default: return false
        }
        onTyped?()
        return true
    }

    func controlTextDidEndEditing(_ notification: Notification) {
        typed.isHidden = true
        page.isHidden = false
    }
}
