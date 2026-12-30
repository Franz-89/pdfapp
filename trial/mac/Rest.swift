import AppKit

@MainActor func key(_ s: String, _ code: UInt16, _ flags: NSEvent.ModifierFlags = []) -> NSEvent {
    NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
        characters: s, charactersIgnoringModifiers: s, isARepeat: false, keyCode: code)!
}
@MainActor func mouse(_ type: NSEvent.EventType, _ v: NSView, _ p: NSPoint, clicks: Int = 1, _ flags: NSEvent.ModifierFlags = []) -> NSEvent {
    NSEvent.mouseEvent(with: type, location: v.convert(p, to: nil), modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: clicks, pressure: 1)!
}
let none = NSRange(location: NSNotFound, length: 0)

@MainActor func typing() {
    let a = field(.kit2, "", size: 12, width: 200, zoom: 1); a.frame.size.height = 200
    let b = PageText(size: 12, width: 200, frame: NSRect(x: 0, y: 0, width: 300, height: 200))
    b.origin = .zero
    let clients: [(String, NSView & NSTextInputClient)] = [("A", a), ("B", b)]
    for (name, v) in clients {
        print("\n== typing", name)
        window.contentView!.addSubview(v)
        print("first responder", window.makeFirstResponder(v), "key window", window.isKeyWindow, "input context", v.inputContext != nil)
        func text() -> String { (v as? NSTextView)?.string ?? b.text }
        func say(_ what: String) { print(" ", what, "->", text().debugDescription, "sel", v.selectedRange(), "marked", v.hasMarkedText() ? "\(v.markedRange())" : "-", name == "B" ? "missing \(b.laid.missing.debugDescription)" : "") }
        func clear() { if let t = v as? NSTextView { t.string = "" } else { b.run(["do": "all"]); b.run(["do": "delete", "motion": "Left"]) } }
        v.setMarkedText("`", selectedRange: NSRange(location: 1, length: 0), replacementRange: none); say("dead key `")
        v.insertText("à", replacementRange: none); say("then a")
        v.setMarkedText("˜", selectedRange: NSRange(location: 1, length: 0), replacementRange: none)
        v.insertText("ẽ", replacementRange: none); say("~ then e")
        v.insertText("e", replacementRange: none)
        v.insertText("é", replacementRange: NSRange(location: 2, length: 1)); say("accent popup replaces e")
        if let t = v as? NSTextView { t.undoManager?.undo() } else { b.undo(nil) }
        say("undo")
        clear()
        v.insertText("ciao ", replacementRange: none)
        for s in ["n", "に", "にほ", "にほん"] { v.setMarkedText(s, selectedRange: NSRange(location: s.count, length: 0), replacementRange: none) }
        say("kana")
        v.setMarkedText("日本", selectedRange: NSRange(location: 0, length: 2), replacementRange: none); say("candidate")
        var actual = NSRange()
        let rect = v.firstRect(forCharacterRange: v.markedRange(), actualRange: &actual)
        print("  candidates go under", v.convert(window.convertFromScreen(rect), from: nil))
        _ = picture(v, "mac-\(name)-composition"); window.contentView!.addSubview(v); window.makeFirstResponder(v)
        v.insertText("日本", replacementRange: none); say("confirmed")
        v.insertText("😀👩‍👩‍👧", replacementRange: none); say("emoji")
        v.doCommand(by: #selector(NSResponder.deleteBackward(_:))); say("backspace on a joined emoji")
        v.insertText(" שלום", replacementRange: none); say("hebrew")
        clear()
        // Real key events through the input context: the layout of this computer.
        for (c, k) in [("c", 8), ("i", 34), ("a", 0), ("o", 31), (" ", 49), ("t", 17), ("u", 32)] { v.interpretKeyEvents([key(c, UInt16(k))]) }
        say("key events")
        v.interpretKeyEvents([key("\u{F702}", 123, [.function, .numericPad, .option])]); say("alt left")
        v.interpretKeyEvents([key("\u{F703}", 124, [.function, .numericPad, .option, .shift])]); say("alt shift right")
        v.interpretKeyEvents([key("\u{F702}", 123, [.function, .numericPad, .command])]); say("cmd left")
        v.interpretKeyEvents([key("\u{7F}", 51)]); say("backspace at start")
        if name == "B" { print("  commands", b.asked) }
        clear()
        let board = NSPasteboard(name: .init("pdfapp-trial")); board.clearContents()
        let rich = NSAttributedString(string: "gras\u{2028}setto\r\nx", attributes: [.font: NSFont.boldSystemFont(ofSize: 40), .foregroundColor: NSColor.red])
        board.writeObjects([rich])
        if let t = v as? NSTextView { print("  rich paste taken", t.readSelection(from: board), t.font!.fontName, t.font!.pointSize) } else { b.paste(from: board) }
        say("rich paste"); board.releaseGlobally()
        clear()
        v.insertText("uno due tre quattro cinque sei sette", replacementRange: none)
        let p = NSPoint(x: 30, y: 6)
        for n in 1...3 {
            if name == "A" { window.postEvent(mouse(.leftMouseUp, v, p, clicks: n), atStart: false) }
            v.mouseDown(with: mouse(.leftMouseDown, v, p, clicks: n)); say("\(n) click")
        }
        if name == "A" {
            window.postEvent(mouse(.leftMouseDragged, v, NSPoint(x: 90, y: 6)), atStart: false)
            window.postEvent(mouse(.leftMouseUp, v, NSPoint(x: 90, y: 6)), atStart: false)
            v.mouseDown(with: mouse(.leftMouseDown, v, p))
        } else {
            v.mouseDown(with: mouse(.leftMouseDown, v, p)); v.mouseDragged(with: mouse(.leftMouseDragged, v, NSPoint(x: 90, y: 6)))
        }
        say("drag")
        _ = picture(v, "mac-\(name)-selection")
        v.removeFromSuperview()
    }
}

@MainActor func words() {
    print("\n== where words stop")
    let text = (call(nil, ["do": "cases"]) as! JSON)["sweep"].map { ($0 as! JSON)["text"] as! String }! + " don't 3,14 a_b x-y"
    let a = field(.kit2, text, size: 11, width: 5000, zoom: 1)
    let b = PageText(size: 11, width: 5000, frame: NSRect(x: 0, y: 0, width: 5000, height: 100)); b.run(["do": "insert", "text": text])
    let n = text as NSString
    for (c, start) in [(#selector(NSResponder.moveWordRight(_:)), 0), (#selector(NSResponder.moveWordLeft(_:)), n.length)] {
        func stops(_ v: NSView & NSTextInputClient) -> [Int] {
            if let t = v as? NSTextView { t.setSelectedRange(NSRange(location: start, length: 0)) } else { b.run(["do": "select", "from": start, "to": start]) }
            var all: [Int] = []
            for _ in 0..<200 { v.doCommand(by: c); let at = v.selectedRange().location; if all.last == at { break }; all.append(at) }
            return all
        }
        let x = Set(stops(a)), y = Set(stops(b))
        func show(_ s: Set<Int>) -> [String] { s.sorted().map { n.substring(with: NSRange(location: max(0, $0 - 6), length: min(6, $0))) + "|" + n.substring(with: NSRange(location: $0, length: min(5, n.length - $0))) } }
        print(c, "both", x.intersection(y).count, "only system", show(x.subtracting(y)), "only ours", show(y.subtracting(x)))
    }
}

@MainActor func turned() {
    print("\n== turned boxes and zoom")
    let text = "Perché AVATAR è\nseconda riga"
    for degrees in [0.0, 30, 90] {
        let b = PageText(size: 12, width: 150, frame: NSRect(x: 0, y: 0, width: 420, height: 420))
        b.zoom = 2; b.turn = degrees; b.origin = NSPoint(x: 200, y: 60)
        window.contentView!.addSubview(b)
        b.run(["do": "insert", "text": text])
        let l = b.laid.lines[0].glyphs[7]
        let on = CGPoint(x: l.x + 1, y: l.y - 3).applying(b.toView)
        let r = b.firstRect(forCharacterRange: NSRange(location: 7, length: 1), actualRange: nil)
        b.mouseDown(with: mouse(.leftMouseDown, b, on, clicks: 2))
        print("B", degrees, "double click on the page place of letter 7 selects", b.accessibilitySelectedText()!, "| rect for the system holds it:", b.convert(window.convertFromScreen(r), from: nil).contains(on))
        _ = picture(b, "mac-B-turned-\(Int(degrees))")

        // The system control, turned by its superview, in views with layers as those of the app.
        let holder = NSView(frame: NSRect(x: 0, y: 0, width: 420, height: 420)); holder.wantsLayer = true
        let a = field(.kit2, text, size: 12, width: 150, zoom: 2); a.frame = NSRect(x: 200, y: 200, width: 300, height: 80)
        a.frameRotation = -degrees
        holder.addSubview(a); window.contentView!.addSubview(holder); window.makeFirstResponder(a)
        let s = seen(a)
        let q = NSPoint(x: s.x[7]! + 2, y: 14)
        for n in 1...2 {
            window.postEvent(mouse(.leftMouseUp, a, q, clicks: n), atStart: false)
            a.mouseDown(with: mouse(.leftMouseDown, a, q, clicks: n))
        }
        let ar = a.firstRect(forCharacterRange: NSRange(location: 7, length: 1), actualRange: nil)
        let hit = holder.hitTest(holder.superview!.convert(q, from: a))
        print("A", degrees, "double click selects", (a.string as NSString).substring(with: a.selectedRange()), "| hit", hit.map { "\(type(of: $0))" } ?? "nothing", "| rect for the system holds it:", window.convertFromScreen(ar).contains(a.convert(q, to: nil)), "size", ar.size)
        _ = picture(holder, "mac-A-turned-\(Int(degrees))")
    }
}

@MainActor func accessible() {
    print("\n== what VoiceOver can ask")
    let text = "Perché AVATAR è una prova di righe\nseconda"
    let a = field(.kit2, text, size: 12, width: 100, zoom: 1); a.frame.size.height = 200
    let b = PageText(size: 12, width: 100, frame: NSRect(x: 0, y: 0, width: 100, height: 200)); b.origin = .zero
    b.run(["do": "insert", "text": text])
    for (name, v) in [("A", a as NSView), ("B", b as NSView)] {
        window.contentView!.addSubview(v)
        v.setAccessibilitySelectedTextRange(NSRange(location: 7, length: 6))
        print(name, "role", v.accessibilityRole()?.rawValue ?? "-", "value", (v.accessibilityValue() as? String ?? "-").debugDescription, "selected", v.accessibilitySelectedText() ?? "-", v.accessibilitySelectedTextRange(), "caret line", v.accessibilityInsertionPointLineNumber())
        for n in 0...v.accessibilityLine(for: (text as NSString).length - 1) {
            let r = v.accessibilityRange(forLine: n)
            let frame = v.convert(window.convertFromScreen(v.accessibilityFrame(for: r)), from: nil)
            print("  line", n, (v.accessibilityString(for: r) ?? "-").debugDescription, "frame", f(frame.minX, 1), f(frame.minY, 1), f(frame.width, 1), f(frame.height, 1))
        }
        v.removeFromSuperview()
    }
}
