import AppKit

/// Measures the pages of a long document. With `PDFAPP_MEASURE_PAGES=file.pdf` in the environment it puts the file
/// in the window with "organize", waits for the first page to be drawn, scrolls to the end a part of the screen at
/// every frame, prints the times, waits two seconds for whoever measures the memory, and quits.
@MainActor
final class PagesTime {
    static func reportIfAsked(_ controller: MainWindowController) {
        guard let file = ProcessInfo.processInfo.environment["PDFAPP_MEASURE_PAGES"] else { return }
        let measure = PagesTime(controller)
        // When the window can answer, and the engine is ready.
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { measure.begin(URL(fileURLWithPath: file)) }
    }

    private let controller: MainWindowController
    private var start = CACurrentMediaTime()
    private var frames: [Double] = []
    private var late: [Double] = []

    private init(_ controller: MainWindowController) { self.controller = controller }

    private var grid: DeskCollectionView? {
        func find(_ view: NSView) -> DeskCollectionView? {
            if let grid = view as? DeskCollectionView, grid.delegate is PageGridController { return grid }
            return view.subviews.lazy.compactMap(find).first
        }
        return controller.window?.contentView.flatMap(find)
    }

    private func isDrawn(_ place: Int) -> Bool {
        (grid?.item(at: place) as? PageCell)?.pageView.sheet.image != nil
    }

    private func begin(_ file: URL) {
        controller.window?.setContentSize(NSSize(width: 1200, height: 800))
        let organize = NSMenuItem()
        organize.representedObject = "organize"
        controller.chooseTool(organize)
        start = CACurrentMediaTime()
        controller.workspace.add([file])
        waitForTheFirst()
    }

    private func waitForTheFirst() {
        guard isDrawn(0) else {
            return DispatchQueue.main.asyncAfter(deadline: .now() + 0.001) { self.waitForTheFirst() }
        }
        print("first-page-ms \(Int((CACurrentMediaTime() - start) * 1000))")
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { self.scroll() }
    }

    /// One frame: what the window does for it, and how late the next one comes.
    private func scroll() {
        guard let grid, let clip = grid.enclosingScrollView?.contentView else { return finish() }
        let last = grid.frame.height - clip.bounds.height
        let place = clip.bounds.minY + clip.bounds.height * 0.25
        guard place < last else { return finish() }
        let before = CACurrentMediaTime()
        grid.scroll(NSPoint(x: 0, y: place))
        controller.window?.layoutIfNeeded()
        controller.window?.displayIfNeeded()
        CATransaction.flush()
        frames.append(CACurrentMediaTime() - before)
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.0 / 60) {
            self.late.append(CACurrentMediaTime() - before)
            self.scroll()
        }
    }

    private func finish() {
        func told(_ times: [Double]) -> String {
            let times = times.sorted().map { $0 * 1000 }
            guard let longest = times.last else { return "none" }
            let (middle, most) = (times[times.count / 2], times[times.count * 99 / 100])
            return String(format: "%.1f middle, %.1f 99%%, %.1f longest", middle, most, longest)
        }
        print("frames \(frames.count), work-ms \(told(frames)); from one to the next \(told(late))")
        print("ready \(getpid())\(Unseen.remark)")
        fflush(stdout)
        DispatchQueue.main.asyncAfter(deadline: .now() + 2) { exit(0) }
    }
}
