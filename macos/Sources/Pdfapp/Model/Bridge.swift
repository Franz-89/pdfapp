import CoreGraphics
import Foundation
import ImageIO
import PdfappCore

/// Takes the word of the background, which comes from any thread, to the main one.
final class MainWaker: Waker {
    private let answer: @MainActor @Sendable () -> Void

    init(_ answer: @escaping @MainActor @Sendable () -> Void) { self.answer = answer }

    func wake() {
        DispatchQueue.main.async { [answer] in MainActor.assumeIsolated { answer() } }
    }
}

extension Picture {
    /// The same pixels, not a copy: the image holds the picture for as long as it needs them.
    var image: CGImage? {
        let (width, height) = (Int(width()), Int(height()))
        guard width > 0, height > 0, let pixels = UnsafeRawPointer(bitPattern: UInt(address())),
            let provider = CGDataProvider(
                dataInfo: Unmanaged.passRetained(self).toOpaque(), data: pixels, size: width * height * 4,
                releaseData: { held, _, _ in held.map { Unmanaged<Picture>.fromOpaque($0).release() } })
        else { return nil }
        return CGImage(
            width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: width * 4,
            space: CGColorSpace(name: CGColorSpace.sRGB)!,
            bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue), provider: provider,
            decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    }
}

/// The photos that the engine does not read, read by the system.
final class SystemPhotos: PhotoReader {
    func size(photo: String) throws -> PageSize {
        guard let size = Photos.size(of: URL(fileURLWithPath: photo)) else { throw PhotoError.Damaged }
        return size
    }

    func draw(photo: String, maxPixels: UInt32) throws -> Bitmap {
        guard let image = Thumbnails.photo(at: URL(fileURLWithPath: photo), pixels: maxPixels) else {
            throw PhotoError.Damaged
        }
        // Drawn on white in the only order of bytes that the desk knows.
        var pixels = Data(count: image.width * image.height * 4)
        let isDrawn = pixels.withUnsafeMutableBytes { bytes in
            guard let context = CGContext(
                data: bytes.baseAddress, width: image.width, height: image.height, bitsPerComponent: 8,
                bytesPerRow: image.width * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
            else { return false }
            let all = CGRect(x: 0, y: 0, width: image.width, height: image.height)
            context.setFillColor(CGColor(gray: 1, alpha: 1))
            context.fill(all)
            context.draw(image, in: all)
            return true
        }
        guard isDrawn else { throw PhotoError.Damaged }
        return Bitmap(width: UInt32(image.width), height: UInt32(image.height), rgba: pixels)
    }

    func convert(photo: String, jpeg: String) throws {
        do {
            try Photos.write(URL(fileURLWithPath: photo), asJpeg: URL(fileURLWithPath: jpeg))
        } catch is CocoaError {
            throw PhotoError.CannotWrite
        } catch {
            throw PhotoError.Damaged
        }
    }
}
