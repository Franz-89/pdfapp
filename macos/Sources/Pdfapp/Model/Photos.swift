import CoreGraphics
import Foundation
import ImageIO
import PdfappCore
import UniformTypeIdentifiers

/// The photos of an iPhone, which are HEIC: the engine does not read them, the system does. The desk decides when,
/// always away from the main thread.
final class SystemPhotos: PhotoReader {
    private static func source(_ photo: String) throws -> CGImageSource {
        let url = URL(fileURLWithPath: photo) as CFURL
        guard let source = CGImageSourceCreateWithURL(url, nil) else { throw PhotoError.Damaged }
        return source
    }

    /// From what the photo says about itself.
    func size(photo: String) throws -> PageSize {
        let source = try Self.source(photo)
        guard let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
            let width = properties[kCGImagePropertyPixelWidth] as? Float,
            let height = properties[kCGImagePropertyPixelHeight] as? Float
        else { throw PhotoError.Damaged }
        // From 5 to 8 the photo is lying on its side.
        let isTurned = (5...8).contains(properties[kCGImagePropertyOrientation] as? Int ?? 1)
        return PageSize(width: isTurned ? height : width, height: isTurned ? width : height)
    }

    func draw(photo: String, maxPixels: UInt32) throws -> Bitmap {
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: maxPixels,
        ]
        let source = try Self.source(photo)
        guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else {
            throw PhotoError.Damaged
        }
        // Drawn on white, with the bytes in the only order that the desk knows.
        let all = CGRect(x: 0, y: 0, width: image.width, height: image.height)
        var pixels = Data(count: image.width * image.height * 4)
        let isDrawn = pixels.withUnsafeMutableBytes { bytes in
            let context = CGContext(
                data: bytes.baseAddress, width: image.width, height: image.height, bitsPerComponent: 8,
                bytesPerRow: image.width * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
            context?.setFillColor(CGColor(gray: 1, alpha: 1))
            context?.fill(all)
            context?.draw(image, in: all)
            return context != nil
        }
        guard isDrawn else { throw PhotoError.Damaged }
        return Bitmap(width: UInt32(image.width), height: UInt32(image.height), rgba: pixels)
    }

    /// Of what the photo says about itself only how to turn it and its colours are kept: where it was taken must not
    /// end up in a PDF that will be sent to someone. The desk checks it.
    func convert(photo: String, jpeg: String) throws {
        let source = try Self.source(photo)
        let index = CGImageSourceGetPrimaryImageIndex(source)
        guard let image = CGImageSourceCreateImageAtIndex(source, index, nil) else { throw PhotoError.Damaged }
        let properties = CGImageSourceCopyPropertiesAtIndex(source, index, nil) as? [CFString: Any]
        let target = URL(fileURLWithPath: jpeg) as CFURL
        let type = UTType.jpeg.identifier as CFString
        guard let destination = CGImageDestinationCreateWithURL(target, type, 1, nil) else {
            throw PhotoError.CannotWrite
        }
        let options: [CFString: Any] = [
            kCGImageDestinationLossyCompressionQuality: 0.92,
            kCGImagePropertyOrientation: properties?[kCGImagePropertyOrientation] ?? 1,
        ]
        CGImageDestinationAddImage(destination, image, options as CFDictionary)
        guard CGImageDestinationFinalize(destination) else { throw PhotoError.CannotWrite }
    }
}
