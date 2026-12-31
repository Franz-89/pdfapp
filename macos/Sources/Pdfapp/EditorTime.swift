import AppKit
import PdfappCore

/// Measures the editor of the pages. With `PDFAPP_MEASURE_EDITOR=file.pdf` in the environment it opens the file as
/// people do, waits for the first page, drags a large transparent rectangle over it for some seconds, scrolls, zooms,
/// writes in a text, prints the times, and quits. With `PDFAPP_MEASURE_IMAGE=photo.jpg` it drags that too.
/// `PDFAPP_MEASURE_SIZE=2560x1400` is the size of the window. With `PDFAPP_MEASURE_LINES=1` it only draws by hand: a
/// movement at the end of lines of many points, solid and transparent, and on the paper of the signature; and a letter in
/// the middle of long texts. With `PDFAPP_MEASURE_PIECES=1` it clicks, writes in and drags the lines that are in the
/// document, and drags its first image.
@MainActor
final class EditorTime {
    static func reportIfAsked(_ controller: MainWindowController) {
        guard let file = ProcessInfo.processInfo.environment["PDFAPP_MEASURE_EDITOR"] else { return }
        let measure = EditorTime(controller)
        // When the window can answer, and the engine is ready.
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { measure.begin(URL(fileURLWithPath: file)) }
    }

    private let controller: MainWindowController
    private var start = CACurrentMediaTime()

    private init(_ controller: MainWindowController) { self.controller = controller }

    private var canvas: CanvasView { controller.editor.canvas }
    private var workspace: Workspace { controller.workspace }

    /// Every tile in sight is there in the pixels of the screen.
    private var isSharp: Bool {
        guard let frame = canvas.frameShown, !canvas.isZooming, let page = frame.pages.first else { return false }
        return page.sheet == .drawn
            && page.marks.allSatisfy { mark in
                guard case .tile(let picture, let from, let to, _) = mark else { return true }
                if case .plain = canvas.painter.picture(picture) { return true }
                return abs((to.right - to.left) * canvas.pixels - (from.right - from.left)) < 0.6
            }
    }

    private func wait(_ isDone: @escaping () -> Bool, then: @escaping () -> Void) {
        guard !isDone() else { return then() }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.001) { self.wait(isDone, then: then) }
    }

    private func passed() -> Int { Int((CACurrentMediaTime() - start) * 1000) }

    private func begin(_ file: URL) {
        let sides = ProcessInfo.processInfo.environment["PDFAPP_MEASURE_SIZE"]?.split(separator: "x").compactMap { Double($0) }
        controller.window?.setContentSize(NSSize(width: sides?.first ?? 1200, height: sides?.last ?? 800))
        workspace.add([file])
        wait({ self.workspace.desk.files.first?.state == .ready }) {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { self.open() }
        }
    }

    private func open() {
        start = CACurrentMediaTime()
        workspace.act { $0.choose(tool: "edit") }
        wait({ self.canvas.frameShown?.pages.first?.sheet == .drawn }) {
            print("page-visible-ms \(self.passed())")
            self.wait({ self.isSharp }) {
                print("page-sharp-ms \(self.passed())")
                let isOfLines = ProcessInfo.processInfo.environment["PDFAPP_MEASURE_LINES"] == "1"
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
                    if ProcessInfo.processInfo.environment["PDFAPP_MEASURE_PIECES"] == "1" { return self.pieces() }
                    if isOfLines { self.controller.editorBar.choose(.ink); self.line(0) } else { self.drag() }
                }
            }
        }
    }

    private func point(_ x: CGFloat, _ y: CGFloat) -> EditorPoint {
        EditorPoint(CGPoint(x: x, y: y).applying(canvas.frameShown!.pages[0].toWindow.cgAffine))
    }

    private func drag() {
        let held = EditorHeld(shift: false, primary: true, alt: false)
        controller.editorBar.choose(.rectangle)
        workspace.edit { $0.press(at: point(60, 60), held: held, clicks: 1) }
        workspace.edit { $0.moved(at: point(460, 460), held: held) }
        workspace.edit { $0.release(at: point(460, 460), held: held) }
        workspace.edit { $0.change(change: .fill(color: EditorColor(red: 255, green: 230, blue: 0))) }
        workspace.edit { $0.change(change: .opacity(part: 0.5)) }
        // What crosses the bridge at every frame.
        let before = CACurrentMediaTime()
        for _ in 0..<1000 { _ = workspace.canvas.frame() }
        print(String(format: "bridge-frame-us %.1f", (CACurrentMediaTime() - before) * 1000))
        let from = point(200, 200)
        workspace.edit { $0.press(at: from, held: held, clicks: 1) }
        frames("drag", 240) { step in
            let angle = Double(step) / 20
            let at = EditorPoint(x: from.x + 90 * sin(angle), y: from.y + 60 * (1 - cos(angle * 1.3)))
            self.workspace.edit { $0.moved(at: at, held: held) }
        } then: {
            self.workspace.edit { $0.release(at: from, held: held) }
            self.dragImage()
        }
    }

    // MARK: What was already in the document

    /// The engine has drawn all that changed: nothing is over the pages any more.
    private var isInPage: Bool {
        canvas.frameShown?.pages.allSatisfy { page in
            page.sheet == .drawn && page.marks.allSatisfy { if case .object = $0 { false } else { true } }
        } == true
    }

    private var free: EditorHeld { EditorHeld(shift: false, primary: true, alt: false) }

    /// Some lines that are in the window, one after the other, and then the first image.
    private func pieces() {
        controller.window?.makeFirstResponder(canvas)
        let start = CACurrentMediaTime()
        let found = workspace.canvas.objects().filter { !$0.isAdded && canvas.bounds.contains($0.place.cgRect) }
        print(String(format: "pieces %d in sight, list-ms %.1f", found.count, (CACurrentMediaTime() - start) * 1000))
        let isImage = { (piece: EditorObject) in
            self.workspace.edit { _ = $0.focus(id: piece.id) }
            return self.workspace.canvas.can(command: .replaceImage)
        }
        let some = stride(from: 0, to: found.count, by: max(found.count / 24, 1)).map { found[$0] }.filter { !isImage($0) }
        // To look for it among thousands would take longer than everything else.
        let image = found.count < 200 ? found.first(where: isImage) : nil
        canvas.run(.escape)
        write(in: Array(some.prefix(12)), image, [], [])
    }

    private func write(in lines: [EditorObject], _ image: EditorObject?, _ carets: [Double], _ pages: [Double]) {
        guard let line = lines.first else {
            print("click-to-caret-ms \(Self.told(carets))")
            print("written-to-page-ms \(Self.told(pages))")
            return hold(image)
        }
        let place = line.place.cgRect
        let at = EditorPoint(x: place.midX, y: place.midY)
        let clicked = CACurrentMediaTime()
        workspace.edit { $0.press(at: at, held: EditorHeld(shift: false, primary: false, alt: false), clicks: 1) }
        workspace.edit { $0.release(at: at, held: EditorHeld(shift: false, primary: false, alt: false)) }
        let goOn = { (carets: [Double], pages: [Double]) in
            self.canvas.run(.escape)
            self.canvas.run(.escape)
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.2) { self.write(in: Array(lines.dropFirst()), image, carets, pages) }
        }
        // One that cannot be rewritten is only selected.
        guard workspace.canvas.isWriting() else { return goOn(carets, pages) }
        wait({ self.workspace.canvas.typing() != nil || !self.workspace.canvas.isWriting() }) {
            CATransaction.flush()
            let carets = carets + [CACurrentMediaTime() - clicked]
            self.frames("write-in-line", 40) { step in
                self.canvas.insertText(step % 7 == 6 ? " " : "e", replacementRange: NSRange(location: NSNotFound, length: 0))
            } then: {
                let ended = CACurrentMediaTime()
                self.canvas.run(.escape)
                self.wait({ self.isInPage }) { goOn(carets, pages + [CACurrentMediaTime() - ended]) }
            }
        }
    }

    private func hold(_ image: EditorObject?) {
        let lines = workspace.canvas.objects().filter { !$0.isAdded && canvas.bounds.contains($0.place.cgRect) && $0.id != image?.id }
        guard let line = lines.first(where: { line in
            workspace.edit { _ = $0.focus(id: line.id) }
            return workspace.canvas.can(command: .nudge(x: 1, y: 0))
        }) else { return end() }
        hold("drag-line", line) {
            guard let image else { return self.end() }
            self.hold("drag-picture", image) { self.end() }
        }
    }

    private func hold(_ name: String, _ piece: EditorObject, then: @escaping () -> Void) {
        let from = EditorPoint(x: piece.place.cgRect.midX, y: piece.place.cgRect.midY)
        // With ⌘, which keeps it from being aligned, only what is selected already is taken.
        workspace.edit { _ = $0.focus(id: piece.id) }
        workspace.edit { $0.press(at: from, held: free, clicks: 1) }
        var last = from
        frames(name, 240) { step in
            last = EditorPoint(x: from.x + 90 * sin(Double(step) / 20), y: from.y + 60 * (1 - cos(Double(step) / 26)))
            self.workspace.edit { $0.moved(at: last, held: self.free) }
        } then: {
            let released = CACurrentMediaTime()
            self.workspace.edit { $0.release(at: last, held: self.free) }
            self.wait({ self.isInPage }) {
                print(String(format: "\(name)-to-page-ms %.1f", (CACurrentMediaTime() - released) * 1000))
                then()
            }
        }
    }

    private func dragImage() {
        guard let photo = ProcessInfo.processInfo.environment["PDFAPP_MEASURE_IMAGE"] else { return write() }
        let held = EditorHeld(shift: false, primary: true, alt: false)
        let count = workspace.canvas.objects().count
        workspace.edit { $0.addImages(paths: [photo], at: nil) }
        wait({ self.workspace.canvas.objects().count > count }) {
            let place = self.workspace.canvas.objects().first { $0.isSelected }!.place.cgRect
            let from = EditorPoint(x: place.midX, y: place.midY)
            self.workspace.edit { $0.press(at: from, held: held, clicks: 1) }
            self.frames("drag-image", 240) { step in
                let at = EditorPoint(x: from.x + 60 * sin(Double(step) / 20), y: from.y + Double(step % 40))
                self.workspace.edit { $0.moved(at: at, held: held) }
            } then: {
                self.workspace.edit { $0.release(at: from, held: held) }
                self.write()
            }
        }
    }

    private func write() {
        let held = EditorHeld(shift: false, primary: false, alt: false)
        controller.editorBar.choose(.text)
        workspace.edit { $0.press(at: point(100, 500), held: held, clicks: 1) }
        workspace.edit { $0.release(at: point(100, 500), held: held) }
        frames("write", 240) { step in
            self.canvas.insertText(
                step % 7 == 6 ? " " : "è", replacementRange: NSRange(location: NSNotFound, length: 0))
        } then: {
            self.canvas.run(.escape)
            self.draw()
        }
    }

    /// One long line, with eight movements of the pen for a frame.
    private func draw() {
        let held = EditorHeld(shift: false, primary: false, alt: false)
        func place(_ step: Int) -> EditorPoint {
            point(80 + CGFloat(step) * 0.2, 640 + 90 * sin(CGFloat(step) / 25))
        }
        controller.editorBar.choose(.ink)
        workspace.edit { $0.press(at: place(0), held: held, clicks: 1) }
        frames("draw", 240) { step in
            self.workspace.edit { canvas in (0..<8).forEach { canvas.moved(at: place(step * 8 + $0), held: held) } }
        } then: {
            self.workspace.edit { $0.release(at: place(1920), held: held) }
            self.canvas.run(.escape)
            self.scroll()
        }
    }

    private static let lines: [(points: Int, opacity: Float)] = [1, 0.5].flatMap { opacity in
        [100, 6_000, 20_000].map { ($0, opacity) }
    }

    /// Over and over the same part of the page, so that a square has much of the line in it.
    private static func scribble(_ step: Int, in room: CGRect) -> CGPoint {
        let turn = Double(step) * 0.012
        return CGPoint(
            x: room.midX + room.width / 2 * sin(turn) * cos(turn * 0.031), y: room.midY + room.height / 2 * sin(turn * 1.37))
    }

    /// The line is there already: what is measured is one more movement of the pen, painted.
    private func line(_ number: Int) {
        guard number < Self.lines.count else { return letters(0) }
        let (points, opacity) = Self.lines[number]
        let held = EditorHeld(shift: false, primary: false, alt: false)
        func place(_ step: Int) -> EditorPoint {
            let at = Self.scribble(step, in: CGRect(x: 60, y: 120, width: 460, height: 400))
            return point(at.x, at.y)
        }
        workspace.edit { $0.change(change: .opacity(part: opacity)) }
        workspace.edit { $0.press(at: place(0), held: held, clicks: 1) }
        workspace.edit { $0.movedThrough(places: (1...points).map(place), held: held) }
        frames("line-\(points)-\(opacity == 1 ? "solid" : "transparent")", 120) { step in
            self.workspace.edit { $0.movedThrough(places: [place(points + 1 + step)], held: held) }
        } then: {
            self.workspace.edit { $0.release(at: place(points + 121), held: held) }
            self.canvas.undoManager?.undo()
            self.line(number + 1)
        }
    }

    /// A letter in the middle of a text that is there already, with what the system asks after each.
    private func letters(_ number: Int) {
        let sizes = [100, 10_000, 99_000]
        guard number < sizes.count else { return paper() }
        let held = EditorHeld(shift: false, primary: false, alt: false)
        controller.editorBar.choose(.text)
        controller.window?.makeFirstResponder(canvas)
        workspace.edit { $0.press(at: point(100, 150), held: held, clicks: 1) }
        workspace.edit { $0.release(at: point(100, 150), held: held) }
        let words = String(repeating: "Lorem ipsum dolor sit amet, consectetur. ", count: sizes[number] / 41 + 1)
        workspace.edit { $0.pasteText(text: String(words.prefix(sizes[number]))) }
        let middle = UInt32(sizes[number] / 2)
        workspace.edit { $0.selectText(span: EditorSpan(start: middle, end: middle)) }
        frames("letter-\(sizes[number])", 120) { step in
            self.canvas.insertText(step % 7 == 6 ? " " : "e", replacementRange: NSRange(location: NSNotFound, length: 0))
            _ = (self.canvas.selectedRange(), self.canvas.markedRange(), self.canvas.hasMarkedText())
        } then: {
            self.canvas.run(.escape)
            self.canvas.undoManager?.undo()
            self.letters(number + 1)
        }
    }

    private func paper(_ number: Int = 0) {
        let sizes = [100, 6_000, 15_000]
        guard number < sizes.count, let window = controller.window,
            let sheet = SigningSheet.show(workspace, over: window, onEnd: {}), let paper = sheet.view.window
        else { return end() }
        let (points, room) = (sizes[number], CGRect(x: 20, y: 15, width: 440, height: 150))
        sheet.pad.signing.press(at: EditorPoint(Self.scribble(0, in: room)))
        for step in 1...points { sheet.pad.signing.moved(at: EditorPoint(Self.scribble(step, in: room))) }
        sheet.pad.changed()
        frames("paper-\(points)", 120) { step in
            sheet.pad.signing.moved(at: EditorPoint(Self.scribble(points + 1 + step, in: room)))
            sheet.pad.changed()
            paper.displayIfNeeded()
        } then: {
            sheet.close()
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { self.paper(number + 1) }
        }
    }

    private func end() {
        print("ready \(getpid())\(Unseen.remark)")
        fflush(stdout)
        exit(0)
    }

    private func scroll() {
        frames("scroll", 240) { step in
            self.workspace.edit { $0.scrollBy(x: 0, y: step < 200 ? 60 : -60) }
        } then: {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { self.pinch() }
        }
    }

    private func pinch() {
        let middle = EditorPoint(x: canvas.bounds.midX, y: canvas.bounds.midY)
        frames("pinch", 120) { step in
            self.canvas.zoom { $0.zoomBy(factor: step < 60 ? 1.02 : 1 / 1.02, around: middle) }
        } then: {
            self.wait({ self.isSharp }) { self.zoom() }
        }
    }

    private func zoom() {
        start = CACurrentMediaTime()
        // Never the one there is: a page fitted to a large window is at 200%.
        canvas.run(.zoom(zoom: 3))
        wait({ self.isSharp }) {
            print("zoom-sharp-ms \(self.passed())")
            self.end()
        }
    }

    /// Does something at every frame: what it costs, and how late the next one comes.
    private func frames(_ name: String, _ count: Int, _ act: @escaping (Int) -> Void, then: @escaping () -> Void) {
        var (work, late): ([Double], [Double]) = ([], [])
        func next(_ step: Int) {
            guard step < count else {
                print("\(name) work-ms \(Self.told(work)); from one to the next \(Self.told(late))")
                return then()
            }
            let before = CACurrentMediaTime()
            act(step)
            controller.window?.layoutIfNeeded()
            CATransaction.flush()
            work.append(CACurrentMediaTime() - before)
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.0 / 60) {
                late.append(CACurrentMediaTime() - before)
                next(step + 1)
            }
        }
        next(0)
    }

    private static func told(_ times: [Double]) -> String {
        let times = times.sorted().map { $0 * 1000 }
        guard let longest = times.last else { return "none" }
        let (middle, most) = (times[times.count / 2], times[times.count * 99 / 100])
        return String(format: "%.1f middle, %.1f 99%%, %.1f longest", middle, most, longest)
    }
}
