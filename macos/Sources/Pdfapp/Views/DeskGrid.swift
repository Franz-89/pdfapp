import AppKit

/// Where the documents go on the desk. They are as large as they can be while all of them are visible, down
/// to a size that is still readable; from there on the desk scrolls.
struct DeskGrid: Equatable {
    static let largest: CGFloat = 300
    static let smallest: CGFloat = 124
    /// Room for the name and the line under it.
    static let captionHeight: CGFloat = 74
    static let padding: CGFloat = 10
    static let margin: CGFloat = 20
    /// Height of the sheets for their width: from slides to portrait pages.
    static let aspects: ClosedRange<CGFloat> = 0.7...1.25

    let count: Int
    let columns: Int
    let cell: CGSize
    let origin: CGPoint
    let contentSize: CGSize

    /// `top` is the part of the space covered by the toolbar, `aspect` the height of the tallest page for its
    /// width. With a `side` the sheets have that width, whatever their number. `shift` moves everything to the
    /// right.
    init(
        count: Int, in size: CGSize, top: CGFloat = 0, aspect: CGFloat = 1.25, side fixed: CGFloat? = nil,
        caption: CGFloat = captionHeight, shift: CGFloat = 0
    ) {
        self.count = count
        let aspect = min(max(aspect, Self.aspects.lowerBound), Self.aspects.upperBound)
        let width = max(size.width - 2 * Self.margin, 1)
        let height = max(size.height - top - 2 * Self.margin, 1)

        func cell(_ side: CGFloat) -> CGSize {
            CGSize(
                width: side + 2 * Self.padding,
                height: (side * aspect).rounded() + 2 * Self.padding + caption)
        }
        func columns(_ cell: CGSize) -> Int { max(1, Int(width / cell.width)) }
        func rows(_ columns: Int) -> Int { (count + columns - 1) / max(columns, 1) }

        var side = Self.largest
        while side > Self.smallest {
            let size = cell(side)
            if size.width <= width, CGFloat(rows(columns(size))) * size.height <= height { break }
            side -= 4
        }
        side = fixed.map { min($0, width - 2 * Self.padding) } ?? max(side, Self.smallest)

        self.cell = cell(side)
        self.columns = min(columns(self.cell), max(count, 1))
        let block = CGSize(
            width: CGFloat(self.columns) * self.cell.width, height: CGFloat(rows(self.columns)) * self.cell.height)
        contentSize = CGSize(width: size.width, height: max(block.height + top + 2 * Self.margin, size.height))
        // A little above the middle looks more centred than the middle.
        let free = max(0, height - block.height)
        origin = CGPoint(
            x: max(Self.margin, ((size.width - block.width) / 2).rounded()) + shift,
            y: (top + Self.margin + free * 0.42).rounded())
    }

    func frame(_ index: Int) -> CGRect {
        CGRect(
            x: origin.x + CGFloat(index % columns) * cell.width,
            y: origin.y + CGFloat(index / columns) * cell.height, width: cell.width, height: cell.height)
    }

    /// The documents in some rows, those that a rectangle touches.
    func range(in rect: CGRect) -> Range<Int> {
        guard count > 0, rect.maxY > origin.y else { return 0..<0 }
        let first = max(0, Int((rect.minY - origin.y) / cell.height)) * columns
        let last = min(count, (Int((rect.maxY - origin.y) / cell.height) + 1) * columns)
        return first < last ? first..<last : 0..<0
    }

    /// The position between two documents nearest to a point: from 0, before the first, to `count`.
    func gap(at point: CGPoint) -> Int {
        guard count > 0 else { return 0 }
        let row = max(0, min((count - 1) / columns, Int((point.y - origin.y) / cell.height)))
        let column = max(0, min(columns, Int(((point.x - origin.x) / cell.width).rounded())))
        return min(row * columns + column, count)
    }

    /// The document reached from another with an arrow key.
    func neighbour(of index: Int, _ direction: Direction) -> Int {
        let target =
            switch direction {
            case .left: index - 1
            case .right: index + 1
            case .up: index - columns
            case .down: index + columns
            }
        return (0..<count).contains(target) ? target : index
    }

    enum Direction { case left, right, up, down }
}

/// The grid as a collection view wants it.
final class DeskLayout: NSCollectionViewLayout {
    private(set) var grid = DeskGrid(count: 0, in: .zero)
    /// The part of the view under the toolbar.
    var top: CGFloat = 0
    /// Of the tallest page on the desk: landscape pages alone need lower rows.
    var aspect: CGFloat = 1.25

    /// Called after the places have changed, whatever the reason: the pictures may need another size. Not from
    /// inside the layout, where the items cannot be touched.
    var onChange: (@MainActor () -> Void)?

    override func prepare() {
        guard let view = collectionView else { return }
        let before = grid
        defer {
            if grid.cell != before.cell || grid.columns != before.columns || grid.count != before.count {
                DispatchQueue.main.async { [weak self] in MainActor.assumeIsolated { self?.onChange?() } }
            }
        }
        let count = view.numberOfSections > 0 ? view.numberOfItems(inSection: 0) : 0
        grid = DeskGrid(count: count, in: view.enclosingScrollView?.contentSize ?? view.bounds.size, top: top,
            aspect: aspect, side: side, caption: caption,
            shift: shift)
    }

    /// A fixed width for the sheets, chosen by the person.
    var side: CGFloat?
    var caption = DeskGrid.captionHeight
    var shift: CGFloat = 0

    override var collectionViewContentSize: NSSize { grid.contentSize }

    override func layoutAttributesForElements(in rect: NSRect) -> [NSCollectionViewLayoutAttributes] {
        grid.range(in: rect).compactMap { layoutAttributesForItem(at: IndexPath(item: $0, section: 0)) }
    }

    override func layoutAttributesForItem(at path: IndexPath) -> NSCollectionViewLayoutAttributes? {
        let attributes = NSCollectionViewLayoutAttributes(forItemWith: path)
        attributes.frame = grid.frame(path.item)
        return attributes
    }

    /// Scrolling changes nothing: only another size does.
    override func shouldInvalidateLayout(forBoundsChange newBounds: NSRect) -> Bool {
        newBounds.size != (collectionView?.bounds.size ?? .zero)
    }
}

extension NSCollectionView {
    /// Shows other items, all at once.
    ///
    /// The usual way, a data source that applies the differences with an animation, aborts the program when
    /// another change arrives while the first is still moving and the view was scrolled meanwhile: AppKit then
    /// calls a method that it does not have (`set_hasStaleVisibleCells:`, macOS 27.3). Loading everything again
    /// never goes there, and costs only the cells in sight. The change is softened by the layer, which knows
    /// nothing of the items.
    func reloadSoftly(_ isSoft: Bool) {
        reloadData()
        guard isSoft, window != nil, !Motion.isReduced else { return }
        let fade = CATransition()
        fade.type = .fade
        fade.duration = 0.15
        layer?.add(fade, forKey: "change")
    }
}

/// The line that shows where what is being dragged will go.
final class InsertionMark: NSView {
    private let line = CALayer()
    private let head = CALayer()

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        line.cornerRadius = 1.5
        head.cornerRadius = 5
        head.borderWidth = 3
        layer?.addSublayer(line)
        layer?.addSublayer(head)
        isHidden = true
        setAccessibilityElement(false)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var isFlipped: Bool { true }
    override var wantsUpdateLayer: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func updateLayer() {
        line.backgroundColor = NSColor.controlAccentColor.cgColor
        head.borderColor = NSColor.controlAccentColor.cgColor
        head.backgroundColor = NSColor.desk.cgColor
    }

    /// Goes before the document at `gap`, in the middle of the space `offset` away from its edge.
    func show(at gap: Int, in grid: DeskGrid, offset: CGFloat, caption: CGFloat) {
        guard grid.count > 0 else { return isHidden = true }
        // At the end of a full row it goes after its last document, not alone on the next.
        let isAfterLast = gap == grid.count
        let cell = grid.frame(isAfterLast ? gap - 1 : gap)
        let x = (isAfterLast ? cell.maxX : cell.minX) + offset
        frame = CGRect(x: x - 5, y: cell.minY + 2, width: 10, height: cell.height - caption - 2)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        line.frame = CGRect(x: 3.5, y: 9, width: 3, height: max(0, bounds.height - 9))
        head.frame = CGRect(x: 0, y: 0, width: 10, height: 10)
        CATransaction.commit()
        isHidden = false
    }
}
