import CoreGraphics
import Foundation
import ImageIO
import PdfappCore

/// A file on the desk of the window: one that was added, or a result.
@MainActor
final class DocumentItem {
    enum State: Equatable {
        /// Being opened for the first time.
        case checking
        case pdf(Document)
        case image(PageSize)
        case locked
        case failed(Failure)
    }

    nonisolated let id = UUID()
    nonisolated let url: URL
    nonisolated let isImage: Bool
    nonisolated let bytes: UInt64
    /// The image this document was made from, when the app made it to take its page.
    nonisolated let origin: URL?
    /// Where that document is, for as long as it is needed.
    private let folder: PrivateFolder?
    var password: String?
    var state: State = .checking
    /// How the file was when it was opened.
    var stamp: FileStamp?
    /// Grows when the file has changed on the disk: the pictures drawn before are of another document.
    var version = 0
    /// Why the last job failed on this file.
    var jobFailure: String?

    init(url: URL, password: String? = nil, origin: URL? = nil, folder: PrivateFolder? = nil) {
        self.url = url
        self.origin = origin
        self.folder = folder
        self.password = password
        isImage = url.pathExtension.lowercased() != "pdf"
        let size = try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize
        bytes = UInt64(size ?? 0)
    }

    var source: SourceFile { SourceFile(path: url.path, password: password) }

    var name: String { FileManager.default.displayName(atPath: (origin ?? url).path) }

    var pageCount: Int? {
        switch state {
        case .pdf(let document): document.pages.count
        case .image: 1
        default: nil
        }
    }

    /// The size of the first page, to draw a sheet of the right shape before its image is ready.
    var firstPage: PageSize? {
        switch state {
        case .pdf(let document): document.pages.first
        case .image(let size): size
        default: nil
        }
    }

    var isFailed: Bool {
        if case .failed = state { true } else { false }
    }

    var document: Document? {
        if case .pdf(let document) = state { document } else { nil }
    }

    /// What to know about it before working on it, in a word.
    var mark: String? {
        guard let document else { return nil }
        let marks = [
            document.damaged ? text("app.file.damaged") : nil, document.signed ? text("app.file.signed") : nil,
        ]
        let known = marks.compactMap { $0 }
        return known.isEmpty ? nil : known.joined(separator: " · ")
    }

    /// The line under the name.
    var caption: String {
        switch state {
        case .checking: return " "
        case .locked: return text("app.file.locked")
        case .failed(let failure): return failure.message
        case .image: return fileSize(bytes)
        case .pdf(let document):
            return counted("app.pages", document.pages.count) + " · " + fileSize(bytes)
        }
    }
}

extension DocumentItem.State {
    /// How an image is, read by the system. Blocks.
    static func ofImage(at url: URL) -> DocumentItem.State {
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
            let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
            let width = properties[kCGImagePropertyPixelWidth] as? Double,
            let height = properties[kCGImagePropertyPixelHeight] as? Double
        else {
            return .failed(
                Failure(kind: .other, code: "damaged-image", message: text("error.damaged-image")))
        }
        // From 5 to 8 the photo is lying on its side.
        let orientation = properties[kCGImagePropertyOrientation] as? Int ?? 1
        let isTurned = (5...8).contains(orientation)
        return .image(
            PageSize(width: Float(isTurned ? height : width), height: Float(isTurned ? width : height)))
    }
}
