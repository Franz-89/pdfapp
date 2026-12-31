import AppKit
import PdfappCore

/// The pages of the document, large, with what was added to them. It paints the frame that the editor gives and
/// passes on the pointer and the keys: every rule is in `pdfapp_desk::editor`.
@MainActor
final class CanvasView: NSView {
    let workspace: Workspace
    let painter: Painter
    let pages: PageLayers
    let over = OverLayers()
    let caret = CaretLayer()
    /// Moves with a scroll that goes past the end and comes back.
    private let content = CALayer()
    private(set) var frameShown: EditorFrame?
    /// The frame is on screen: what is around the pages can follow.
    var onFrame: ((EditorFrame) -> Void)?

    private var canvas: Canvas { workspace.canvas }

    init(_ workspace: Workspace) {
        self.workspace = workspace
        painter = Painter(workspace.canvas)
        pages = PageLayers(painter)
        super.init(frame: .zero)
        let root = CALayer()
        root.isGeometryFlipped = true
        root.masksToBounds = true
        content.anchorPoint = .zero
        content.addSublayer(pages.layer)
        content.addSublayer(over.layer)
        content.addSublayer(caret.layer)
        root.addSublayer(content)
        layer = root
        wantsLayer = true
        registerForDraggedTypes(Self.droppedTypes)
        colour()
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel(text("app.editor.pages"))
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var isFlipped: Bool { true }

    // MARK: Painting

    /// How many pixels are in a point.
    var pixels: CGFloat { window?.backingScaleFactor ?? 2 }

    override func setFrameSize(_ size: NSSize) {
        super.setFrameSize(size)
        tellScreen()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        colour()
        tellScreen()
        if window == nil { stopDragging() }
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        colour()
        tellScreen()
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        colour()
    }

    func tellScreen() {
        guard window != nil, bounds.width > 0, bounds.height > 0 else { return }
        workspace.edit { $0.setScreen(width: bounds.width, height: bounds.height, pixels: pixels) }
    }

    func colour() {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            layer?.backgroundColor = NSColor.desk.cgColor
            over.colour(NSColor.controlAccentColor.cgColor, pixels: pixels)
            caret.layer.contentsScale = pixels
        }
        // The paper is white in every theme.
        NSAppearance(named: .aqua)?.performAsCurrentDrawingAppearance {
            painter.selectedText = NSColor.selectedTextBackgroundColor.cgColor
        }
        if frameShown != nil { refresh() }
    }

    /// Asks for what there is to see now, and shows it.
    func refresh() {
        guard let frame = canvas.frame() else {
            frameShown = nil
            pages.clear()
            over.show([])
            showCaret(nil)
            return
        }
        let before = frameShown
        frameShown = frame
        spoken.forget()
        pages.show(frame, screen: bounds.size, pixels: pixels, isStretching: isZooming)
        over.show(frame.over)
        showCaret(frame)
        painter.sweep()
        sweeping?.cancel()
        let sweep = DispatchWorkItem { [weak self] in self?.painter.sweep() }
        sweeping = sweep
        DispatchQueue.main.asyncAfter(deadline: .now() + 2.5, execute: sweep)
        if let window, before?.over != frame.over || before?.pages.map(\.place) != frame.pages.map(\.place) {
            window.invalidateCursorRects(for: self)
        }
        onFrame?(frame)
    }

    private func showCaret(_ frame: EditorFrame?) {
        let carets = (frame?.pages ?? []).lazy.flatMap(\.marks).compactMap { mark -> EditorLine? in
            if case .caret(let line) = mark { line } else { nil }
        }
        // A window that nobody sees is never the one in front.
        let isAwake = window?.firstResponder === self && (window?.isKeyWindow == true || Unseen.isOn)
        let line = carets.first
        caret.show(line, color: line == nil ? .black : painter.writtenColor, isAwake: isAwake)
        if line != nil { inputContext?.invalidateCharacterCoordinates() }
    }

    /// The keys come here, or go elsewhere.
    func wakeCaret() { showCaret(frameShown) }

    override func becomeFirstResponder() -> Bool {
        DispatchQueue.main.async { [weak self] in self?.wakeCaret() }
        return super.becomeFirstResponder()
    }

    /// What is being composed stays as it is: the text goes on being written when the keys come back.
    override func resignFirstResponder() -> Bool {
        confirmText()
        DispatchQueue.main.async { [weak self] in self?.wakeCaret() }
        return super.resignFirstResponder()
    }

    func confirmText() {
        if canvas.isWriting() { workspace.edit { $0.confirm() } }
    }

    /// Where a scroll past the end has taken the pages.
    var shift: CGPoint { content.position }

    /// Nothing of it is on screen any more: the memory of what was painted goes back.
    func leave() {
        settling?.cancel()
        isZooming = false
        frameShown = nil
        pages.clear()
        over.show([])
        painter.clear()
    }

    /// How far a scroll has gone past the end.
    func setOverscroll(_ by: CGPoint) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        content.position = CGPoint(x: -by.x, y: -by.y)
        CATransaction.commit()
    }

    // MARK: Zoom

    /// The size is changing under the fingers: what is painted is stretched until they stop.
    private(set) var isZooming = false
    private var settling: DispatchWorkItem?
    /// The pictures of a quick scroll are let go also when nothing else is painted.
    private var sweeping: DispatchWorkItem?

    func zoom(_ command: (Canvas) -> Void) {
        isZooming = true
        workspace.edit(command)
        settling?.cancel()
        let work = DispatchWorkItem { [weak self] in self?.settle() }
        settling = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.08, execute: work)
    }

    private func settle() {
        settling?.cancel()
        guard isZooming else { return }
        isZooming = false
        refresh()
    }

    override func magnify(with event: NSEvent) {
        let at = place(event)
        zoom { $0.zoomBy(factor: max(0.2, 1 + event.magnification), around: at) }
        if event.phase.contains(.ended) || event.phase.contains(.cancelled) { settle() }
    }

    override func smartMagnify(with event: NSEvent) {
        let at = place(event)
        workspace.edit { $0.smartZoom(at: at) }
    }

    /// What a hand threw goes on by itself: a ⌘ pressed meanwhile is for a shortcut.
    static func isZoom(_ event: NSEvent) -> Bool {
        event.modifierFlags.contains(.command) && event.momentumPhase.isEmpty
    }

    override func scrollWheel(with event: NSEvent) {
        guard Self.isZoom(event) else {
            // A page as wide as the window has no bar below: the editor says when a hand really wants to go sideways.
            let (x, y) = (event.scrollingDeltaX, event.scrollingDeltaY)
            if frameShown?.isFitted == true, abs(x) > abs(y) { return workspace.edit { $0.scrollBy(x: -x, y: -y) } }
            // The view that scrolls does it as the system does, with its bars and its end that gives way.
            return super.scrollWheel(with: event)
        }
        // A wheel says lines, and more of them the faster it turns.
        let notch = min(max(event.scrollingDeltaY, -3), 3) * 60
        let by = event.hasPreciseScrollingDeltas ? event.scrollingDeltaY : notch
        guard by != 0 else { return }
        let (at, held) = (place(event), event.held)
        zoom { $0.wheel(x: 0, y: -by, at: at, held: held) }
    }

    // MARK: Pointer

    func place(_ event: NSEvent) -> EditorPoint { EditorPoint(convert(event.locationInWindow, from: nil)) }

    /// What is being done to the text being written, until it has been shown.
    var writtenNow: Written?
    /// The last thing done was ⌃K.
    var isTaking = false
    private var dragging: CADisplayLink?
    private var lastFrame: CFTimeInterval = 0
    private var last: EditorPoint?

    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { false }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        isTaking = false
        // A click in the letters being composed is of the input method.
        if isInMarkedText(place(event)), inputContext?.handleEvent(event) == true { return }
        let at = place(event)
        last = at
        workspace.edit { $0.press(at: at, held: event.held, clicks: UInt32(max(event.clickCount, 1))) }
        // The system would join the movements between two frames, and a quick curve would have corners.
        if canvas.isDrawing(), !Unseen.isOn { NSEvent.isMouseCoalescingEnabled = false }
        showCursor(at)
        // Near a side the pages go on scrolling, also when the hand is still.
        dragging?.invalidate()
        let link = displayLink(target: self, selector: #selector(scrollAtFrame))
        lastFrame = 0
        dragging = link
        link.add(to: .main, forMode: .common)
    }

    override func mouseDragged(with event: NSEvent) {
        // A line drawn by hand goes through every point; the other drags only need the last.
        let points = canvas.isDrawing() ? event.missedPoints(in: window) : [event]
        let at = place(points[points.count - 1])
        last = at
        workspace.edit { $0.movedThrough(places: points.map(place), held: event.held) }
        showCursor(at)
    }

    override func mouseUp(with event: NSEvent) {
        let at = place(event)
        stopDragging()
        workspace.edit { $0.release(at: at, held: event.held) }
        showCursor(at)
    }

    private func stopDragging() {
        NSEvent.isMouseCoalescingEnabled = true
        dragging?.invalidate()
        dragging = nil
        last = nil
    }

    @objc private func scrollAtFrame(_ link: CADisplayLink) {
        let seconds = lastFrame == 0 ? link.duration : link.timestamp - lastFrame
        lastFrame = link.timestamp
        scrollWhileDragging(seconds)
    }

    func scrollWhileDragging(_ seconds: Double) {
        let by = canvas.dragScrollIn(seconds: seconds)
        if by.x != 0 || by.y != 0 { workspace.edit { $0.scrollBy(x: by.x, y: by.y) } }
    }

    /// Shift, ⌘ and ⌥ change what a drag does also when the hand is still.
    override func flagsChanged(with event: NSEvent) {
        super.flagsChanged(with: event)
        if let last { workspace.edit { $0.moved(at: last, held: event.held) } }
    }

    /// The system takes the pointer away, or the window goes behind.
    func giveUp() {
        guard dragging != nil || canvas.isDragging() else { return }
        stopDragging()
        workspace.edit { $0.giveUp() }
    }

    // MARK: The shape of the pointer

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        let options: NSTrackingArea.Options = [.mouseMoved, .cursorUpdate, .activeInKeyWindow, .inVisibleRect]
        addTrackingArea(NSTrackingArea(rect: .zero, options: options, owner: self))
    }

    override func mouseMoved(with event: NSEvent) { showCursor(place(event)) }
    override func cursorUpdate(with event: NSEvent) { showCursor(place(event)) }

    private func showCursor(_ at: EditorPoint) {
        guard !Unseen.isOn else { return }
        cursor(at).set()
    }

    func cursor(_ at: EditorPoint) -> NSCursor { Cursors.cursor(canvas.cursor(at: at), isPressed: dragging != nil) }

    // MARK: Keys

    override func keyDown(with event: NSEvent) {
        if !Unseen.isOn { NSCursor.setHiddenUntilMouseMoves(canvas.isWriting()) }
        if canvas.isWriting(), !event.modifierFlags.contains(.command) || hasMarkedText() || event.isArrow { return write(event) }
        guard let key = event.editorKey else { return super.keyDown(with: event) }
        // On some keyboards, such as the French one, the keys of the digits write them only with ⇧.
        if case .character(let typed) = key, let digit = event.digitKey {
            if answer(workspace.edit { $0.keyAt(typed: typed, digit: digit, held: event.held) }) { return }
        } else if pressed(key, event.held) {
            return
        }
        // Out of the pages, forwards or backwards.
        if key == .tab {
            if event.modifierFlags.contains(.shift) {
                window?.selectKeyView(preceding: self)
            } else {
                window?.selectKeyView(following: self)
            }
            return
        }
        super.keyDown(with: event)
    }

    func pressed(_ key: EditorKey, _ held: EditorHeld) -> Bool {
        answer(workspace.edit { $0.key(key: key, held: held) })
    }

    /// `at` is where a menu was opened: what is pasted goes there.
    func run(_ command: EditorCommand, at: EditorPoint? = nil) {
        workspace.confirmTyped()
        _ = answer(workspace.edit { $0.run(command: command) }, at: at)
    }

    @objc func runItem(_ sender: NSMenuItem) {
        guard let command = sender.representedObject as? EditorCommand else { return }
        run(command, at: (sender as? PlacedMenuItem)?.place)
    }

    /// The clipboard is of the app: see "The clipboard" in the guide of the editor.
    @discardableResult
    func answer(_ answer: EditorAnswer, at: EditorPoint? = nil) -> Bool {
        switch answer {
        case .ignored: return false
        case .done: break
        case .copy:
            whenAsked = ObjectClipboard.board.changeCount
            let isCopied = workspace.edit { canvas in
                canvas.isWriting() ? ObjectClipboard.copy(canvas.copyText()) : ObjectClipboard.copy(canvas.copy())
            }
            if !isCopied { tellNotCopied() }
        case .cut:
            whenAsked = ObjectClipboard.board.changeCount
            // Taken away only when it is in the clipboard.
            guard let cut = workspace.edit({ $0.beginCut() }) else { break }
            guard cut.clip() != nil ? ObjectClipboard.copy(cut.clip()) : ObjectClipboard.copy(cut.text()) else {
                tellNotCopied()
                break
            }
            workspace.edit { _ = $0.finishCut(cut: cut) }
        case .paste:
            var files: [URL] = []
            workspace.edit { canvas in ObjectClipboard.paste(into: canvas, at: at) { found, _ in files = found } }
            if !files.isEmpty { addImages(files, at: at) }
        }
        return true
    }

    /// How the clipboard was when a copy or a cut was asked for.
    private var whenAsked: Int?

    /// The pixels of an image of the document have come from the engine, some time after the keys. If something else has
    /// been copied since, in any program, that stays: what came is dropped, and the page keeps its image.
    func answerLate(_ answer: EditorAnswer) {
        guard whenAsked != ObjectClipboard.board.changeCount else {
            self.answer(answer)
            return
        }
        workspace.edit { canvas in
            if case .cut = answer { _ = canvas.beginCut() } else { _ = canvas.copy() }
        }
        workspace.onEditorEvent?(.tell(words: text("app.editor.image-not-copied-meanwhile")))
    }

    private func tellNotCopied() { workspace.onEditorEvent?(.tell(words: text("app.editor.cannot-copy"))) }

    // MARK: The Edit menu

    @objc func copy(_ sender: Any?) { run(.copy) }
    @objc func cut(_ sender: Any?) { run(.cut) }
    @objc func paste(_ sender: Any?) { run(.paste) }
    @objc func delete(_ sender: Any?) { run(.delete) }
    override func selectAll(_ sender: Any?) { run(.selectAll) }

    // MARK: The menu of the right button

    override func menu(for event: NSEvent) -> NSMenu? {
        window?.makeFirstResponder(self)
        return contextMenu(place(event))
    }

    private func contextMenu(_ at: EditorPoint?) -> NSMenu? {
        guard let found = workspace.edit({ $0.openMenu(at: at) }) else { return nil }
        let menu = NSMenu()
        menu.autoenablesItems = false
        // The keys are said in the menu bar.
        menu.items = found.entries.map { .of($0, target: self, action: #selector(runItem), hasKeys: false, at: at) }
        menuCorner = found.at.cgPoint
        return menu
    }

    private var menuCorner = CGPoint.zero

    override func accessibilityPerformShowMenu() -> Bool {
        guard let menu = contextMenu(nil) else { return false }
        menu.popUp(positioning: nil, at: menuCorner, in: self)
        return true
    }

    // MARK: Without seeing the screen

    private(set) lazy var spoken = SpokenPages(self)

    override func accessibilityChildren() -> [Any]? { spoken.pages() }
    override func accessibilityCustomRotors() -> [NSAccessibilityCustomRotor] { spoken.rotors() }
    override var accessibilityFocusedUIElement: Any? { spoken.focused() ?? self }
    override func accessibilityHitTest(_ point: NSPoint) -> Any? { spoken.element(at: point) ?? self }

    /// What is selected has changed: who listens follows it.
    func sayFocus() {
        guard window?.firstResponder === self else { return }
        // All the objects and all the text are not looked at again after each letter.
        if let change = writtenNow, canvas.isWriting(), spoken.followLetters(change) { return }
        spoken.follow()
        if let typing = canvas.typing() { spoken.followText(typing) }
    }
}

/// An entry that knows where its menu was opened. The menu can be closed without choosing any.
final class PlacedMenuItem: NSMenuItem {
    var place: EditorPoint?
}

extension NSMenuItem {
    /// An entry of a menu of the editor. `nil` is a line.
    static func of(
        _ entry: EditorItem?, target: AnyObject?, action: Selector, hasKeys: Bool = true, at: EditorPoint? = nil
    ) -> NSMenuItem {
        guard let entry else { return .separator() }
        let item = PlacedMenuItem(title: entry.label, action: action, keyEquivalent: "")
        item.place = at
        item.target = target
        item.representedObject = entry.command
        item.isEnabled = entry.isEnabled
        item.state = entry.isChecked == true ? .on : .off
        // Without ⌘ a key would be taken away from who is typing in a field.
        if hasKeys, let shortcut = entry.shortcut, shortcut.held.primary, let key = shortcut.key.equivalent {
            item.keyEquivalent = key
            item.keyEquivalentModifierMask = shortcut.held.flags
        }
        return item
    }
}

/// What is copied from the pages, in the clipboard of the system.
@MainActor
enum ObjectClipboard {
    static let type = NSPasteboard.PasteboardType(clipType())
    /// Tests have their own, and leave alone that of who is working.
    static var board: NSPasteboard = .general
    /// The last thing copied, to paste it without reading its images again.
    private static var last: (change: Int, clip: Clip)?

    /// Looking at the kinds only: reading what is there is slow, and the person may be asked about it.
    static func hasSomething(isWriting: Bool) -> Bool {
        let types = isWriting ? [.string] : [type, .string] + CanvasView.droppedTypes
        return board.availableType(from: types) != nil
    }

    /// False when the clipboard did not take it. Nothing to copy is not a fault.
    static func copy(_ text: String?) -> Bool {
        guard let text else { return true }
        board.declareTypes([.string], owner: nil)
        return board.setString(text, forType: .string)
    }

    static func copy(_ clip: Clip?) -> Bool {
        guard let clip else { return true }
        // A picture alone is for every program that takes pictures.
        let picture = clip.picture()
        board.declareTypes(picture == nil ? [type, .string] : [type, .png], owner: nil)
        if picture == nil { guard board.setString(clip.text(), forType: .string) else { return false } }
        last = (board.changeCount, clip)
        // Its images are read from the disk.
        let change = board.changeCount
        DispatchQueue.global(qos: .userInitiated).async {
            // The file of one that was added can say more than what is seen, such as where a photo was taken.
            let made = clip.png() ?? picture?.image(isOpaque: false).flatMap {
                NSBitmapImageRep(cgImage: $0).representation(using: .png, properties: [:])
            }
            let bytes = clip.toBytes()
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard board.changeCount == change else { return }
                    if let made { board.setData(made, forType: .png) }
                    if let bytes { board.setData(bytes, forType: type) }
                }
            }
        }
        return true
    }

    /// What was copied here, then a picture, then a text. While a text is written there is only text.
    static func paste(into canvas: Canvas, at: EditorPoint?, add: ([URL], EditorPoint?) -> Void) {
        if canvas.isWriting() {
            if let text = board.string(forType: .string) { canvas.pasteText(text: text) }
        } else if let last, last.change == board.changeCount {
            canvas.paste(clip: last.clip, at: at)
        } else if let bytes = board.data(forType: type) {
            canvas.pasteBytes(bytes: bytes, at: at)
        } else if !images.isEmpty {
            add(images, at)
        } else if let bytes = CanvasView.picture(board) {
            canvas.addImageBytes(bytes: bytes, at: at)
        } else if let text = board.string(forType: .string) {
            canvas.pasteText(text: text)
        }
    }

    /// Copied in Finder.
    private static var images: [URL] {
        let files = board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
        return files.filter(CanvasView.isImage)
    }
}

// MARK: Keys as the editor knows them

extension NSEvent {
    /// With ⌘ they go to the ends of a line and of the text, and no menu has them.
    fileprivate var isArrow: Bool { [.leftArrow, .rightArrow, .upArrow, .downArrow, .delete, .backspace].contains(specialKey) }

    var held: EditorHeld {
        let flags = modifierFlags
        return EditorHeld(shift: flags.contains(.shift), primary: flags.contains(.command), alt: flags.contains(.option))
    }

    /// The place of the key in the row above the letters, the same on every keyboard.
    var digitKey: UInt8? {
        let places: [UInt16] = [29, 18, 19, 20, 21, 23, 22, 26, 28, 25]
        return places.firstIndex(of: keyCode).map(UInt8.init)
    }

    var editorKey: EditorKey? {
        switch keyCode {
        case 53: return .escape
        case 48: return .tab
        default: break
        }
        switch specialKey {
        case .leftArrow: return .left
        case .rightArrow: return .right
        case .upArrow: return .up
        case .downArrow: return .down
        case .home: return .home
        case .end: return .end
        case .pageUp: return .pageUp
        case .pageDown: return .pageDown
        case .delete, .backspace: return .backspace
        case .deleteForward: return .delete
        case .carriageReturn, .enter, .newline: return .enter
        case .f2: return .f2
        case .some: return nil
        case nil: break
        }
        guard let typed = charactersIgnoringModifiers, !typed.isEmpty else { return nil }
        return .character(typed: typed)
    }
}

extension EditorHeld {
    var flags: NSEvent.ModifierFlags {
        var flags: NSEvent.ModifierFlags = []
        if shift { flags.insert(.shift) }
        if primary { flags.insert(.command) }
        if alt { flags.insert(.option) }
        return flags
    }
}

extension EditorKey {
    /// For a menu.
    fileprivate var equivalent: String? {
        switch self {
        case .character(let typed): typed
        case .backspace: "\u{8}"
        case .pageUp: String(UnicodeScalar(NSPageUpFunctionKey)!)
        case .pageDown: String(UnicodeScalar(NSPageDownFunctionKey)!)
        case .enter: "\r"
        default: nil
        }
    }
}

/// The pointers of the system, also turned: a handle of something turned goes along its side.
@MainActor
enum Cursors {
    private static var turned: [Int: NSCursor] = [:]

    static func cursor(_ cursor: EditorCursor, isPressed: Bool) -> NSCursor {
        switch cursor {
        case .arrow: .arrow
        case .move: isPressed ? .closedHand : .openHand
        case .text: .iBeam
        case .cross: .crosshair
        case .rotate: rotate
        case .resize(let angle): resize(Int((angle / 15).rounded()) * 15 % 180)
        }
    }

    private static func resize(_ angle: Int) -> NSCursor {
        if angle == 0 { return .resizeLeftRight }
        if angle == 90 { return .resizeUpDown }
        if let known = turned[angle] { return known }
        let image = NSCursor.resizeLeftRight.image
        let side = max(image.size.width, image.size.height)
        let picture = NSImage(size: NSSize(width: side, height: side), flipped: false) { place in
            let turn = NSAffineTransform()
            turn.translateX(by: side / 2, yBy: side / 2)
            turn.rotate(byDegrees: -CGFloat(angle))
            turn.concat()
            image.draw(at: NSPoint(x: -image.size.width / 2, y: -image.size.height / 2), from: .zero, operation: .sourceOver, fraction: 1)
            return true
        }
        let cursor = NSCursor(image: picture, hotSpot: NSPoint(x: side / 2, y: side / 2))
        turned[angle] = cursor
        return cursor
    }

    private static let rotate: NSCursor = {
        let size = NSSize(width: 22, height: 22)
        let symbol = { (weight: NSFont.Weight, color: NSColor) in
            NSImage(systemSymbolName: "arrow.clockwise", accessibilityDescription: nil)?
                .withSymbolConfiguration(.init(pointSize: 14, weight: weight).applying(.init(paletteColors: [color])))
        }
        let picture = NSImage(size: size, flipped: false) { place in
            // White around it, to be seen on a black page too.
            for (image, inset) in [(symbol(.black, .white), 0.0), (symbol(.semibold, .black), 1.5)] {
                guard let image else { continue }
                let side = 18 - inset * 2
                image.draw(in: NSRect(x: (22 - side) / 2, y: (22 - side) / 2, width: side, height: side))
            }
            return true
        }
        return NSCursor(image: picture, hotSpot: NSPoint(x: 11, y: 11))
    }()
}

extension CanvasView: NSMenuItemValidation {
    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        let command: EditorCommand? =
            switch item.action {
            case #selector(copy(_:)): .copy
            case #selector(cut(_:)): .cut
            case #selector(paste(_:)): .paste
            case #selector(delete(_:)): .delete
            case #selector(selectAll(_:)): .selectAll
            default: nil
            }
        if command == .paste, !ObjectClipboard.hasSomething(isWriting: workspace.canvas.isWriting()) { return false }
        return command.map { workspace.canvas.can(command: $0) } ?? true
    }
}
