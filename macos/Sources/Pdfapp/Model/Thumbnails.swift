import AppKit
import ImageIO
import PdfappCore

/// The images of the first pages, made only when asked for and kept within a limit of memory.
@MainActor
final class Thumbnails {
    private let service: PdfService
    private let executor: Executor
    private let cache = NSCache<NSString, CGImage>()

    init(service: PdfService, executor: Executor) {
        self.service = service
        self.executor = executor
        cache.totalCostLimit = 128 << 20
    }

    /// The sizes in which pages are drawn: rounding up means that resizing the window does not draw them
    /// again at every step.
    nonisolated static let sizes: [UInt32] = [256, 384, 512, 768, 1024, 1536]

    nonisolated static func pixels(for length: CGFloat) -> UInt32 {
        sizes.first { CGFloat($0) >= length } ?? sizes.last!
    }

    /// The image, at once if it is ready. Otherwise `done` is called later, unless the operation returned is
    /// cancelled before.
    func image(
        of item: DocumentItem, length: CGFloat, done: @escaping @MainActor (CGImage) -> Void
    ) -> Operation? {
        let pixels = Self.pixels(for: length)
        let key = "\(item.id) \(item.version) \(pixels)" as NSString
        if let ready = cache.object(forKey: key) {
            done(ready)
            return nil
        }
        let (service, source, url, isImage) = (service, item.source, item.url, item.isImage)
        return executor.background({
            isImage
                ? Self.photo(at: url, pixels: pixels)
                : Self.page(try service.render(source, page: 0, maxPixels: pixels))
        }) { [cache] result in
            guard case .success(let image?) = result else { return }
            cache.setObject(image, forKey: key, cost: image.bytesPerRow * image.height)
            done(image)
        }
    }

    nonisolated static func page(_ bitmap: Bitmap) -> CGImage? {
        guard let data = CGDataProvider(data: bitmap.rgba as CFData) else { return nil }
        return CGImage(
            width: Int(bitmap.width), height: Int(bitmap.height), bitsPerComponent: 8, bitsPerPixel: 32,
            bytesPerRow: Int(bitmap.width) * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
            bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue), provider: data,
            decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    }

    nonisolated static func photo(at url: URL, pixels: UInt32) -> CGImage? {
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil) else { return nil }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: pixels,
        ]
        return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
    }
}
