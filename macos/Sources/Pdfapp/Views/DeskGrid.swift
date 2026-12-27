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
    /// width.
    init(count: Int, in size: CGSize, top: CGFloat = 0, aspect: CGFloat = 1.25) {
        self.count = count
        let aspect = min(max(aspect, Self.aspects.lowerBound), Self.aspects.upperBound)
        let width = max(size.width - 2 * Self.margin, 1)
        let height = max(size.height - top - 2 * Self.margin, 1)

        func cell(_ side: CGFloat) -> CGSize {
            CGSize(
                width: side + 2 * Self.padding,
                height: (side * aspect).rounded() + 2 * Self.padding + Self.captionHeight)
        }
        func columns(_ cell: CGSize) -> Int { max(1, Int(width / cell.width)) }
        func rows(_ columns: Int) -> Int { (count + columns - 1) / max(columns, 1) }

        var side = Self.largest
        while side > Self.smallest {
            let size = cell(side)
            if size.width <= width, CGFloat(rows(columns(size))) * size.height <= height { break }
            side -= 4
        }
        side = max(side, Self.smallest)

        self.cell = cell(side)
        self.columns = min(columns(self.cell), max(count, 1))
        let block = CGSize(
            width: CGFloat(self.columns) * self.cell.width, height: CGFloat(rows(self.columns)) * self.cell.height)
        contentSize = CGSize(width: size.width, height: max(block.height + top + 2 * Self.margin, size.height))
        // A little above the middle looks more centred than the middle.
        let free = max(0, height - block.height)
        origin = CGPoint(
            x: max(Self.margin, ((size.width - block.width) / 2).rounded()),
            y: (top + Self.margin + free * 0.42).rounded())
    }

    func frame(_ index: Int) -> CGRect {
        CGRect(
            x: origin.x + CGFloat(index % columns) * cell.width,
            y: origin.y + CGFloat(index / columns) * cell.height, width: cell.width, height: cell.height)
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

    override func prepare() {
        guard let view = collectionView else { return }
        let count = view.numberOfSections > 0 ? view.numberOfItems(inSection: 0) : 0
        grid = DeskGrid(count: count, in: view.enclosingScrollView?.contentSize ?? view.bounds.size, top: top,
            aspect: aspect)
    }

    override var collectionViewContentSize: NSSize { grid.contentSize }

    override func layoutAttributesForElements(in rect: NSRect) -> [NSCollectionViewLayoutAttributes] {
        guard grid.count > 0 else { return [] }
        let first = max(0, Int((rect.minY - grid.origin.y) / grid.cell.height)) * grid.columns
        let last = min(grid.count, (max(0, Int((rect.maxY - grid.origin.y) / grid.cell.height)) + 1) * grid.columns)
        guard first < last else { return [] }
        return (first..<last).compactMap { layoutAttributesForItem(at: IndexPath(item: $0, section: 0)) }
    }

    override func layoutAttributesForItem(at path: IndexPath) -> NSCollectionViewLayoutAttributes? {
        let attributes = NSCollectionViewLayoutAttributes(forItemWith: path)
        attributes.frame = grid.frame(path.item)
        return attributes
    }

    override func layoutAttributesForDropTarget(at point: NSPoint) -> NSCollectionViewLayoutAttributes? {
        layoutAttributesForInterItemGap(before: IndexPath(item: grid.gap(at: point), section: 0))
    }

    override func layoutAttributesForInterItemGap(before path: IndexPath) -> NSCollectionViewLayoutAttributes? {
        let attributes = NSCollectionViewLayoutAttributes(forInterItemGapBefore: path)
        // At the end of a full row the line goes after its last document, not at the start of the next.
        let isAfterLast = path.item == grid.count && path.item > 0
        let frame = grid.frame(isAfterLast ? path.item - 1 : path.item)
        attributes.frame = CGRect(
            x: (isAfterLast ? frame.maxX : frame.minX) - 1.5, y: frame.minY + 8, width: 3,
            height: frame.height - DeskGrid.captionHeight - 8)
        return attributes
    }

    override func shouldInvalidateLayout(forBoundsChange newBounds: NSRect) -> Bool { true }
}
