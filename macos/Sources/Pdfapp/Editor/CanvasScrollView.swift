import AppKit
import PdfappCore

/// Scrolls the pages as the system does: its bars, its speed, its end that gives way. What scrolls is an empty view as
/// large as all the pages; the canvas stays in front of it, and is told where it is.
@MainActor
final class CanvasScrollView: NSScrollView {
    let canvas: CanvasView
    private let extent = FlippedView()
    private var isFollowing = false
    /// A hand is scrolling, or what it threw is still moving: past the end it comes back by itself.
    private var isLive = false
    /// The words on the pages that cannot be drawn.
    private var notices: [UInt32: FailedPageView] = [:]
    /// What cannot be written, below the text being written.
    private(set) var warning: WarningView?

    init(_ canvas: CanvasView) {
        self.canvas = canvas
        super.init(frame: .zero)
        drawsBackground = false
        hasVerticalScroller = true
        hasHorizontalScroller = true
        autohidesScrollers = true
        automaticallyAdjustsContentInsets = false
        usesPredominantAxisScrolling = true
        documentView = extent
        extent.setAccessibilityElement(false)
        addSubview(canvas, positioned: .above, relativeTo: contentView)
        contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(
            self, selector: #selector(scrolled), name: NSView.boundsDidChangeNotification, object: contentView)
        for name in [NSScrollView.willStartLiveScrollNotification, NSScrollView.didEndLiveScrollNotification] {
            NotificationCenter.default.addObserver(self, selector: #selector(touched), name: name, object: self)
        }
        canvas.onFrame = { [weak self] in self?.follow($0) }
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override func tile() {
        super.tile()
        if canvas.frame != contentView.frame { canvas.frame = contentView.frame }
    }

    @objc private func touched(_ notification: Notification) {
        isLive = notification.name == NSScrollView.willStartLiveScrollNotification
    }

    /// The nearest place to where the bars are that is not past an end.
    private var inside: CGPoint {
        let seen = contentView.bounds
        func within(_ at: CGFloat, _ whole: CGFloat, _ part: CGFloat) -> CGFloat { min(max(at, 0), max(0, whole - part)) }
        return CGPoint(
            x: within(seen.minX, extent.frame.width, seen.width), y: within(seen.minY, extent.frame.height, seen.height))
    }

    /// The person has scrolled.
    @objc private func scrolled() {
        guard !isFollowing else { return }
        let (at, inside) = (contentView.bounds.origin, inside)
        canvas.setOverscroll(CGPoint(x: at.x - inside.x, y: at.y - inside.y))
        guard let frame = canvas.frameShown else { return }
        // While the pages are fitted they are in the middle, wherever that is.
        let x = frame.isFitted ? frame.scroll.x : inside.x
        if abs(frame.scroll.x - x) > 1e-3 || abs(frame.scroll.y - inside.y) > 1e-3 {
            canvas.workspace.edit { $0.scrollTo(x: x, y: inside.y) }
        }
    }

    /// The pages have moved, or have another size.
    private func follow(_ frame: EditorFrame) {
        isFollowing = true
        defer { isFollowing = false }
        let seen = contentView.bounds.size
        let width = frame.isFitted ? seen.width : max(frame.contentWidth, seen.width)
        let size = NSSize(width: width, height: max(frame.contentHeight, seen.height))
        if extent.frame.size != size { extent.setFrameSize(size) }
        let wanted = CGPoint(x: frame.isFitted ? 0 : frame.scroll.x, y: frame.scroll.y)
        let isThere = abs(inside.x - wanted.x) < 1e-3 && abs(inside.y - wanted.y) < 1e-3
        if !isThere || !isLive, contentView.bounds.origin != wanted { contentView.scroll(to: wanted) }
        let at = contentView.bounds.origin
        canvas.setOverscroll(CGPoint(x: at.x - inside.x, y: at.y - inside.y))
        reflectScrolledClipView(contentView)
        showNotices(frame)
        showWarning(frame)
    }

    private func showWarning(_ frame: EditorFrame) {
        let words = frame.isWriting ? canvas.workspace.canvas.warning() : nil
        let boxes = frame.over.compactMap { over -> CGRect? in
            if case .outline(let quad) = over { quad.bounds } else { nil }
        }
        guard let words, let box = boxes.first else {
            warning?.removeFromSuperview()
            warning = nil
            return
        }
        let shown = warning ?? WarningView()
        if warning == nil {
            warning = shown
            addSubview(shown, positioned: .above, relativeTo: canvas)
        }
        let room = canvas.frame.insetBy(dx: 8, dy: 8)
        let size = shown.show(words, width: min(320, room.width))
        // Above the text when there is no room below.
        let below = box.maxY + 10 + canvas.frame.minY
        let y = below + size.height <= room.maxY ? below : box.minY - 10 - size.height + canvas.frame.minY
        shown.frame = NSRect(
            x: min(max(box.minX + canvas.frame.minX, room.minX), room.maxX - size.width),
            y: min(max(y, room.minY), room.maxY - size.height), width: size.width, height: size.height)
    }

    private func showNotices(_ frame: EditorFrame) {
        let failed = frame.pages.filter { $0.sheet == .failed }
        for (page, notice) in notices where !failed.contains(where: { $0.page == page }) {
            notice.removeFromSuperview()
            notices[page] = nil
        }
        for page in failed {
            let notice = notices[page.page] ?? FailedPageView(canvas.workspace, page: page.page)
            if notices[page.page] == nil {
                notices[page.page] = notice
                addSubview(notice, positioned: .above, relativeTo: canvas)
            }
            let place = page.place.cgRect.offsetBy(dx: canvas.frame.minX, dy: canvas.frame.minY)
            let width = min(place.width - 24, 260)
            notice.isHidden = width < 80
            notice.setFrameSize(NSSize(width: width, height: notice.height(for: width)))
            notice.setFrameOrigin(NSPoint(x: place.midX - width / 2, y: place.minY + 40))
        }
    }
}

/// On a page that cannot be drawn. The paper is white in every theme, and so its words are dark.
@MainActor
private final class FailedPageView: NSView {
    private let column: NSStackView
    private let label: Label

    init(_ workspace: Workspace, page: UInt32) {
        label = Label(workspace.canvas.failedPageText(), color: .secondaryLabelColor)
        label.alignment = .center
        let button = NSButton(title: text("app.action.retry"), target: nil, action: nil)
        button.bezelStyle = .push
        button.onAction { [workspace] in workspace.edit { $0.tryPageAgain(page: page) } }
        column = .vertical([], spacing: 10)
        column.alignment = .centerX
        column.addFullWidth(label)
        column.addArrangedSubview(button)
        super.init(frame: .zero)
        appearance = NSAppearance(named: .aqua)
        column.fill(self)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    func height(for width: CGFloat) -> CGFloat {
        label.preferredMaxLayoutWidth = width
        return column.fittingSize.height
    }
}

/// A line near the text, for as long as it is so.
@MainActor
final class WarningView: NSView {
    private let label = Label("", font: .systemFont(ofSize: 12))
    private let icon = symbolView("exclamationmark.triangle.fill", size: 12, weight: .medium, color: .systemOrange)

    init() {
        super.init(frame: .zero)
        let background = NSVisualEffectView()
        background.material = .popover
        background.state = .active
        background.wantsLayer = true
        background.layer?.cornerRadius = 8
        background.layer?.cornerCurve = .continuous
        background.layer?.borderWidth = 0.5
        background.layer?.borderColor = NSColor.separatorColor.cgColor
        background.fill(self)
        label.followsWidth = false
        for part in [icon, label] as [NSView] { addSubview(part) }
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var isFlipped: Bool { true }
    /// The pointer goes to the page below.
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    var words: String { label.stringValue }

    /// Gives how large it is.
    func show(_ words: String, width: CGFloat) -> NSSize {
        label.stringValue = words
        label.preferredMaxLayoutWidth = width - 44
        let size = label.intrinsicContentSize
        icon.frame = NSRect(x: 10, y: 9, width: 16, height: 14)
        label.frame = NSRect(x: 32, y: 8, width: width - 44, height: size.height)
        return NSSize(width: min(width, ceil(size.width) + 44), height: ceil(size.height) + 16)
    }
}
