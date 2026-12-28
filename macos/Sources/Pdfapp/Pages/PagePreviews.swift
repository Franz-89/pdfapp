import AppKit
import PdfappCore

/// Draws the pages in sight, and those about to be. It keeps no queue of what was asked before: at every
/// movement it is told again what is wanted, so scrolling through thousands of pages does not draw those that
/// went by.
@MainActor
final class PagePreviews {
    struct Key: Hashable {
        let file: UUID
        /// See `DocumentItem.version`.
        let version: Int
        let page: Int
        let pixels: UInt32
    }

    private let service: PdfService
    private let executor: Executor
    /// Not `NSImage`, which keeps copies of its own for each size it is shown in.
    private let cache = NSCache<NSString, CGImage>()
    private var wanted: [(key: Key, item: DocumentItem)] = []
    private var drawing: Set<Key> = []
    /// Pages that cannot be drawn: they stay blank, and are not tried for ever.
    private var failed: Set<Key> = []
    private static let limit = 4

    var onReady: ((Key) -> Void)?

    init(service: PdfService, executor: Executor) {
        self.service = service
        self.executor = executor
        cache.totalCostLimit = 96 << 20
    }

    private func name(_ key: Key) -> NSString { "\(key.file) \(key.version) \(key.page) \(key.pixels)" as NSString }

    /// The page in this size, or in another while this one is not ready.
    func image(_ key: Key) -> CGImage? {
        if let exact = cache.object(forKey: name(key)) { return exact }
        for pixels in Thumbnails.sizes.reversed() where pixels != key.pixels {
            let other = Key(file: key.file, version: key.version, page: key.page, pixels: pixels)
            if let image = cache.object(forKey: name(other)) { return image }
        }
        return nil
    }

    /// Says what is needed now, the most urgent first. What is no longer in the list is given up.
    func want(_ pages: [(key: Key, item: DocumentItem)]) {
        wanted = pages.filter { page in
            !drawing.contains(page.key) && !failed.contains(page.key) && cache.object(forKey: name(page.key)) == nil
        }
        drawNext()
    }

    var isIdle: Bool { wanted.isEmpty && drawing.isEmpty }

    private func drawNext() {
        while drawing.count < Self.limit, !wanted.isEmpty {
            let (key, item) = wanted.removeFirst()
            guard drawing.insert(key).inserted else { continue }
            let (service, source, isImage, url) = (service, item.source, item.isImage, item.url)
            executor.background({
                isImage
                    ? Thumbnails.photo(at: url, pixels: key.pixels)
                    : Thumbnails.page(
                        try service.render(source, page: UInt32(key.page), maxPixels: key.pixels))
            }) { [weak self] result in
                guard let self else { return }
                self.drawing.remove(key)
                if case .success(let image?) = result {
                    let cost = image.bytesPerRow * image.height
                    self.cache.setObject(image, forKey: self.name(key), cost: cost)
                    self.onReady?(key)
                } else {
                    self.failed.insert(key)
                }
                self.drawNext()
            }
        }
    }
}
