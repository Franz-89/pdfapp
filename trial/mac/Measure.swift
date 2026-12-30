import AppKit

enum Way: String, CaseIterable { case kit2 = "TextKit 2, font x zoom", kit1 = "TextKit 1, font x zoom", scaled = "TextKit 2, view scaled", tuned = "TextKit 1, heights and tabs as ours" }

struct Seen { var starts: [Int]; var x: [Int: Double]; var line: [Int: Int]; var baselines: [Double] }

@MainActor func field(_ way: Way, _ text: String, size: Double, width: Double, zoom: Double) -> NSTextView {
    let z = way == .scaled ? 1 : zoom
    let v = way == .kit1 || way == .tuned ? NSTextView(usingTextLayoutManager: false) : NSTextView(usingTextLayoutManager: true)
    v.isRichText = false; v.importsGraphics = false; v.allowsUndo = true
    v.isAutomaticQuoteSubstitutionEnabled = false; v.isAutomaticDashSubstitutionEnabled = false; v.isAutomaticTextReplacementEnabled = false
    v.isAutomaticSpellingCorrectionEnabled = false; v.smartInsertDeleteEnabled = false
    v.textContainerInset = .zero
    v.textContainer!.lineFragmentPadding = 0
    v.textContainer!.widthTracksTextView = false
    v.isHorizontallyResizable = false
    v.frame = NSRect(x: 0, y: 0, width: width * z, height: 2000)
    v.textContainer!.size = NSSize(width: width * z, height: 1e7)
    v.font = font(size * z)
    if way == .tuned {
        // What the system lets us set to be like ours.
        let p = NSMutableParagraphStyle(), one = Laid((call(nil, ["do": "cases"]) as! JSON)["cases"].map { ($0 as! [JSON])[9]["layout"] as! JSON }!)
        let height = (one.lines[1].top - one.lines[0].top) / 12 * size * z
        p.minimumLineHeight = height; p.maximumLineHeight = height
        p.tabStops = []; p.defaultTabInterval = 8 * Double(font(size * z).advancement(forCGGlyph: CTFontGetGlyphWithName(font(1), "space" as CFString)).width)
        v.defaultParagraphStyle = p; v.typingAttributes = [.font: font(size * z), .paragraphStyle: p]
        v.string = text
        v.textStorage!.addAttribute(.paragraphStyle, value: p, range: NSRange(location: 0, length: (text as NSString).length))
        return v
    }
    v.string = text
    return v
}

/// In the units of the view.
@MainActor func seen(_ v: NSTextView) -> Seen {
    var s = Seen(starts: [], x: [:], line: [:], baselines: [])
    let n = v.string as NSString
    if let m = v.textLayoutManager {
        m.ensureLayout(for: m.documentRange)
        m.enumerateTextLayoutFragments(from: nil, options: [.ensuresLayout, .ensuresExtraLineFragment]) { frag in
            let base = m.offset(from: m.documentRange.location, to: frag.rangeInElement.location)
            for l in frag.textLineFragments {
                let start = base + l.characterRange.location
                let isExtra = l.characterRange.length == 0 && !s.starts.isEmpty
                s.starts.append(isExtra ? n.length : start)
                let b = frag.layoutFragmentFrame.minY + l.typographicBounds.minY + l.glyphOrigin.y
                s.baselines.append(b)
                for i in 0..<l.characterRange.length {
                    let p = l.locationForCharacter(at: l.characterRange.location + i)
                    s.x[start + i] = frag.layoutFragmentFrame.minX + l.typographicBounds.minX + p.x
                    s.line[start + i] = s.starts.count - 1
                }
            }
            return true
        }
    } else {
        let m = v.layoutManager!
        m.ensureLayout(for: v.textContainer!)
        m.enumerateLineFragments(forGlyphRange: NSRange(location: 0, length: m.numberOfGlyphs)) { rect, _, _, range, _ in
            let chars = m.characterRange(forGlyphRange: range, actualGlyphRange: nil)
            s.starts.append(chars.location)
            s.baselines.append(rect.minY + m.location(forGlyphAt: range.location).y)
            for g in range.location..<range.upperBound {
                let c = m.characterIndexForGlyph(at: g)
                if s.x[c] == nil { s.x[c] = rect.minX + m.location(forGlyphAt: g).x; s.line[c] = s.starts.count - 1 }
            }
        }
        if m.extraLineFragmentTextContainer != nil { s.starts.append(n.length); s.baselines.append(m.extraLineFragmentRect.minY) }
    }
    return s
}

@MainActor func picture(_ v: NSView, _ name: String) -> NSBitmapImageRep {
    Unseen.withoutTransparency(window) {
        window.contentView!.addSubview(v)
        v.layoutSubtreeIfNeeded(); v.display()
        let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds)!
        v.cacheDisplay(in: v.bounds, to: rep)
        try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: "\(out)/\(name).png"))
        v.removeFromSuperview()
        return rep
    }
}

@MainActor func measure() {
    let all = call(nil, ["do": "cases"]) as! JSON
    let zooms = (all["zooms"] as! [NSNumber]).map(\.doubleValue)
    print("\n== positions: greatest move of a letter, in pixels of the screen; * lines divided elsewhere")
    for way in Way.allCases {
        for c in all["cases"] as! [JSON] {
            let ours = Laid(c["layout"] as! JSON)
            var cells: [String] = []
            for z in zooms {
                let v = field(way, c["text"] as! String, size: c["size"] as! Double, width: c["width"] as! Double, zoom: z)
                let s = seen(v), k = way == .scaled ? z : 1, o = way == .scaled ? 1 : z
                var dx = 0.0, dy = 0.0
                for (n, l) in ours.lines.enumerated() {
                    for g in l.glyphs where s.line[g.index] == n { dx = max(dx, abs(s.x[g.index]! - g.x * o) * k) }
                    if n < s.baselines.count { dy = max(dy, abs(s.baselines[n] - l.baseline * o) * k) }
                }
                let same = s.starts == ours.lines.map(\.start)
                cells.append("\(f(dx, 2))/\(f(dy, 1))\(same ? "" : "*")")
            }
            print(way.rawValue, "|", c["name"]!, "|", cells.joined(separator: " | "))
        }
    }
    let sweep = all["sweep"] as! JSON, text = sweep["text"] as! String
    let widths = sweep["widths"] as! [[Any]]
    for way in [Way.kit1, .tuned] { for z in zooms {
        var other = 0, height = 0; var example = ""
        for w in widths {
            let width = (w[0] as! NSNumber).doubleValue, starts = (w[1] as! [NSNumber]).map(\.intValue)
            let s = seen(field(way, text, size: 11, width: width, zoom: z))
            if s.starts != starts {
                other += 1
                if s.starts.count != starts.count { height += 1 }
                if example.isEmpty {
                    let i = zip(s.starts, starts).enumerated().first { $0.element.0 != $0.element.1 }?.offset ?? 0
                    let n = text as NSString
                    func at(_ p: Int) -> String { n.substring(with: NSRange(location: max(0, p - 8), length: min(8, p))) + "|" + n.substring(with: NSRange(location: p, length: min(8, n.length - p))) }
                    example = "width \(Int(width)): system \(at(s.starts[i])) ours \(at(starts[i]))"
                }
            }
        }
        print("sweep", way.rawValue, "zoom", z, ":", other, "of", widths.count, "widths wrap elsewhere,", height, "with another number of lines.", example)
    } }
    for z in [1.0, 2.0] {
        let v = field(.kit2, text, size: 11, width: 220, zoom: z); v.frame.size.height = 260 * z
        _ = picture(v, "mac-A-\(Int(z * 100))")
        let o = PageText(size: 11, width: 220, frame: NSRect(x: 0, y: 0, width: 220 * z, height: 260 * z))
        o.zoom = z; o.origin = .zero; o.run(["do": "insert", "text": text])
        _ = picture(o, "mac-B-\(Int(z * 100))")
    }
}
