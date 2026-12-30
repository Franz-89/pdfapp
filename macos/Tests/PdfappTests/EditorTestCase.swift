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
        controller?.window?.orderOut(nil)
        controller = nil
        try await super.tearDown()
    }

    func open(_ document: URL, size: NSSize = NSSize(width: 1200, height: 760)) throws {
        controller = makeWindow()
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

    func mouse(
        _ type: NSEvent.EventType, _ at: NSPoint, clicks: Int = 1, _ held: NSEvent.ModifierFlags = []
    ) throws -> NSEvent {
        try XCTUnwrap(
            NSEvent.mouseEvent(
                with: type, location: at, modifierFlags: held, timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: controller.window!.windowNumber, context: nil, eventNumber: 0, clickCount: clicks, pressure: 1))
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

    func press(_ key: NSEvent.SpecialKey, _ held: NSEvent.ModifierFlags = []) throws {
        try press(String(key.unicodeScalar), held.union(.function))
    }

    func choose(_ tool: EditorTool) { controller.editorBar.choose(tool) }

    /// Makes a shape by dragging.
    func make(_ tool: EditorTool, _ page: Int = 0, from: CGPoint, to: CGPoint) throws {
        choose(tool)
        try drag(page, from: from, to: to)
    }

    var objects: [EditorObject] { editor.objects() }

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
        let font = add("<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >>")
        var words = "0.2 0.4 1 rg 60 380 200 60 re f 0 g\n"
        for line in 0..<20 { words += "BT /F1 14 Tf 60 \(780 - line * 18) Td (The parties agree to the terms that follow) Tj ET\n" }
        let content = add("<< /Length \(words.utf8.count) >>\nstream\n\(words)\nendstream")
        let tint = add(
            "<< /Type /Annot /Subtype /Highlight /Rect [60 700 320 740] /C [1 0.8 0.2] "
                + "/QuadPoints [60 740 320 740 60 700 320 700] >>")
        let look = "0 0.6 0 rg 0 0 80 40 re f"
        let form = add("<< /Type /XObject /Subtype /Form /BBox [0 0 80 40] /Length \(look.count) >>\nstream\n\(look)\nendstream")
        let cover = add("<< /Type /Annot /Subtype /Stamp /F 4 /Rect [300 380 380 420] /AP << /N \(form) 0 R >> >>")
        let tree = objects.count + pages + 1
        let kids = (0..<pages).map { page in
            add(
                "<< /Type /Page /Parent \(tree) 0 R /MediaBox [0 0 595 842] /Rotate \(page == 1 ? 90 : 0) "
                    + "/Resources << /Font << /F1 \(font) 0 R >> >> /Contents \(content) 0 R "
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

    /// The sharp pieces are on screen.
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

    /// What the app has painted of a page, as it is in its layers.
    func painted(_ page: UInt32) throws -> Painted {
        let found = try XCTUnwrap(canvas.pages.squares(of: page))
        let whole = Painted(width: Int(found.size.width), height: Int(found.size.height))
        for (place, color, picture) in found.squares {
            // From the bottom, for Core Graphics.
            let there = CGRect(x: place.minX, y: found.size.height - place.maxY, width: place.width, height: place.height)
            whole.context.setFillColor(color)
            whole.context.fill(there)
            if let picture { whole.context.draw(picture, in: there) }
        }
        return whole
    }

    func save() throws -> URL {
        workspace.start()
        settle { self.workspace.stage == .results }
        let summary = try XCTUnwrap(workspace.desk.summary())
        XCTAssertEqual(summary.problems.map(\.message), [])
        return URL(fileURLWithPath: try XCTUnwrap(summary.created.first))
    }
}
