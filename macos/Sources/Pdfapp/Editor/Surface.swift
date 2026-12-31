import CoreGraphics
import CoreVideo
import Foundation
import IOSurface

/// Pixels that the graphics card reads where they are painted. An image would be copied, and its colours changed to
/// those of the screen, on the main thread: most of the time of a frame with a large object in the hand.
final class Surface: @unchecked Sendable {
    let width: Int
    let height: Int
    let contents: IOSurface

    private init?(width: Int, height: Int) {
        let row = IOSurfaceAlignProperty(kIOSurfaceBytesPerRow, width * 4)
        guard
            let contents = IOSurface(properties: [
                .width: width, .height: height, .bytesPerElement: 4, .bytesPerRow: row,
                .pixelFormat: kCVPixelFormatType_32BGRA,
            ])
        else { return nil }
        // Without its name the colours would be taken for those of the screen.
        IOSurfaceSetValue(contents, kIOSurfaceColorSpace, CGColorSpace.sRGB)
        self.width = width
        self.height = height
        self.contents = contents
    }

    /// Paints it, from any thread, over a copy of `before` if there is one: that is on the screen, and stays as it is. The
    /// context has y going up.
    func paint(over before: Surface? = nil, _ draw: (CGContext) -> Void) {
        contents.lock(options: [], seed: nil)
        defer { contents.unlock(options: [], seed: nil) }
        if let before {
            before.contents.lock(options: .readOnly, seed: nil)
            contents.baseAddress.copyMemory(from: before.contents.baseAddress, byteCount: contents.bytesPerRow * height)
            before.contents.unlock(options: .readOnly, seed: nil)
        }
        let context = CGContext(
            data: contents.baseAddress, width: width, height: height, bitsPerComponent: 8, bytesPerRow: contents.bytesPerRow,
            space: Painter.colors, bitmapInfo: CGImageAlphaInfo.noneSkipFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)
        context.map(draw)
    }

    /// A copy, for the tests.
    var image: CGImage? {
        contents.lock(options: .readOnly, seed: nil)
        defer { contents.unlock(options: .readOnly, seed: nil) }
        return CGContext(
            data: contents.baseAddress, width: width, height: height, bitsPerComponent: 8, bytesPerRow: contents.bytesPerRow,
            space: Painter.colors, bitmapInfo: CGImageAlphaInfo.noneSkipFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)?
            .makeImage()
    }

    /// Those let go, to be painted again when the screen no longer shows them.
    @MainActor
    final class Pool {
        private var free: [Surface] = []

        func take(width: Int, height: Int) -> Surface? {
            let place = free.firstIndex { $0.width == width && $0.height == height && !$0.contents.isInUse }
            return place.map { free.remove(at: $0) } ?? Surface(width: width, height: height)
        }

        func leave(_ surface: Surface?) {
            guard let surface else { return }
            free.append(surface)
            // A large window has 60 of them.
            if free.count > 64 { free.removeFirst(free.count - 64) }
        }

        func clear() { free = [] }
    }
}
