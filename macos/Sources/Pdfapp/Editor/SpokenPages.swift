import AppKit
import PdfappCore

/// The pages and what was added to them, for VoiceOver and the other programs that read the screen: the canvas is one
/// view, and there is nothing in it that they can find by themselves.
@MainActor
final class SpokenPages {
    private unowned let view: CanvasView
    /// The same object is always the same element, or who is listening would lose their place.
    private var objects: [UInt64: SpokenObject] = [:]
    private var sheets: [UInt32: SpokenSheet] = [:]
    private var focusedObject: UInt64?
    /// As they are in the frame on screen: who reads the screen asks for many of them, one at a time.
    private var known: [EditorObject]?

    init(_ view: CanvasView) { self.view = view }

    private var canvas: Canvas { view.workspace.canvas }

    /// Another frame is on screen.
    func forget() { known = nil }

    private func found() -> [EditorObject] {
        let found = known ?? canvas.objects()
        known = found
        return found
    }

    func object(_ id: UInt64) -> EditorObject? { found().first { $0.id == id } }

    fileprivate func place(of page: UInt32) -> CGRect {
        if let there = view.frameShown?.pages.first(where: { $0.page == page }) { return there.place.cgRect }
        return found().filter { $0.page == page }.map(\.place.cgRect).reduce(CGRect.null) { $0.union($1) }
    }

    /// Those in sight, and those with something added.
    func pages() -> [NSAccessibilityElement] {
        let found = found()
        objects = objects.filter { id, _ in found.contains { $0.id == id } }
        let count = Int(canvas.pageCount())
        let numbers = Set((view.frameShown?.pages ?? []).map(\.page)).union(found.map(\.page)).sorted()
        sheets = sheets.filter { numbers.contains($0.key) }
        return numbers.map { page in
            let sheet = sheets[page] ?? SpokenSheet(view, page: page)
            sheets[page] = sheet
            let inside = found.filter { $0.page == page }.map { element($0, in: sheet) }
            sheet.setAccessibilityRole(.group)
            sheet.setAccessibilityLabel(text("app.editor.page-of", number(Int(page) + 1), number(count)))
            sheet.setAccessibilityParent(view)
            sheet.setAccessibilityChildren(inside)
            return sheet
        }
    }

    private func element(_ object: EditorObject, in sheet: NSAccessibilityElement) -> SpokenObject {
        let known = objects[object.id]
        let element = known.flatMap { ($0 is SpokenText) == object.isWriting ? $0 : nil }
            ?? (object.isWriting ? SpokenText(view) : SpokenObject(view))
        objects[object.id] = element
        element.show(object, in: sheet)
        return element
    }

    /// The same text with other letters, or with the caret elsewhere: who listens asks for what they need. False when the
    /// text is not known yet.
    func followLetters(_ change: CanvasView.Written) -> Bool {
        guard spoken != nil || isOld, let focusedObject, let element = objects[focusedObject] as? SpokenText else { return false }
        (spoken, isOld) = (nil, true)
        if change == .text { NSAccessibility.post(element: element, notification: .valueChanged) }
        NSAccessibility.post(element: element, notification: .selectedTextChanged)
        return true
    }

    /// The text being written, or its selection, has changed.
    func followText(_ typing: EditorTyping) {
        if isOld, let element = find({ $0.isWriting }) {
            (spoken, isOld) = (typing, false)
            NSAccessibility.post(element: element, notification: .valueChanged)
            NSAccessibility.post(element: element, notification: .selectedTextChanged)
            return
        }
        guard let spoken, spoken != typing, let element = find({ $0.isWriting }) else {
            spoken = typing
            return
        }
        self.spoken = typing
        if spoken.text != typing.text { NSAccessibility.post(element: element, notification: .valueChanged) }
        NSAccessibility.post(element: element, notification: .selectedTextChanged)
    }

    private var spoken: EditorTyping?
    /// Letters came after `spoken`.
    private var isOld = false

    private func find(_ isIt: (EditorObject) -> Bool) -> SpokenObject? {
        _ = pages()
        return objects.values.first { isIt($0.object) }
    }

    func focused() -> Any? { find { $0.isWriting || $0.isSelected } }

    func element(at point: NSPoint) -> Any? {
        let pages = pages()
        // The one in front is the last.
        let inside = pages.flatMap { $0.accessibilityChildren() as? [SpokenObject] ?? [] }
        if let object = inside.last(where: { $0.accessibilityFrame().contains(point) }) { return object }
        return pages.first { $0.accessibilityFrame().contains(point) }
    }

    /// Takes who listens to what has just been selected.
    func follow() {
        let found = found()
        let gone = objects.filter { id, _ in !found.contains { $0.id == id } }
        for (id, element) in gone {
            NSAccessibility.post(element: element, notification: .uiElementDestroyed)
            objects[id] = nil
        }
        let selected = found.first { $0.isSelected || $0.isWriting }?.id
        guard selected != focusedObject else { return }
        (focusedObject, isOld) = (selected, false)
        // With nothing selected who listens is back on the pages.
        NSAccessibility.post(element: focused() ?? view, notification: .focusedUIElementChanged)
    }
}

extension NSView {
    func onScreen(_ rect: CGRect) -> NSRect {
        guard !rect.isNull, let window else { return .zero }
        return window.convertToScreen(convert(rect, to: nil))
    }
}

/// A page. Where it is depends on the scroll and on the zoom, and is looked at when it is asked.
@MainActor
final class SpokenSheet: NSAccessibilityElement {
    private unowned let view: CanvasView
    private let page: UInt32

    init(_ view: CanvasView, page: UInt32) {
        self.view = view
        self.page = page
        super.init()
    }

    override func accessibilityFrame() -> NSRect { view.onScreen(view.spoken.place(of: page)) }
}

/// Something added to a page.
@MainActor
class SpokenObject: NSAccessibilityElement {
    unowned let view: CanvasView
    private(set) var object = EditorObject(
        id: 0, kind: .text, page: 0, name: "", place: EditorRect(left: 0, top: 0, right: 0, bottom: 0), isSelected: false, isWriting: false,
        isCovered: false)

    init(_ view: CanvasView) {
        self.view = view
        super.init()
        setAccessibilityRole(.layoutItem)
    }

    func show(_ object: EditorObject, in sheet: NSAccessibilityElement) {
        self.object = object
        setAccessibilityLabel(object.name)
        setAccessibilityHelp(object.isCovered ? text("app.editor.covered") : nil)
        setAccessibilityParent(sheet)
        setAccessibilityCustomActions(actions())
    }

    private func focus() {
        view.window?.makeFirstResponder(view)
        view.workspace.edit { _ = $0.focus(id: object.id) }
    }

    /// As it is now: who reads the screen keeps the element it is on. `nil` when it has been deleted.
    private var now: EditorObject? { view.spoken.object(object.id) }

    override func accessibilityFrame() -> NSRect { now.map { view.onScreen($0.place.cgRect) } ?? .zero }
    override func isAccessibilitySelected() -> Bool { now?.isSelected ?? false }
    override func isAccessibilityFocused() -> Bool { now.map { $0.isSelected || $0.isWriting } ?? false }
    override func setAccessibilityFocused(_ isFocused: Bool) { if isFocused { focus() } }

    override func accessibilityPerformPress() -> Bool {
        focus()
        if view.workspace.canvas.can(command: .editText) { view.run(.editText) }
        return true
    }

    override func accessibilityPerformShowMenu() -> Bool {
        focus()
        return view.accessibilityPerformShowMenu()
    }

    /// The commands of its menu, without opening it.
    private func actions() -> [NSAccessibilityCustomAction] {
        let commands: [EditorCommand] = [
            .delete, .duplicate, .arrange(order: .front), .arrange(order: .forward), .arrange(order: .backward), .arrange(order: .back),
            .turn(degrees: -90), .turn(degrees: 90),
        ]
        return commands.compactMap { command in
            guard let item = view.workspace.canvas.item(command: command) else { return nil }
            return NSAccessibilityCustomAction(name: item.label) { [weak self] in
                guard let self else { return false }
                self.focus()
                self.view.run(command)
                return true
            }
        }
    }
}

/// The text being written, as a field of any program: what it says, what is selected, its lines and where they are.
@MainActor
final class SpokenText: SpokenObject {
    override init(_ view: CanvasView) {
        super.init(view)
        setAccessibilityRole(.textArea)
    }

    private var canvas: Canvas { view.workspace.canvas }
    private var typing: EditorTyping? { canvas.typing() }
    private var text: NSString { (typing?.text ?? "") as NSString }

    override func isAccessibilityFocused() -> Bool { true }
    override func accessibilityValue() -> Any? { typing?.text }
    override func accessibilityNumberOfCharacters() -> Int { text.length }
    override func accessibilityVisibleCharacterRange() -> NSRange { NSRange(location: 0, length: text.length) }
    override func accessibilitySelectedTextRange() -> NSRange { typing?.selection.range ?? NSRange() }

    override func setAccessibilitySelectedTextRange(_ range: NSRange) {
        if let span = EditorSpan(range) { view.workspace.edit { $0.selectText(span: span) } }
    }

    override func accessibilitySelectedText() -> String? { text.substring(with: accessibilitySelectedTextRange()) }

    /// Such as who dictates to another program, which writes from here.
    override func setAccessibilitySelectedText(_ words: String?) {
        view.workspace.edit { $0.replaceText(new: words ?? "", range: nil) }
    }

    override func setAccessibilityValue(_ value: Any?) {
        guard let words = value as? String else { return }
        let whole = EditorSpan(start: 0, end: UInt32(text.length))
        view.workspace.edit { $0.replaceText(new: words, range: whole) }
    }

    private func inside(_ range: NSRange) -> NSRange? {
        range.location != NSNotFound && NSMaxRange(range) <= text.length ? range : nil
    }

    override func accessibilityString(for range: NSRange) -> String? { inside(range).map(text.substring) }

    override func accessibilityAttributedString(for range: NSRange) -> NSAttributedString? {
        guard let typing, let words = accessibilityString(for: range) else { return nil }
        let look = typing.attributes()
        guard let font = look[.font] as? NSFont else { return NSAttributedString(string: words) }
        // The names that the screen readers know are not those of what is drawn.
        let about: [NSAttributedString.Key: Any] = [
            .accessibilityFont: [
                NSAccessibility.FontAttributeKey.fontName: font.fontName, .fontFamily: font.familyName ?? "",
                .fontSize: typing.size,
            ] as [NSAccessibility.FontAttributeKey: Any],
            .accessibilityForegroundColor: typing.color.cgColor,
        ]
        return NSAttributedString(string: words, attributes: about)
    }

    private var lines: [NSRange] { canvas.textLines().map(\.range) }

    override func accessibilityLine(for index: Int) -> Int {
        lines.lastIndex { $0.location <= index } ?? 0
    }

    override func accessibilityRange(forLine line: Int) -> NSRange {
        let lines = lines
        return lines.indices.contains(line) ? lines[line] : NSRange(location: NSNotFound, length: 0)
    }

    override func accessibilityInsertionPointLineNumber() -> Int { accessibilityLine(for: accessibilitySelectedTextRange().location) }

    override func accessibilityFrame(for range: NSRange) -> NSRect {
        guard let span = inside(range).flatMap(EditorSpan.init) else { return .zero }
        let all = canvas.textQuads(span: span).map(\.bounds)
        return view.onScreen(all.reduce(CGRect.null) { $0.union($1) })
    }

    override func accessibilityRange(for point: NSPoint) -> NSRange {
        let index = view.characterIndex(for: point)
        return index == NSNotFound ? NSRange(location: NSNotFound, length: 0) : accessibilityRange(for: index)
    }

    override func accessibilityRange(for index: Int) -> NSRange {
        guard index >= 0, index < text.length else { return NSRange(location: text.length, length: 0) }
        return text.rangeOfComposedCharacterSequence(at: index)
    }
}
