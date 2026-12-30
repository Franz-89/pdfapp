import AppKit
import PdfappCore

/// The pages and what was added to them, for VoiceOver and the other programs that read the screen: the canvas is one
/// view, and there is nothing in it that they can find by themselves.
@MainActor
final class SpokenPages {
    private unowned let view: CanvasView
    /// The same object is always the same element, or who is listening would lose their place.
    private var objects: [UInt64: SpokenObject] = [:]
    private var sheets: [UInt32: NSAccessibilityElement] = [:]
    private var focusedObject: UInt64?

    init(_ view: CanvasView) { self.view = view }

    private var canvas: Canvas { view.workspace.canvas }

    /// Those in sight, and those with something added.
    func pages() -> [NSAccessibilityElement] {
        let found = canvas.objects()
        objects = objects.filter { id, _ in found.contains { $0.id == id } }
        let places = Dictionary(uniqueKeysWithValues: (view.frameShown?.pages ?? []).map { ($0.page, $0.place.cgRect) })
        let count = Int(canvas.pageCount())
        let numbers = Set(places.keys).union(found.map(\.page)).sorted()
        sheets = sheets.filter { numbers.contains($0.key) }
        return numbers.map { page in
            let sheet = sheets[page] ?? NSAccessibilityElement()
            sheets[page] = sheet
            let inside = found.filter { $0.page == page }.map { element($0, in: sheet) }
            sheet.setAccessibilityRole(.group)
            sheet.setAccessibilityLabel(text("app.editor.page-of", number(Int(page) + 1), number(count)))
            sheet.setAccessibilityParent(view)
            let around = inside.map { $0.object.place.cgRect }.reduce(CGRect.null) { $0.union($1) }
            sheet.setAccessibilityFrame(view.onScreen(places[page] ?? around))
            sheet.setAccessibilityChildren(inside)
            return sheet
        }
    }

    private func element(_ object: EditorObject, in sheet: NSAccessibilityElement) -> SpokenObject {
        let element = objects[object.id] ?? SpokenObject(view)
        objects[object.id] = element
        element.show(object, in: sheet)
        return element
    }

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
        let selected = canvas.objects().filter { $0.isSelected || $0.isWriting }.map(\.id)
        guard selected.first != focusedObject else { return }
        focusedObject = selected.first
        if let element = focused() { NSAccessibility.post(element: element, notification: .focusedUIElementChanged) }
    }
}

extension NSView {
    fileprivate func onScreen(_ rect: CGRect) -> NSRect {
        guard !rect.isNull, let window else { return .zero }
        return window.convertToScreen(convert(rect, to: nil))
    }
}

/// Something added to a page.
@MainActor
final class SpokenObject: NSAccessibilityElement {
    private unowned let view: CanvasView
    private(set) var object = EditorObject(
        id: 0, page: 0, name: "", place: EditorRect(left: 0, top: 0, right: 0, bottom: 0), isSelected: false, isWriting: false,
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
        setAccessibilityFrame(view.onScreen(object.place.cgRect))
        setAccessibilitySelected(object.isSelected)
        setAccessibilityCustomActions(actions())
    }

    private func focus() {
        view.window?.makeFirstResponder(view)
        view.workspace.edit { _ = $0.focus(id: object.id) }
    }

    override func isAccessibilityFocused() -> Bool { object.isSelected || object.isWriting }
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
