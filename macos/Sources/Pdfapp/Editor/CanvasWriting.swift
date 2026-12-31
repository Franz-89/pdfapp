import AppKit
import PdfappCore

/// Writing in a text. The letters come from the input methods of the system, which ask where the text is and say what
/// to change; the text itself, its caret and its lines are of the editor.
extension CanvasView: @preconcurrency NSTextInputClient {
    private var canvas: Canvas { workspace.canvas }

    /// Only while a text is written: otherwise the keys are commands, and no window with letters has to come.
    override var inputContext: NSTextInputContext? { canvas.isWriting() ? super.inputContext : nil }

    /// Something that the input method does not know, such as a click elsewhere, has ended a composition. To look at
    /// after every call.
    func finishInputMethod() {
        guard canvas.mustFinishInputMethod() else { return }
        // Also when the text is no longer being written, and there is no context for a new one.
        super.inputContext?.discardMarkedText()
        workspace.edit { $0.inputMethodFinished() }
    }

    /// A key while writing: first to the system, which knows accents, other alphabets and the habits of the person.
    func write(_ event: NSEvent) {
        interpretKeyEvents([event])
    }

    enum Written { case text, caret }

    /// Something done while writing, which cannot be about anything but this text.
    private func write(_ change: Written = .text, _ command: (Canvas) -> Void) {
        writtenNow = canvas.isWriting() ? change : nil
        defer { writtenNow = nil }
        workspace.edit(command)
    }

    // MARK: What the input method writes

    func insertText(_ string: Any, replacementRange: NSRange) {
        guard let text = Self.plain(string) else { return }
        isTaking = false
        write { $0.replaceText(new: text, range: EditorSpan(replacementRange)) }
    }

    func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        guard let text = Self.plain(string) else { return }
        let end = UInt32(text.utf16.count)
        write {
            $0.compose(
                new: text, selected: EditorSpan(selectedRange) ?? EditorSpan(start: end, end: end),
                range: EditorSpan(replacementRange))
        }
    }

    func unmarkText() {
        // It is the system that ends it, and it knows.
        workspace.edit {
            $0.confirm()
            $0.inputMethodFinished()
        }
    }

    private static func plain(_ string: Any) -> String? {
        (string as? NSAttributedString)?.string ?? string as? String
    }

    // MARK: What it asks

    func isInMarkedText(_ at: EditorPoint) -> Bool {
        guard let marked = canvas.markedSpan() else { return false }
        return canvas.textQuads(span: marked).contains { $0.bounds.contains(at.cgPoint) }
    }

    func hasMarkedText() -> Bool { canvas.isComposing() }

    func markedRange() -> NSRange { canvas.markedSpan()?.range ?? NSRange(location: NSNotFound, length: 0) }

    func selectedRange() -> NSRange { canvas.selectedSpan()?.range ?? NSRange(location: NSNotFound, length: 0) }

    func validAttributesForMarkedText() -> [NSAttributedString.Key] { [] }

    func attributedSubstring(forProposedRange range: NSRange, actualRange: NSRangePointer?) -> NSAttributedString? {
        guard let typing = canvas.typing() else { return nil }
        let text = typing.text as NSString
        let inside = NSIntersectionRange(range, NSRange(location: 0, length: text.length))
        guard range.location != NSNotFound, inside.length > 0 || range.length == 0 else { return nil }
        let whole = text.rangeOfComposedCharacterSequences(for: inside)
        actualRange?.pointee = whole
        return NSAttributedString(string: text.substring(with: whole), attributes: typing.attributes(zoom: scale))
    }

    private var scale: CGFloat { frameShown?.zoom ?? 1 }

    /// For the window with the letters to choose from, and for the accents of a key held down.
    func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer?) -> NSRect {
        guard let window, let span = EditorSpan(range), let first = canvas.textQuads(span: span).first else { return .zero }
        // The rest is on other lines, and has rectangles of its own.
        let line = canvas.textLines().map(\.range).last { $0.location <= range.location }
        let there = line.map { NSIntersectionRange($0, range) } ?? range
        actualRange?.pointee = there.length > 0 ? there : NSRange(location: range.location, length: 0)
        return window.convertToScreen(convert(first.bounds, to: nil))
    }

    func characterIndex(for point: NSPoint) -> Int {
        guard let window else { return NSNotFound }
        let at = convert(window.convertPoint(fromScreen: point), from: nil)
        return canvas.textAt(at: EditorPoint(at)).map(Int.init) ?? NSNotFound
    }

    // MARK: The commands of the keys

    /// The keys of a text on a Mac, also those that the person has changed: each name is the one of AppKit.
    private static let motions: [String: EditorMotion] = [
        "moveLeft:": .left, "moveBackward:": .left, "moveRight:": .right, "moveForward:": .right,
        "moveUp:": .up, "moveDown:": .down,
        "moveWordLeft:": .wordLeft, "moveWordBackward:": .wordLeft,
        "moveWordRight:": .wordRight, "moveWordForward:": .wordRight,
        "moveToBeginningOfLine:": .lineStart, "moveToLeftEndOfLine:": .lineStart,
        "moveToEndOfLine:": .lineEnd, "moveToRightEndOfLine:": .lineEnd,
        "moveToBeginningOfParagraph:": .paragraphStart, "moveParagraphBackward:": .paragraphStart,
        "moveToEndOfParagraph:": .paragraphEnd, "moveParagraphForward:": .paragraphEnd,
        "moveToBeginningOfDocument:": .textStart, "moveToEndOfDocument:": .textEnd,
    ]

    private static let deletions: [String: EditorMotion] = [
        "deleteBackward:": .left, "deleteBackwardByDecomposingPreviousCharacter:": .left, "deleteForward:": .right,
        "deleteWordBackward:": .wordLeft, "deleteWordForward:": .wordRight,
        "deleteToBeginningOfLine:": .lineStart, "deleteToEndOfLine:": .lineEnd,
        "deleteToBeginningOfParagraph:": .paragraphStart, "deleteToEndOfParagraph:": .paragraphEnd,
    ]

    private static let writings = [
        "insertNewline:": "\n", "insertLineBreak:": "\n", "insertParagraphSeparator:": "\n",
        "insertNewlineIgnoringFieldEditor:": "\n", "insertTab:": "\t", "insertTabIgnoringFieldEditor:": "\t",
    ]

    override func doCommand(by selector: Selector) {
        guard canvas.isWriting() else { return super.doCommand(by: selector) }
        let name = NSStringFromSelector(selector)
        let extending = "AndModifySelection:"
        let goesOn = isTaking
        isTaking = false
        if let motion = Self.motions[name] {
            write(.caret) { $0.go(motion: motion, extend: false) }
        } else if name.hasSuffix(extending), let motion = Self.motions[name.dropLast(extending.count) + ":"] {
            write(.caret) { $0.go(motion: motion, extend: true) }
        } else if let motion = Self.deletions[name] {
            let before = canvas.typing()?.text as NSString?
            write { $0.deleteTo(motion: motion) }
            if name.hasPrefix("deleteTo") { keep(from: before, goesOn: goesOn, isBefore: name.contains("Beginning")) }
        } else if name == "yank:" {
            if let taken = Self.taken { write { $0.replaceText(new: taken, range: nil) } }
        } else if name == "transpose:" {
            transpose()
        } else if let text = Self.writings[name] {
            write { $0.replaceText(new: text, range: nil) }
        } else if name == "cancelOperation:" || name == "cancel:" {
            run(.escape)
        } else if name == "selectAll:" {
            run(.selectAll)
        } else if let key = Self.pages[name] {
            _ = pressed(key, EditorHeld(shift: name.hasSuffix(extending), primary: false, alt: false))
        }
        // The others do nothing and make no noise.
    }

    /// What ⌃K took away last, in any window: ⌃Y puts it back somewhere else. It is not the clipboard. Pressed several
    /// times with nothing else in between, it is all of it.
    private static var taken: String?

    private func keep(from before: NSString?, goesOn: Bool, isBefore: Bool) {
        isTaking = true
        guard let before, let now = canvas.typing() else { return }
        let gone = before.length - now.text.utf16.count
        let start = Int(now.selection.start)
        guard gone > 0, start + gone <= before.length else { return }
        let piece = before.substring(with: NSRange(location: start, length: gone))
        let old = goesOn ? Self.taken ?? "" : ""
        Self.taken = isBefore ? piece + old : old + piece
    }

    /// The letters on the two sides of the caret change places, and the caret goes after them. At the end of a line, the
    /// two before it.
    private func transpose() {
        guard let typing = canvas.typing(), typing.marked == nil, typing.selection.start == typing.selection.end else { return }
        let text = typing.text as NSString
        let caret = Int(typing.selection.start)
        let isAtEnd = caret == text.length || text.substring(with: NSRange(location: caret, length: 1)) == "\n"
        let end = isAtEnd ? caret : NSMaxRange(text.rangeOfComposedCharacterSequence(at: caret))
        guard end > 0 else { return }
        let second = text.rangeOfComposedCharacterSequence(at: end - 1)
        guard second.location > 0 else { return }
        let first = text.rangeOfComposedCharacterSequence(at: second.location - 1)
        let (one, other) = (text.substring(with: first), text.substring(with: second))
        guard one != "\n", other != "\n" else { return }
        let both = NSUnionRange(first, second)
        write { $0.replaceText(new: other + one, range: EditorSpan(both)) }
    }

    private static let pages: [String: EditorKey] = [
        "scrollPageUp:": .pageUp, "pageUp:": .pageUp, "scrollPageDown:": .pageDown, "pageDown:": .pageDown,
        "pageUpAndModifySelection:": .pageUp, "pageDownAndModifySelection:": .pageDown,
        // What the keys Home and End are called: what they do in a text is a rule of the editor.
        "scrollToBeginningOfDocument:": .home, "scrollToEndOfDocument:": .end,
    ]

    // MARK: Looking a word up

    /// The word under the pointer, or what is selected when the pointer is on it, and where its letters stand.
    func wordToLookUp(at place: EditorPoint) -> (words: NSAttributedString, baseline: NSPoint)? {
        guard let typing = canvas.typing(), let index = canvas.textAt(at: place).map(Int.init), typing.text.utf16.count > 0 else { return nil }
        let whole = NSAttributedString(string: typing.text, attributes: typing.attributes(zoom: scale))
        let chosen = typing.selection.range
        let isOnChosen = chosen.length > 0 && canvas.textQuads(span: typing.selection).contains { $0.bounds.contains(place.cgPoint) }
        let range = isOnChosen ? chosen : whole.doubleClick(at: min(index, whole.length - 1))
        guard let span = EditorSpan(range), let there = canvas.textQuads(span: span).first?.bounds, there.contains(place.cgPoint) else { return nil }
        let words = whole.attributedSubstring(from: range)
        guard !words.string.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return nil }
        let below = (words.attribute(.font, at: 0, effectiveRange: nil) as? NSFont).map { -$0.descender } ?? 0
        return (words, NSPoint(x: there.minX, y: there.maxY - below))
    }

    /// A strong press, or a tap with three fingers.
    override func quickLook(with event: NSEvent) {
        guard let found = wordToLookUp(at: place(event)) else { return super.quickLook(with: event) }
        // The definition is in a window of the system.
        if !Unseen.isOn { showDefinition(for: found.words, at: found.baseline) }
    }

    // MARK: Services

    override func validRequestor(
        forSendType send: NSPasteboard.PasteboardType?, returnType back: NSPasteboard.PasteboardType?
    ) -> Any? {
        let isText = { (type: NSPasteboard.PasteboardType?) in type == nil || type == .string }
        guard let typing = canvas.typing(), isText(send), isText(back), send == nil || typing.selection.start < typing.selection.end
        else { return super.validRequestor(forSendType: send, returnType: back) }
        return self
    }
}

extension CanvasView: @preconcurrency NSServicesMenuRequestor {
    func writeSelection(to board: NSPasteboard, types: [NSPasteboard.PasteboardType]) -> Bool {
        guard let text = workspace.edit({ $0.copyText() }) else { return false }
        board.declareTypes([.string], owner: nil)
        return board.setString(text, forType: .string)
    }

    func readSelection(from board: NSPasteboard) -> Bool {
        guard workspace.canvas.isWriting(), let text = board.string(forType: .string) else { return false }
        workspace.edit { $0.pasteText(text: text) }
        return true
    }
}

extension EditorSpan {
    /// `nil` is `NSNotFound`: no part of the text.
    init?(_ range: NSRange) {
        guard range.location != NSNotFound, range.location >= 0, range.location <= Int32.max, range.length <= Int32.max else { return nil }
        self.init(start: UInt32(range.location), end: UInt32(range.location + range.length))
    }

    var range: NSRange { NSRange(location: Int(start), length: Int(end - start)) }
}

extension EditorTyping {
    /// For who asks what the text looks like, such as the dictionary and a screen reader. The font is one of the system
    /// with the same widths.
    func attributes(zoom: CGFloat = 1) -> [NSAttributedString.Key: Any] {
        let names: [EditorFamily: String] = [.sans: "Arial", .serif: "Times New Roman", .mono: "Courier New"]
        let size = CGFloat(self.size) * zoom
        var font = NSFont(name: names[self.font.family]!, size: size) ?? .systemFont(ofSize: size)
        if self.font.bold { font = NSFontManager.shared.convert(font, toHaveTrait: .boldFontMask) }
        if self.font.italic { font = NSFontManager.shared.convert(font, toHaveTrait: .italicFontMask) }
        return [.font: font, .foregroundColor: NSColor(cgColor: color.cgColor) ?? .black]
    }
}

extension EditorQuad {
    /// The upright box around it.
    var bounds: CGRect {
        let (xs, ys) = (points.map(\.x), points.map(\.y))
        return CGRect(x: xs.min()!, y: ys.min()!, width: xs.max()! - xs.min()!, height: ys.max()! - ys.min()!)
    }
}

/// The caret of a text, which can be slanted. It blinks as the system does.
@MainActor
final class CaretLayer {
    let layer = CAShapeLayer()
    private var line: EditorLine?

    init() {
        layer.anchorPoint = .zero
        layer.lineWidth = 1
        layer.isHidden = true
    }

    /// `isAwake` is whether the keys come here.
    func show(_ line: EditorLine?, color: CGColor, isAwake: Bool) {
        let line = isAwake ? line : nil
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        layer.isHidden = line == nil
        layer.strokeColor = color
        guard line != self.line else { return }
        self.line = line
        guard let line else { return layer.removeAllAnimations() }
        let path = CGMutablePath()
        path.addLines(between: [line.from.cgPoint, line.to.cgPoint])
        layer.path = path
        // From the start: after a change it is there.
        layer.add(Self.blink, forKey: "blink")
    }

    private static var blink: CAAnimation {
        func milliseconds(_ key: String, _ usual: Double) -> Double {
            (UserDefaults.standard.object(forKey: key) as? NSNumber)?.doubleValue ?? usual
        }
        let on = milliseconds("NSTextInsertionPointBlinkPeriodOn", 567)
        let off = milliseconds("NSTextInsertionPointBlinkPeriodOff", 567)
        let blink = CAKeyframeAnimation(keyPath: "opacity")
        blink.values = [1, 0]
        blink.keyTimes = [0, NSNumber(value: on / max(on + off, 1)), 1]
        blink.calculationMode = .discrete
        blink.duration = (on + off) / 1000
        blink.repeatCount = .infinity
        return blink
    }
}
