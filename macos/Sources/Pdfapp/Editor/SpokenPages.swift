import AppKit
import PdfappCore

/// The pages with what was added to them, and the lines and the images of the document, for VoiceOver and the other
/// programs that read the screen: the canvas is one view, and there is nothing in it that they can find by themselves.
///
/// A page can have thousands of lines. So nothing is made until somebody asks, and a movement of the pages only makes
/// what is known old: it is not looked at again until the next question.
@MainActor
final class SpokenPages {
    private unowned let view: CanvasView
    /// The same object is always the same element, or who is listening would lose their place.
    private var objects: [UInt64: SpokenObject] = [:]
    private var sheets: [UInt32: SpokenSheet] = [:]
    /// What was selected the last time, and whether it was being written.
    private var before: Selected?
    private var focusedObject: UInt64?
    /// As they are in the frame on screen: who reads the screen asks for many of them, one at a time.
    private var known: Known?

    private struct Selected: Equatable {
        let objects: [UInt64]
        let isWriting: Bool
        /// The letters of a line of the document can come after the click.
        let hasLetters: Bool
    }

    private struct Known {
        let objects: [EditorObject]
        let places: [UInt64: Int]
        let pages: [UInt32: [Int]]

        init(_ objects: [EditorObject]) {
            self.objects = objects
            places = Dictionary(objects.enumerated().map { ($1.id, $0) }, uniquingKeysWith: { first, _ in first })
            pages = Dictionary(grouping: objects.indices) { objects[$0].page }
        }
    }

    init(_ view: CanvasView) { self.view = view }

    /// Tells who listens. The tests listen here.
    var tell: (Any, NSAccessibility.Notification) -> Void = { NSAccessibility.post(element: $0, notification: $1) }

    private var canvas: Canvas { view.workspace.canvas }

    /// Somebody has asked what is on the pages. Before that nobody is told anything about a single line.
    private var isHeard: Bool { !sheets.isEmpty || NSWorkspace.shared.isVoiceOverEnabled }

    /// Another frame is on screen.
    func forget() {
        known = nil
        guard !objects.isEmpty, looking == nil else { return }
        // Once for many frames: what has gone is told when the pages are at rest.
        let look = DispatchWorkItem { [weak self] in
            self?.looking = nil
            self?.tellGone()
        }
        looking = look
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.3, execute: look)
    }

    private var looking: DispatchWorkItem?

    private func found() -> Known {
        let found = known ?? Known(canvas.objects())
        known = found
        return found
    }

    func object(_ id: UInt64) -> EditorObject? {
        let found = found()
        return found.places[id].map { found.objects[$0] }
    }

    fileprivate func place(of page: UInt32) -> CGRect {
        if let there = view.frameShown?.pages.first(where: { $0.page == page }) { return there.place.cgRect }
        let found = found()
        return (found.pages[page] ?? []).map { found.objects[$0].place.cgRect }.reduce(CGRect.null) { $0.union($1) }
    }

    /// Those in sight, and those with something added.
    func pages() -> [NSAccessibilityElement] {
        let numbers = Set((view.frameShown?.pages ?? []).map(\.page)).union(found().pages.keys).sorted()
        sheets = sheets.filter { numbers.contains($0.key) }
        let count = Int(canvas.pageCount())
        return numbers.map { page in
            let sheet = sheet(page)
            sheet.setAccessibilityLabel(text("app.editor.page-of", number(Int(page) + 1), number(count)))
            return sheet
        }
    }

    private func sheet(_ page: UInt32) -> SpokenSheet {
        let sheet = sheets[page] ?? SpokenSheet(view, page: page)
        sheets[page] = sheet
        return sheet
    }

    /// What is on a page, in the order in which it is read.
    fileprivate func inside(_ page: UInt32) -> [SpokenObject] {
        let found = found()
        return (found.pages[page] ?? []).map { element(found.objects[$0]) }
    }

    private func element(_ object: EditorObject) -> SpokenObject {
        let known = objects[object.id]
        let element = known.flatMap { ($0 is SpokenText) == object.isWriting ? $0 : nil }
            ?? (object.isWriting ? SpokenText(view) : SpokenObject(view))
        objects[object.id] = element
        element.show(object, in: sheet(object.page))
        return element
    }

    /// The same text with other letters, or with the caret elsewhere: who listens asks for what they need. False when the
    /// text is not known yet.
    func followLetters(_ change: CanvasView.Written) -> Bool {
        guard spoken != nil || isOld, let focusedObject, let element = objects[focusedObject] as? SpokenText else { return false }
        (spoken, isOld) = (nil, true)
        if change == .text { tell(element, .valueChanged) }
        tell(element, .selectedTextChanged)
        return true
    }

    /// The text being written, or its selection, has changed.
    func followText(_ typing: EditorTyping) {
        let isNew = isOld ? true : spoken.map { $0 != typing } ?? false
        let hasOtherLetters = isOld || spoken?.text != typing.text
        (spoken, isOld) = (typing, false)
        guard isNew, let element = focused() else { return }
        if hasOtherLetters { tell(element, .valueChanged) }
        tell(element, .selectedTextChanged)
    }

    private var spoken: EditorTyping?
    /// Letters came after `spoken`.
    private var isOld = false

    /// What is being written comes before what is selected.
    func focused() -> SpokenObject? {
        let found = found().objects
        return (found.first { $0.isWriting } ?? found.first { $0.isSelected }).map(element)
    }

    func element(at point: NSPoint) -> Any? {
        guard let window = view.window else { return nil }
        let at = view.convert(window.convertPoint(fromScreen: point), from: nil)
        // The one in front is the last. What was added is over the document, and comes before it in the list.
        let there = found().objects.filter { $0.place.cgRect.contains(at) }
        if let object = there.last(where: \.isAdded) ?? there.last { return element(object) }
        return pages().first { $0.accessibilityFrame().contains(point) }
    }

    /// The images, one after the other, for who does not want to go through every line.
    func rotors() -> [NSAccessibilityCustomRotor] {
        rotor = rotor ?? NSAccessibilityCustomRotor(rotorType: .image, itemSearchDelegate: images)
        return [rotor!]
    }

    private var rotor: NSAccessibilityCustomRotor?
    private lazy var images = SpokenImages(self)

    /// The next one after an element, or before it. From the start, or from the end, when it is nobody's.
    fileprivate func image(after current: Any?, isForward: Bool, called words: String) -> SpokenObject? {
        let all = found().objects
        let here = (current as? SpokenObject).flatMap { found().places[$0.object.id] }
        let isIt = { (object: EditorObject) in
            object.role == .image && (words.isEmpty || object.name.localizedCaseInsensitiveContains(words))
        }
        let next = isForward ? all[(here.map { $0 + 1 } ?? 0)...].first(where: isIt) : all[..<(here ?? all.count)].last(where: isIt)
        return next.map(element)
    }

    private func tellGone() {
        // While a text is written nothing goes away, and the list is long.
        guard !objects.isEmpty, !canvas.isWriting() else { return }
        let found = found()
        for (id, element) in objects where found.places[id] == nil {
            tell(element, .uiElementDestroyed)
            objects[id] = nil
        }
    }

    /// Takes who listens to what has just been selected.
    func follow() {
        let selected = Selected(objects: canvas.selected(), isWriting: canvas.isWriting(), hasLetters: canvas.selectedSpan() != nil)
        guard selected != before else { return }
        before = selected
        guard isHeard else {
            // Whoever comes later asks what has the focus.
            tell(view, .focusedUIElementChanged)
            return
        }
        tellGone()
        let now = focused()
        guard now?.object.id != focusedObject || now is SpokenText != wasText else { return }
        (focusedObject, wasText, isOld) = (now?.object.id, now is SpokenText, false)
        // With nothing selected who listens is back on the pages.
        tell(now ?? view, .focusedUIElementChanged)
    }

    private var wasText = false
}

private final class SpokenImages: NSObject, @preconcurrency NSAccessibilityCustomRotorItemSearchDelegate {
    private unowned let pages: SpokenPages

    init(_ pages: SpokenPages) { self.pages = pages }

    @MainActor
    func rotor(
        _ rotor: NSAccessibilityCustomRotor, resultFor search: NSAccessibilityCustomRotor.SearchParameters
    ) -> NSAccessibilityCustomRotor.ItemResult? {
        let found = pages.image(
            after: search.currentItem?.targetElement, isForward: search.searchDirection == .next, called: search.filterString)
        return found.map { NSAccessibilityCustomRotor.ItemResult(targetElement: $0) }
    }
}

extension EditorObject {
    /// And not something that was already in the document.
    var isAdded: Bool { ![.line, .picture, .pagePicture].contains(kind) }

    var role: NSAccessibility.Role {
        switch kind {
        case .image, .picture, .pagePicture, .signature: .image
        case .line: .staticText
        case .text, .shape, .drawing, .highlight: .layoutItem
        }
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
        setAccessibilityRole(.group)
        setAccessibilityParent(view)
    }

    override func accessibilityFrame() -> NSRect { view.onScreen(view.spoken.place(of: page)) }
    override func accessibilityChildren() -> [Any]? { view.spoken.inside(page) }
}

/// Something on a page: added to it, or a line or an image of the document.
@MainActor
class SpokenObject: NSAccessibilityElement, @preconcurrency NSAccessibilityElementProtocol {
    unowned let view: CanvasView
    private(set) var object = EditorObject(
        id: 0, kind: .text, page: 0, name: "", place: EditorRect(left: 0, top: 0, right: 0, bottom: 0), isSelected: false, isWriting: false,
        isCovered: false)

    init(_ view: CanvasView) {
        self.view = view
        super.init()
    }

    func show(_ object: EditorObject, in sheet: NSAccessibilityElement) {
        if self.object.id == 0 { setAccessibilityRole(object.role) }
        self.object = object
        setAccessibilityParent(sheet)
    }

    override func accessibilityIdentifier() -> String { "\(object.id)" }
    override func accessibilityLabel() -> String? { (now ?? object).name }
    override func accessibilityHelp() -> String? { now?.isCovered == true ? text("app.editor.covered") : nil }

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
    override func accessibilityCustomActions() -> [NSAccessibilityCustomAction]? {
        let canvas = view.workspace.canvas!
        // What was in the document stays at its height among the others. What cannot be done with it is told.
        let commands: [EditorCommand] =
            switch object.kind {
            case .line: [.copy, .delete]
            case .picture, .pagePicture: [.replaceImage, .copy, .delete, .turn(degrees: -90), .turn(degrees: 90)]
            default: [
                .delete, .duplicate, .arrange(order: .front), .arrange(order: .forward), .arrange(order: .backward),
                .arrange(order: .back), .turn(degrees: -90), .turn(degrees: 90),
            ]
            }
        return commands.compactMap { command in
            guard let item = canvas.item(command: command) else { return nil }
            return NSAccessibilityCustomAction(name: item.label) { [weak self] in
                guard let self else { return false }
                self.focus()
                let isPossible = self.view.workspace.canvas.can(command: command)
                self.view.run(command)
                return isPossible
            }
        }
    }
}

/// The text being written, as a field of any program: what it says, what is selected, its lines and where they are.
@MainActor
final class SpokenText: SpokenObject {
    override init(_ view: CanvasView) {
        super.init(view)
    }

    override func show(_ object: EditorObject, in sheet: NSAccessibilityElement) {
        super.show(object, in: sheet)
        setAccessibilityRole(object.kind == .line ? .textField : .textArea)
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
