import AppKit
import PdfappCore
import XCTest

@testable import Pdfapp

/// A document in the editor, used as people do: the pointer and the keys go through the window.
@MainActor
class EditorTestCase: DeskTestCase {
    var controller: MainWindowController!
    var workspace: Workspace { controller.workspace }
    var canvas: CanvasView { controller.editor.canvas }
    var editor: Canvas { workspace.canvas }

    override func setUp() async throws {
        try await super.setUp()
        ObjectClipboard.board = NSPasteboard(name: .init("pdfapp-tests-\(getpid())"))
    }

    override func tearDown() async throws {
        // Also those that a test that has failed left open.
        controller?.signing?.close()
        if let window = controller?.window, let sheet = window.attachedSheet { window.endSheet(sheet, returnCode: .cancel) }
        controller?.window?.orderOut(nil)
        controller = nil
        // A key must not stay as the event going on: other tests, and AppKit, would believe that one is pressed.
        let nothing = NSEvent.otherEvent(
            with: .applicationDefined, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: 0, context: nil,
            subtype: 0, data1: 0, data2: 0)
        nothing.map { NSApp.postEvent($0, atStart: true) }
        _ = NSApp.nextEvent(matching: .applicationDefined, until: Date(), inMode: .default, dequeue: true)
        try await super.tearDown()
    }

    func open(_ document: URL, size: NSSize = NSSize(width: 1200, height: 760), in window: MainWindowController? = nil) throws {
        if let window { follow(window.workspace) }
        controller = window ?? makeWindow()
        controller.window?.setContentSize(size)
        controller.window?.makeKeyAndOrderFront(nil)
        workspace.choose("edit")
        add([document], to: workspace)
        settle { self.canvas.frameShown?.pages.allSatisfy { $0.sheet == .drawn } == true }
        show(controller)
    }

    /// Where a point of a page is in the window.
    func place(_ page: Int, _ x: CGFloat, _ y: CGFloat) throws -> NSPoint {
        let found = canvas.frameShown?.pages.first { Int($0.page) == page }
        let at = CGPoint(x: x, y: y).applying(try XCTUnwrap(found, "page \(page) is out of sight").toWindow.cgAffine)
        return canvas.convert(at, to: nil)
    }

    func assertEqual(_ one: CGRect, _ other: CGRect, _ accuracy: CGFloat = 0.6, line: UInt = #line) {
        for (a, b) in [(one.minX, other.minX), (one.minY, other.minY), (one.maxX, other.maxX), (one.maxY, other.maxY)] {
            XCTAssertEqual(a, b, accuracy: accuracy, "\(one) \(other)", line: line)
        }
    }

    func mouse(
        _ type: NSEvent.EventType, _ at: NSPoint, clicks: Int = 1, _ held: NSEvent.ModifierFlags = []
    ) throws -> NSEvent {
        try XCTUnwrap(
            NSEvent.mouseEvent(
                with: type, location: at, modifierFlags: held, timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: controller.window!.windowNumber, context: nil, eventNumber: nextNumber(), clickCount: clicks, pressure: 1))
    }

    /// To the view that is there. The window itself gives nothing to its views while it is not the one in front, and a
    /// window that nobody sees never is.
    func send(_ event: NSEvent) throws {
        let frame = try XCTUnwrap(controller.window?.contentView?.superview)
        let view = try XCTUnwrap(frame.hitTest(event.locationInWindow))
        if event.type == .leftMouseDown { pressed = view }
        switch event.type {
        case .leftMouseDown: view.mouseDown(with: event)
        case .leftMouseDragged: pressed?.mouseDragged(with: event)
        case .leftMouseUp: pressed?.mouseUp(with: event)
        default: view.mouseMoved(with: event)
        }
    }

    private weak var pressed: NSView?
    private var number = 0
    private func nextNumber() -> Int {
        number += 1
        return number
    }

    func drag(_ page: Int, from: CGPoint, to: CGPoint, _ held: NSEvent.ModifierFlags = []) throws {
        let (start, end) = (try place(page, from.x, from.y), try place(page, to.x, to.y))
        try send(try mouse(.leftMouseDown, start, held))
        for step in 1...4 {
            let part = CGFloat(step) / 4
            let at = NSPoint(x: start.x + (end.x - start.x) * part, y: start.y + (end.y - start.y) * part)
            try send(try mouse(.leftMouseDragged, at, held))
        }
        try send(try mouse(.leftMouseUp, end, held))
    }

    /// A line by hand through these points.
    func draw(_ page: Int, _ points: [CGPoint]) throws {
        let places = try points.map { try place(page, $0.x, $0.y) }
        try send(try mouse(.leftMouseDown, places[0]))
        for place in places.dropFirst() { try send(try mouse(.leftMouseDragged, place)) }
        try send(try mouse(.leftMouseUp, places[places.count - 1]))
    }

    /// A wave, as a hand makes it.
    static func wave(from: CGPoint, width: CGFloat, height: CGFloat, times: CGFloat = 3) -> [CGPoint] {
        (0...60).map { step in
            let part = CGFloat(step) / 60
            return CGPoint(x: from.x + width * part, y: from.y + height * sin(part * times * 2 * .pi) / 2)
        }
    }

    func click(_ page: Int, _ at: CGPoint, clicks: Int = 1, _ held: NSEvent.ModifierFlags = []) throws {
        let at = try place(page, at.x, at.y)
        try send(try mouse(.leftMouseDown, at, clicks: clicks, held))
        try send(try mouse(.leftMouseUp, at, clicks: clicks, held))
    }

    func press(_ characters: String, code: UInt16 = 0, _ held: NSEvent.ModifierFlags = []) throws {
        let event = try XCTUnwrap(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: held, timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: controller.window!.windowNumber, context: nil, characters: characters,
                charactersIgnoringModifiers: characters, isARepeat: false, keyCode: code))
        controller.window!.sendEvent(event)
    }

    /// The same, taken from the queue of the app: who looks at the event going on finds a key.
    func pressForReal(_ key: NSEvent.SpecialKey, code: UInt16) throws {
        let characters = String(key.unicodeScalar)
        let event = try XCTUnwrap(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: .function, timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: controller.window!.windowNumber, context: nil, characters: characters,
                charactersIgnoringModifiers: characters, isARepeat: false, keyCode: code))
        NSApp.postEvent(event, atStart: true)
        let taken = try XCTUnwrap(NSApp.nextEvent(matching: .keyDown, until: Date().addingTimeInterval(1), inMode: .default, dequeue: true))
        XCTAssertEqual(NSApp.currentEvent?.type, .keyDown)
        controller.window!.sendEvent(taken)
    }

    /// Makes a click the event going on, without giving it to anybody: AppKit gives none to a program that can never be in
    /// front, and this one must never be.
    func clickIsGoingOn() throws {
        NSApp.postEvent(try mouse(.leftMouseUp, .zero), atStart: true)
        _ = NSApp.nextEvent(matching: .leftMouseUp, until: Date().addingTimeInterval(1), inMode: .default, dequeue: true)
        XCTAssertEqual(NSApp.currentEvent?.type, .leftMouseUp)
    }

    /// As an entry of the menu bar does: to whoever has the keyboard, and up from there.
    @discardableResult
    func menuBar(_ action: Selector) -> Bool {
        var responder = controller.window?.firstResponder
        while let one = responder {
            if one.responds(to: action) {
                let item = NSMenuItem(title: "", action: action, keyEquivalent: "")
                if let judge = one as? NSMenuItemValidation, !judge.validateMenuItem(item) { return false }
                one.perform(action, with: item)
                return true
            }
            responder = one.nextResponder
        }
        let controller = controller!
        guard controller.responds(to: action) else { return false }
        controller.perform(action, with: nil)
        return true
    }

    func press(_ key: NSEvent.SpecialKey, _ held: NSEvent.ModifierFlags = []) throws {
        try press(String(key.unicodeScalar), held.union(.function))
    }

    func choose(_ tool: EditorTool) { controller.editorBar.choose(tool) }

    /// Makes a shape by dragging.
    func make(_ tool: EditorTool, _ page: Int = 0, from: CGPoint, to: CGPoint) throws {
        choose(tool)
        try drag(page, from: from, to: to)
    }

    /// What was added. The lines and the images of the document come after.
    var objects: [EditorObject] { editor.objects().added }

    /// The box of an object on its page.
    func box(_ object: EditorObject) throws -> CGRect {
        let page = try XCTUnwrap(canvas.frameShown?.pages.first { $0.page == object.page })
        return object.place.cgRect.applying(page.toWindow.cgAffine.inverted())
    }

    /// Pages of words and a blue box, with an annotation that tints the first lines and one that covers a corner. The
    /// second page is turned by 90 degrees.
    func contract(_ name: String = "contract.pdf", pages: Int = 3) throws -> URL {
        var objects: [String] = []
        func add(_ object: String) -> Int {
            objects.append(object)
            return objects.count
        }
        // Each page is told apart from the others.
        func marks(_ page: Int) -> String {
            words + "BT /F1 30 Tf 440 790 Td (Page \(page + 1)) Tj ET \(440 + page * 30) 740 20 20 re f\n"
        }
        let font = add("<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >>")
        var words = "0.2 0.4 1 rg 60 380 200 60 re f 0 g\n"
        for line in 0..<20 { words += "BT /F1 14 Tf 60 \(780 - line * 18) Td (The parties agree to the terms that follow) Tj ET\n" }
        let tint = add(
            "<< /Type /Annot /Subtype /Highlight /Rect [60 700 320 740] /C [1 0.8 0.2] "
                + "/QuadPoints [60 740 320 740 60 700 320 700] >>")
        let look = "0 0.6 0 rg 0 0 80 40 re f"
        let form = add("<< /Type /XObject /Subtype /Form /BBox [0 0 80 40] /Length \(look.count) >>\nstream\n\(look)\nendstream")
        let cover = add("<< /Type /Annot /Subtype /Stamp /F 4 /Rect [300 380 380 420] /AP << /N \(form) 0 R >> >>")
        let contents = (0..<pages).map { add("<< /Length \(marks($0).utf8.count) >>\nstream\n\(marks($0))\nendstream") }
        let tree = objects.count + pages + 1
        let kids = (0..<pages).map { page in
            add(
                "<< /Type /Page /Parent \(tree) 0 R /MediaBox [0 0 595 842] /Rotate \(page == 1 ? 90 : 0) "
                    + "/Resources << /Font << /F1 \(font) 0 R >> >> /Contents \(contents[page]) 0 R "
                    + "/Annots [\(tint) 0 R \(cover) 0 R] >>")
        }
        _ = add("<< /Type /Pages /Count \(pages) /Kids [\(kids.map { "\($0) 0 R" }.joined(separator: " "))] >>")
        let root = add("<< /Type /Catalog /Pages \(tree) 0 R >>")
        var file = "%PDF-1.7\n"
        var places: [Int] = []
        for (index, object) in objects.enumerated() {
            places.append(file.utf8.count)
            file += "\(index + 1) 0 obj\n\(object)\nendobj\n"
        }
        let table = file.utf8.count
        file += "xref\n0 \(objects.count + 1)\n0000000000 65535 f \n"
        file += places.map { String(format: "%010d 00000 n \n", $0) }.joined()
        file += "trailer << /Size \(objects.count + 1) /Root \(root) 0 R >>\nstartxref\n\(table)\n%%EOF\n"
        let url = folder.appendingPathComponent(name)
        try Data(file.utf8).write(to: url)
        return url
    }

    /// The two that the engine makes images with. In the editor they are the zooms at 104% and 208% on a screen with two
    /// pixels for a point.
    static let sharpnesses = [150, 300]

    func show(_ page: UInt32, dpi: Int) {
        workspace.edit { $0.goTo(page: page) }
        canvas.run(.zoom(zoom: Double(dpi) / 72 / Double(canvas.pixels)))
        workspace.edit { $0.goTo(page: page) }
        settleSharp()
    }

    /// Large enough for a whole page in the largest size. On a screen with one pixel for a point, as those of GitHub's
    /// machines, it takes twice as many points.
    static var large: NSSize {
        let points = 2 / (NSScreen.main?.backingScaleFactor ?? 2)
        return NSSize(width: 1754 * points + 640, height: 1754 * points + 200)
    }

    /// The sharp tiles are on screen.
    func settleSharp() {
        show(controller)
        let limit = Date().addingTimeInterval(20)
        var last: [EditorPage] = []
        while Date() < limit {
            for _ in 0..<4 {
                settle()
                RunLoop.main.run(until: Date().addingTimeInterval(0.03))
            }
            let now = canvas.frameShown?.pages ?? []
            if now == last { break }
            last = now
        }
    }

    /// What is in the layers of a page, each in its place, before the colours of any screen.
    func painted(_ page: UInt32, in layers: PageLayers? = nil) throws -> Painted {
        let found = try XCTUnwrap((layers ?? canvas.pages).squares(of: page))
        let whole = Painted(width: Int(found.size.width), height: Int(found.size.height))
        // Nothing where there is no layer.
        whole.context.setFillColor(CGColor(srgbRed: 1, green: 0, blue: 1, alpha: 1))
        whole.context.fill(CGRect(x: 0, y: 0, width: whole.width, height: whole.height))
        for (place, color, picture) in found.squares {
            // From the bottom, for Core Graphics.
            let there = CGRect(
                x: (place.minX * found.size.width).rounded(), y: ((1 - place.maxY) * found.size.height).rounded(),
                width: (place.width * found.size.width).rounded(), height: (place.height * found.size.height).rounded())
            whole.context.setFillColor(color)
            whole.context.fill(there)
            if let picture { whole.context.draw(picture, in: there) }
        }
        return whole
    }

    /// A page as the window shows it: what the system has of the window, which nobody sees, in the pixels of the
    /// screen. Its colours have been those of the screen: see `Painted.asOnTheScreen`.
    func seen(_ page: UInt32) throws -> Painted {
        typealias Take = @convention(c) (CGRect, UInt32, UInt32, UInt32) -> Unmanaged<CGImage>?
        let symbol = try XCTUnwrap(dlsym(UnsafeMutableRawPointer(bitPattern: -2), "CGWindowListCreateImage"))
        let take = unsafeBitCast(symbol, to: Take.self)
        let window = try XCTUnwrap(controller.window)
        window.displayIfNeeded()
        CATransaction.flush()
        // The screen server has them at its next frame.
        RunLoop.main.run(until: Date().addingTimeInterval(0.15))
        let image = Unseen.withoutTransparency(window) {
            RunLoop.main.run(until: Date().addingTimeInterval(0.1))
            return take(.null, 1 << 3, UInt32(window.windowNumber), 1 << 0 | 1 << 3)?.takeRetainedValue()
        }
        let whole = try XCTUnwrap(image, "the system gives no picture of the window")
        let pixels = canvas.pixels
        XCTAssertEqual(CGFloat(whole.width), window.frame.width * pixels, accuracy: 1)
        let place = try XCTUnwrap(canvas.frameShown?.pages.first { $0.page == page }).place.cgRect
        XCTAssertTrue(canvas.bounds.contains(place), "the page is not all in the window: \(place) in \(canvas.bounds)")
        let inWindow = canvas.convert(place, to: nil)
        let part = CGRect(
            x: inWindow.minX * pixels, y: (window.frame.height - inWindow.maxY) * pixels, width: place.width * pixels,
            height: place.height * pixels)
        let sheet = try XCTUnwrap(whole.cropping(to: part.integral))
        let made = Painted(width: sheet.width, height: sheet.height)
        made.screen = whole.colorSpace
        made.context.draw(sheet, in: CGRect(x: 0, y: 0, width: sheet.width, height: sheet.height))
        return made
    }

    /// A page of a file as macOS draws it, without its annotations: another program that reads what was saved.
    func drawnByTheSystem(_ file: URL, page: UInt32, dpi: Int) throws -> Painted {
        let page = try XCTUnwrap(CGPDFDocument(file as CFURL)?.page(at: Int(page) + 1))
        let box = page.getBoxRect(.cropBox)
        let isTurned = page.rotationAngle % 180 != 0
        let points = isTurned ? CGSize(width: box.height, height: box.width) : box.size
        let scale = CGFloat(dpi) / 72
        let (width, height) = ((points.width * scale).rounded(), (points.height * scale).rounded())
        let made = Painted(width: Int(width), height: Int(height))
        let context = made.context
        context.setFillColor(.white)
        context.fill(CGRect(x: 0, y: 0, width: width, height: height))
        context.scaleBy(x: width / points.width, y: height / points.height)
        context.concatenate(page.getDrawingTransform(.cropBox, rect: CGRect(origin: .zero, size: points), rotate: 0, preserveAspectRatio: true))
        context.interpolationQuality = .high
        // Each letter exactly where the file says, and as thick as it is.
        context.setAllowsFontSmoothing(false)
        context.setAllowsFontSubpixelPositioning(true)
        context.setShouldSubpixelPositionFonts(true)
        context.setAllowsFontSubpixelQuantization(false)
        context.setShouldSubpixelQuantizeFonts(false)
        context.drawPDFPage(page)
        context.flush()
        return made
    }

    /// The pages of a file as the engine draws them whole, with the tool that makes images of them. Nothing of the
    /// editor is in it.
    func drawnByTheEngine(_ file: URL, dpi: Int) throws -> [Painted] {
        let workspace = makeWorkspace()
        add([file], to: workspace)
        workspace.choose("pdf-to-images")
        workspace.choose("png", for: "format")
        workspace.choose(String(dpi), for: "dpi")
        workspace.start()
        settle { workspace.stage == .results }
        let made = try XCTUnwrap(workspace.desk.summary()?.created)
        return try made.map { path in
            let image = try XCTUnwrap(NSBitmapImageRep(data: try Data(contentsOf: URL(fileURLWithPath: path)))?.cgImage)
            // As they are written: nothing in the file says that they are of a screen.
            let plain = try XCTUnwrap(image.copy(colorSpace: Painter.colors))
            let page = Painted(width: plain.width, height: plain.height)
            page.context.draw(plain, in: CGRect(x: 0, y: 0, width: plain.width, height: plain.height))
            return page
        }
    }

    func save() throws -> URL {
        workspace.start()
        settle { self.workspace.stage == .results }
        let summary = try XCTUnwrap(workspace.desk.summary())
        XCTAssertEqual(summary.problems.map(\.message), [])
        return URL(fileURLWithPath: try XCTUnwrap(summary.created.first))
    }
}

extension [EditorObject] {
    /// Without what was already in the document, whose numbers are in the upper half.
    var added: [EditorObject] { filter(\.isAdded) }
}
