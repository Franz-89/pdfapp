import CoreGraphics
import Foundation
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
    var image: CGImage? { image(isOpaque: true) }

    /// `isOpaque` leaves out the transparency, for a picture that has none.
    func image(isOpaque: Bool) -> CGImage? {
        let (width, height) = (Int(width()), Int(height()))
        guard width > 0, height > 0, let pixels = UnsafeRawPointer(bitPattern: UInt(address())),
            let provider = CGDataProvider(
                dataInfo: Unmanaged.passRetained(self).toOpaque(), data: pixels, size: width * height * 4,
                releaseData: { held, _, _ in held.map { Unmanaged<Picture>.fromOpaque($0).release() } })
        else { return nil }
        let alpha: CGImageAlphaInfo = isOpaque ? .noneSkipLast : .last
        return CGImage(
            width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: width * 4,
            space: CGColorSpace(name: CGColorSpace.sRGB)!,
            bitmapInfo: CGBitmapInfo(rawValue: alpha.rawValue), provider: provider,
            decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    }
}
