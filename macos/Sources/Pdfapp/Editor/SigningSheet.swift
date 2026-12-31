import AppKit
import PdfappCore
import UniformTypeIdentifiers

/// The sheet of paper where a person signs, with the mouse, the touchpad or a pen.
@MainActor
final class SigningSheet: NSViewController {
    private let workspace: Workspace
    private let words: SigningWords
    let pad: SigningPad
    private let remember: NSButton
    private let undoButton = NSButton()
    private let clearButton = NSButton()
    private let sign = NSButton()
    private let onEnd: () -> Void
    private var sheet: NSWindow?

    private init(_ workspace: Workspace, _ words: SigningWords, onEnd: @escaping () -> Void) {
        self.workspace = workspace
        self.words = words
        self.onEnd = onEnd
        pad = SigningPad(hint: words.drawHere, painter: Painter(workspace.canvas))
        remember = NSButton(checkboxWithTitle: words.remember, target: nil, action: nil)
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    @discardableResult
    static func show(_ workspace: Workspace, over window: NSWindow, onEnd: @escaping () -> Void) -> SigningSheet? {
        guard window.attachedSheet == nil, let words = workspace.canvas.signingWords() else { return nil }
        let controller = SigningSheet(workspace, words, onEnd: onEnd)
        let sheet = NSWindow(contentViewController: controller)
        sheet.styleMask = [.titled]
        // Nobody sees it on a sheet, and a screen reader says it.
        sheet.title = words.title
        sheet.isReleasedWhenClosed = false
        sheet.initialFirstResponder = controller.pad
        // Otherwise the system refuses ⌘Q with a beep. What would be lost is asked about.
        sheet.preventsApplicationTerminationWhenModal = false
        controller.sheet = sheet
        window.beginSheet(sheet)
        return controller
    }

    /// Makes room for a question about the document, with what has been drawn still on the paper.
    func step(aside: Bool, over window: NSWindow) {
        guard let sheet else { return }
        if aside {
            // The picture was being chosen.
            if let picker = sheet.attachedSheet { sheet.endSheet(picker, returnCode: .cancel) }
            window.endSheet(sheet)
        } else if sheet.sheetParent == nil {
            // After another one, if there is one: the system keeps the order.
            window.beginSheet(sheet)
        }
    }

    func isOn(_ window: NSWindow) -> Bool { sheet != nil && window.attachedSheet === sheet }

    override func loadView() {
        let title = Label(words.title, font: .systemFont(ofSize: 15, weight: .semibold), lines: 1)
        title.setAccessibilityRole(.init(rawValue: "AXHeading"))
        for (button, words, run) in [
            (undoButton, words.undo, { [weak self] in self?.pad.undoLine() }), (clearButton, words.clear, { [weak self] in self?.pad.clear() }),
            (sign, words.sign, { [weak self] in self?.finish() }),
        ] as [(NSButton, String, () -> Void)] {
            button.title = words
            button.bezelStyle = .push
            button.onAction(run)
        }
        // In some languages the words are those of the button that closes the sheet.
        undoButton.image = NSImage(systemSymbolName: "arrow.uturn.backward", accessibilityDescription: words.undo)
        undoButton.imagePosition = .imageOnly
        undoButton.toolTip = "\(words.undo)  ⌘Z"
        undoButton.setAccessibilityLabel(words.undo)
        undoButton.keyEquivalent = "z"
        undoButton.keyEquivalentModifierMask = .command
        sign.keyEquivalent = "\r"
        let image = NSButton(title: words.useImage, target: nil, action: nil)
        image.bezelStyle = .push
        image.onAction { [weak self] in self?.chooseImage() }
        let cancel = NSButton(title: words.cancel, target: nil, action: nil)
        cancel.bezelStyle = .push
        cancel.keyEquivalent = "\u{1b}"
        cancel.onAction { [weak self] in self?.close() }

        let kept = Label(words.kept, font: .caption, color: .secondaryLabelColor)
        let note = Label(words.note, color: .secondaryLabelColor)
        // The height of the sheet is decided before the labels know how wide they are, and must have room for every line.
        for label in [kept, note] {
            label.followsWidth = false
            label.preferredMaxLayoutWidth = SigningPad.size.width
        }
        let keeping = NSStackView.vertical([remember], spacing: 3)
        keeping.addFullWidth(kept)
        let lines = NSStackView(views: [undoButton, clearButton, NSView(), image])
        let ends = NSStackView(views: [NSView(), cancel, sign])
        for line in [lines, ends] { line.spacing = 8 }
        let column = NSStackView.vertical([], spacing: 12)
        for part in [title, pad, lines, note, keeping, ends] as [NSView] {
            column.addFullWidth(part)
        }
        column.setCustomSpacing(8, after: pad)
        column.setCustomSpacing(18, after: lines)
        column.setCustomSpacing(18, after: keeping)
        NSLayoutConstraint.activate([
            pad.widthAnchor.constraint(equalToConstant: SigningPad.size.width),
            pad.heightAnchor.constraint(equalToConstant: SigningPad.size.height),
        ])
        view = NSView()
        column.fill(view, insets: NSEdgeInsets(top: 20, left: 20, bottom: 20, right: 20))
        pad.onChange = { [weak self] in self?.refresh() }
        refresh()
    }

    private func refresh() {
        for button in [undoButton, clearButton, sign] { button.isEnabled = !pad.signing.isEmpty() }
    }

    private func finish() {
        guard !pad.signing.isEmpty() else { return }
        let isKept = remember.state == .on
        close()
        workspace.edit { $0.signWithDrawing(signing: pad.signing, remember: isKept) }
    }

    private func chooseImage() {
        guard let window = view.window else { return }
        let picker = NSOpenPanel()
        picker.allowedContentTypes = [.jpeg, .png, .heic, .heif, .tiff]
        picker.beginSheetModal(for: window) { [weak self] answer in
            if answer == .OK, let url = picker.url { self?.use(url) }
        }
    }

    func use(_ image: URL) {
        let isKept = remember.state == .on
        // One that cannot be read is told, and the sheet stays with what has been drawn.
        if CanvasView.canRead(image) { close() }
        if CanvasView.isOtherImage(image), let bytes = CanvasView.converted(image) {
            workspace.edit { $0.signWithBytes(bytes: bytes, remember: isKept) }
        } else {
            workspace.edit { $0.signWithImage(path: image.path, remember: isKept) }
        }
    }

    /// Also when it has stepped aside.
    func close() {
        guard let sheet else { return }
        self.sheet = nil
        sheet.sheetParent?.endSheet(sheet)
        onEnd()
    }
}

/// White in every theme, as the page where the signature goes.
@MainActor
final class SigningPad: NSView {
    static let size = NSSize(width: 480, height: 180)
    let signing = Signing()
    private let painter: Painter
    private let hint: Label
    /// In order. A line is many of them, and at a movement only the last ones are new.
    private var looks: [(id: UInt64, look: PaintedLook)] = []
    var onChange: (() -> Void)?

    init(hint words: String, painter: Painter) {
        self.painter = painter
        hint = Label(words, color: NSColor(white: 0.45, alpha: 1), lines: 1)
        super.init(frame: NSRect(origin: .zero, size: Self.size))
        wantsLayer = true
        layer?.cornerRadius = 6
        layer?.masksToBounds = true
        hint.alignment = .center
        hint.setAccessibilityElement(false)
        hint.translatesAutoresizingMaskIntoConstraints = false
        addSubview(hint)
        NSLayoutConstraint.activate([
            hint.centerXAnchor.constraint(equalTo: centerXAnchor), hint.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
        setAccessibilityElement(true)
        setAccessibilityRole(.image)
        setAccessibilityLabel(words)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }
    override func resetCursorRects() { addCursorRect(bounds, cursor: .crosshair) }

    override func draw(_ dirtyRect: NSRect) {
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        context.setFillColor(.white)
        context.fill(bounds)
        // Where to stand on.
        context.setFillColor(CGColor(gray: 0, alpha: 0.18))
        context.fill(CGRect(x: 32, y: bounds.height - 45, width: bounds.width - 64, height: 1))
        for one in looks where one.look.bounds.intersects(dirtyRect) { one.look.paint(in: context, only: [dirtyRect]) }
        context.setStrokeColor(CGColor(gray: 0, alpha: 0.25))
        context.addPath(CGPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), cornerWidth: 5.5, cornerHeight: 5.5, transform: nil))
        context.strokePath()
    }

    func changed() {
        let before = looks
        let known = Dictionary(uniqueKeysWithValues: before.map { ($0.id, $0.look) })
        looks = signing.looks().compactMap { id in (known[id] ?? signing.look(id: id).map { painter.painted($0) }).map { (id, $0) } }
        let now = Set(looks.map(\.id))
        for one in before where !now.contains(one.id) { show(one.look) }
        for one in looks where known[one.id] == nil { show(one.look) }
        hint.isHidden = !signing.isEmpty()
        setAccessibilityLabel(signing.isEmpty() ? hint.stringValue : text("app.editor.object.signature"))
        onChange?()
    }

    /// With the soft pixels at its edges.
    private func show(_ look: PaintedLook) {
        if !look.bounds.isNull { setNeedsDisplay(look.bounds.insetBy(dx: -2, dy: -2)) }
    }

    private func place(_ event: NSEvent) -> EditorPoint { EditorPoint(convert(event.locationInWindow, from: nil)) }

    override func mouseDown(with event: NSEvent) {
        signing.press(at: place(event))
        // As on the pages: a quick line goes through all the movements.
        if !Unseen.isOn { NSEvent.isMouseCoalescingEnabled = false }
        changed()
    }

    override func mouseDragged(with event: NSEvent) {
        event.missedPoints(in: window).forEach { signing.moved(at: place($0)) }
        changed()
    }

    override func mouseUp(with event: NSEvent) {
        signing.release()
        NSEvent.isMouseCoalescingEnabled = true
        changed()
    }

    override func viewWillMove(toWindow window: NSWindow?) {
        super.viewWillMove(toWindow: window)
        if window == nil { NSEvent.isMouseCoalescingEnabled = true }
    }

    func undoLine() {
        signing.undo()
        changed()
    }

    func clear() {
        signing.clear()
        changed()
    }
}

/// The signature that a click puts on the page, on a piece of paper.
@MainActor
final class SignatureView: NSView {
    private let painter: Painter
    private var look: PaintedLook?
    private var place = CGRect.zero

    init(_ painter: Painter) {
        self.painter = painter
        super.init(frame: .zero)
        heightAnchor.constraint(equalToConstant: 84).isActive = true
        isHidden = true
        setAccessibilityElement(true)
        setAccessibilityRole(.image)
        setAccessibilityLabel(text("app.editor.object.signature"))
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var isFlipped: Bool { true }

    func show(_ signature: EditorSignature?) {
        isHidden = signature == nil
        look = signature.map { painter.painted($0.look, picture: $0.picture?.image(isOpaque: false)) }
        place = signature?.place.cgRect ?? .zero
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        let paper = CGPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), cornerWidth: 6, cornerHeight: 6, transform: nil)
        context.addPath(paper)
        context.setFillColor(.white)
        context.setStrokeColor(CGColor(gray: 0, alpha: 0.2))
        context.drawPath(using: .fillStroke)
        guard let look, place.width > 0 || place.height > 0 else { return }
        let room = bounds.insetBy(dx: 14, dy: 10)
        let scale = min(room.width / max(place.width, 1), room.height / max(place.height, 1))
        context.translateBy(x: room.midX, y: room.midY)
        context.scaleBy(x: scale, y: scale)
        context.translateBy(x: -place.midX, y: -place.midY)
        look.paint(in: context)
    }
}

extension NSEvent {
    /// This drag, and those that came while the last was being painted: a line drawn by hand goes through them all.
    @MainActor
    func missedPoints(in window: NSWindow?) -> [NSEvent] {
        var all = [self]
        // Not one that comes after the button has been let go.
        let mask: NSEvent.EventTypeMask = [.leftMouseDragged, .leftMouseUp, .leftMouseDown]
        while all.count < 64,
            let next = window?.nextEvent(matching: mask, until: .distantPast, inMode: .eventTracking, dequeue: false),
            next.type == .leftMouseDragged,
            let taken = window?.nextEvent(matching: mask, until: .distantPast, inMode: .eventTracking, dequeue: true)
        {
            all.append(taken)
        }
        return all
    }
}
