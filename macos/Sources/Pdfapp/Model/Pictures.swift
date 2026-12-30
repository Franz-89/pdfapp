import CoreGraphics
import PdfappCore

/// The pictures of the pages on screen, as images. The desk draws them and keeps those that may be needed again;
/// here is only what is in sight, so that the same page is always the same image and is not sent to the screen
/// twice.
@MainActor
final class Pictures {
    fileprivate(set) var wanted: [PreviewRequest] = []
    private var images: [PreviewRequest: (address: UInt64, image: CGImage)] = [:]
    var desk: Desk?

    /// The page in this size, or in another while this one is not ready.
    func image(_ request: PreviewRequest) -> CGImage? {
        guard let picture = desk?.preview(request: request) else {
            images[request] = nil
            return nil
        }
        // Where the pixels are tells the pictures apart: an image keeps its own, so no other can be there.
        let address = picture.address()
        if let known = images[request], known.address == address { return known.image }
        let image = picture.image
        images[request] = image.map { (address, $0) }
        return image
    }

    /// Says what is needed now, the most urgent first. What is no longer in the list is given up.
    func want(_ requests: [PreviewRequest]) {
        guard requests != wanted else { return }
        wanted = requests
        let kept = Set(requests)
        images = images.filter { kept.contains($0.key) }
        desk?.wantPreviews(wanted: requests)
    }
}

extension Range where Bound == Int {
    /// What is in sight first, then what is just below and above.
    static func bySight(_ seen: Range<Int>, around: Range<Int>) -> [Int] {
        guard !seen.isEmpty else { return [] }
        return Array(seen) + Array(seen.upperBound..<Swift.max(seen.upperBound, around.upperBound))
            + Array(Swift.min(around.lowerBound, seen.lowerBound)..<seen.lowerBound)
    }
}
