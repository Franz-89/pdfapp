import AppKit
import CoreText

@_silgen_name("trial") func trial(_ handle: UnsafeMutableRawPointer?, _ command: UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar>
@_silgen_name("trial_free") func trialFree(_ text: UnsafeMutablePointer<CChar>)

typealias JSON = [String: Any]
func call(_ handle: UnsafeMutableRawPointer?, _ command: JSON) -> Any {
    let data = try! JSONSerialization.data(withJSONObject: command)
    let answer = String(data: data, encoding: .utf8)!.withCString { trial(handle, $0) }
    defer { trialFree(answer) }
    return try! JSONSerialization.jsonObject(with: Data(bytes: answer, count: strlen(answer)), options: .fragmentsAllowed)
}

struct Laid {
    struct L { var start, end: Int; var top, baseline, bottom: Double; var glyphs: [(glyph: UInt16, index: Int, x: Double, y: Double)] }
    var lines: [L]; var missing: String; var width, height: Double
    init(_ j: JSON) {
        missing = j["missing"] as! String; width = j["width"] as! Double; height = j["height"] as! Double
        lines = (j["lines"] as! [JSON]).map { l in
            L(start: l["start"] as! Int, end: l["end"] as! Int, top: l["top"] as! Double, baseline: l["baseline"] as! Double, bottom: l["bottom"] as! Double,
              glyphs: (l["glyphs"] as! [[Any]]).map { (UInt16(($0[0] as! NSNumber).intValue), ($0[1] as! NSNumber).intValue, ($0[2] as! NSNumber).doubleValue, ($0[3] as! NSNumber).doubleValue) })
        }
    }
}

let descriptor: CTFontDescriptor = {
    let data = try! Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1]))
    return (CTFontManagerCreateFontDescriptorsFromData(data as CFData) as! [CTFontDescriptor])[0]
}()
func font(_ size: Double) -> NSFont { CTFontCreateWithFontDescriptor(descriptor, size, nil) as NSFont }
func f(_ x: Double, _ n: Int = 3) -> String { String(format: "%.\(n)f", x) }

/// Our own box: drawing, caret and rules from Rust; the system only gives text.
final class PageText: NSView, NSTextInputClient {
    var handle: UnsafeMutableRawPointer!
    var state: JSON = [:]
    var zoom = 1.0, size: Double, turn = 0.0
    var origin = NSPoint(x: 40, y: 40)
    var asked: [String] = []
    init(size: Double, width: Double, frame: NSRect) {
        self.size = size
        super.init(frame: frame)
        handle = UnsafeMutableRawPointer(bitPattern: call(nil, ["do": "new", "size": size, "width": width]) as! Int)
        run(["do": ""])
    }
    required init?(coder: NSCoder) { fatalError() }
    @discardableResult func run(_ c: JSON) -> Any {
        let answer = call(handle, c)
        if let s = answer as? JSON {
            state = s; needsDisplay = true
            inputContext?.invalidateCharacterCoordinates()
        }
        return answer
    }
    var text: String { state["text"] as! String }
    var laid: Laid { Laid(state["layout"] as! JSON) }
    func pair(_ name: String) -> NSRange? { (state[name] as? [Int]).map { NSRange(location: $0[0], length: $0[1] - $0[0]) } }

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }
    override func becomeFirstResponder() -> Bool { true }
    /// From the box, in points, to the view: zoom and turn.
    var toView: CGAffineTransform { CGAffineTransform(translationX: origin.x, y: origin.y).rotated(by: turn * .pi / 180).scaledBy(x: zoom, y: zoom) }

    override func draw(_ dirty: NSRect) {
        let c = NSGraphicsContext.current!.cgContext
        c.saveGState(); c.concatenate(toView)
        if let s = pair("selection"), s.length > 0 {
            c.setFillColor(NSColor.selectedTextBackgroundColor.cgColor)
            for r in rects(s) { c.fill(r) }
        }
        let ct = font(size) as CTFont
        c.setFillColor(.black)
        for line in laid.lines { for g in line.glyphs {
            guard let path = CTFontCreatePathForGlyph(ct, g.glyph, nil) else { continue }
            c.saveGState(); c.translateBy(x: g.x, y: g.y); c.scaleBy(x: 1, y: -1); c.addPath(path); c.fillPath(); c.restoreGState()
        } }
        if let m = pair("marked") { for r in rects(m) { c.fill(CGRect(x: r.minX, y: r.maxY - 1, width: r.width, height: 0.7)) } }
        let k = state["caret"] as! [Double]
        if pair("selection")!.length == 0 { c.fill(CGRect(x: k[0], y: k[1], width: 1 / zoom, height: k[2] - k[1])) }
        c.restoreGState()
    }
    func rects(_ r: NSRange) -> [CGRect] {
        (call(handle, ["do": "rects", "from": r.location, "to": r.upperBound]) as! [[Double]]).map { CGRect(x: $0[0], y: $0[1], width: $0[2] - $0[0], height: $0[3] - $0[1]) }
    }
    func inBox(_ p: NSPoint) -> CGPoint { p.applying(toView.inverted()) }

    // Keyboard
    override func keyDown(with e: NSEvent) { interpretKeyEvents([e]) }
    override func doCommand(by s: Selector) {
        asked.append(NSStringFromSelector(s))
        var name = NSStringFromSelector(s)
        let extend = name.hasSuffix("AndModifySelection:")
        name = name.replacingOccurrences(of: "AndModifySelection:", with: ":")
        let motions = ["moveLeft:": "Left", "moveRight:": "Right", "moveWordLeft:": "WordLeft", "moveWordRight:": "WordRight", "moveBackward:": "Left", "moveForward:": "Right",
            "moveUp:": "Up", "moveDown:": "Down", "moveToLeftEndOfLine:": "LineStart", "moveToRightEndOfLine:": "LineEnd", "moveToBeginningOfLine:": "LineStart", "moveToEndOfLine:": "LineEnd",
            "moveToBeginningOfDocument:": "TextStart", "moveToEndOfDocument:": "TextEnd"]
        let deletes = ["deleteBackward:": "Left", "deleteForward:": "Right", "deleteWordBackward:": "WordLeft", "deleteWordForward:": "WordRight", "deleteToBeginningOfLine:": "LineStart"]
        if let m = motions[name] { run(["do": "go", "motion": m, "extend": extend]) }
        else if let d = deletes[name] { run(["do": "delete", "motion": d]) }
        else if name == "insertNewline:" { run(["do": "insert", "text": "\n"]) }
        else if name == "insertTab:" { run(["do": "insert", "text": "\t"]) }
    }
    @objc override func selectAll(_ s: Any?) { run(["do": "all"]) }
    @objc func undo(_ s: Any?) { run(["do": "undo"]) }
    @objc func redo(_ s: Any?) { run(["do": "redo"]) }
    func paste(from board: NSPasteboard) { if let s = board.string(forType: .string) { run(["do": "insert", "text": s]) } }

    override func mouseDown(with e: NSEvent) {
        if inputContext?.handleEvent(e) == true { return }
        let p = inBox(convert(e.locationInWindow, from: nil))
        run(["do": "press", "x": p.x, "y": p.y, "clicks": e.clickCount, "extend": e.modifierFlags.contains(.shift)])
    }
    override func mouseDragged(with e: NSEvent) {
        let p = inBox(convert(e.locationInWindow, from: nil))
        run(["do": "press", "x": p.x, "y": p.y, "clicks": 1, "extend": true])
    }

    // NSTextInputClient
    private func string(_ s: Any) -> String { (s as? NSAttributedString)?.string ?? s as! String }
    func insertText(_ s: Any, replacementRange r: NSRange) {
        var c: JSON = ["do": "insert", "text": string(s)]
        if r.location != NSNotFound { c["from"] = r.location; c["to"] = r.upperBound }
        run(c)
    }
    func setMarkedText(_ s: Any, selectedRange a: NSRange, replacementRange r: NSRange) {
        var c: JSON = ["do": "mark", "text": string(s), "a": a.location, "b": a.upperBound]
        if r.location != NSNotFound { c["from"] = r.location; c["to"] = r.upperBound }
        run(c)
    }
    func unmarkText() { run(["do": "unmark"]) }
    func selectedRange() -> NSRange { pair("selection")! }
    func markedRange() -> NSRange { pair("marked") ?? NSRange(location: NSNotFound, length: 0) }
    func hasMarkedText() -> Bool { pair("marked") != nil }
    func attributedSubstring(forProposedRange r: NSRange, actualRange: NSRangePointer?) -> NSAttributedString? {
        let n = text as NSString
        let r = NSIntersectionRange(r, NSRange(location: 0, length: n.length))
        actualRange?.pointee = r
        return NSAttributedString(string: n.substring(with: r), attributes: [.font: font(size * zoom)])
    }
    func validAttributesForMarkedText() -> [NSAttributedString.Key] { [.underlineStyle] }
    func firstRect(forCharacterRange r: NSRange, actualRange: NSRangePointer?) -> NSRect {
        asked.append("firstRect")
        let box = rects(r).first ?? { let k = state["caret"] as! [Double]; return CGRect(x: k[0], y: k[1], width: 0, height: k[2] - k[1]) }()
        return window!.convertToScreen(convert(box.applying(toView), to: nil))
    }
    func characterIndex(for p: NSPoint) -> Int {
        let q = inBox(convert(window!.convertPoint(fromScreen: p), from: nil))
        return call(handle, ["do": "index", "x": q.x, "y": q.y]) as! Int
    }

    // VoiceOver: what NSTextView says too.
    override func isAccessibilityElement() -> Bool { true }
    override func accessibilityRole() -> NSAccessibility.Role? { .textArea }
    override func accessibilityValue() -> Any? { text }
    override func accessibilityNumberOfCharacters() -> Int { (text as NSString).length }
    override func accessibilitySelectedText() -> String? { (text as NSString).substring(with: selectedRange()) }
    override func accessibilitySelectedTextRange() -> NSRange { selectedRange() }
    override func setAccessibilitySelectedTextRange(_ r: NSRange) { run(["do": "select", "from": r.location, "to": r.upperBound]) }
    override func accessibilityInsertionPointLineNumber() -> Int { Int((state["caret"] as! [Double])[3]) }
    override func accessibilityLine(for i: Int) -> Int { max(0, (laid.lines.firstIndex { $0.start > i } ?? laid.lines.count) - 1) }
    override func accessibilityRange(forLine n: Int) -> NSRange { let l = laid.lines[n]; return NSRange(location: l.start, length: l.end - l.start) }
    override func accessibilityString(for r: NSRange) -> String? { (text as NSString).substring(with: r) }
    override func accessibilityFrame(for r: NSRange) -> NSRect { firstRect(forCharacterRange: r, actualRange: nil) }
    override func accessibilityRange(for p: NSPoint) -> NSRange { (text as NSString).rangeOfComposedCharacterSequence(at: min(characterIndex(for: p), (text as NSString).length - 1)) }
    override func accessibilityVisibleCharacterRange() -> NSRange { NSRange(location: 0, length: (text as NSString).length) }
}
