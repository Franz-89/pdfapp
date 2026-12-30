import Foundation
import ImageIO
import PdfappCore
import UniformTypeIdentifiers

/// The photos of an iPhone, which are HEIC: the engine does not read them, the system does. They become JPEG
/// just before a job.
enum Photos {
    static func needsConversion(_ url: URL) -> Bool {
        ["heic", "heif"].contains(url.pathExtension.lowercased())
    }

    /// Writes a photo as JPEG, with the same name, in `folder`. Blocks.
    ///
    /// Of what the photo says about itself only how to turn it and its colours are kept: where it was taken
    /// must not end up in a PDF that will be sent to someone.
    static func convert(_ url: URL, to folder: URL) throws -> URL {
        let target = folder.appendingPathComponent(url.deletingPathExtension().lastPathComponent + ".jpg")
        try write(url, asJpeg: target)
        return target
    }

    /// The same, in a file with any name.
    static func write(_ url: URL, asJpeg target: URL) throws {
        func damaged() -> CoreError {
            let message = "\(url.lastPathComponent): \(text("error.damaged-image"))"
            return .Failed(failure: Failure(kind: .other, code: "damaged-image", message: message))
        }
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil) else { throw damaged() }
        let index = CGImageSourceGetPrimaryImageIndex(source)
        guard let image = CGImageSourceCreateImageAtIndex(source, index, nil) else { throw damaged() }
        let properties = CGImageSourceCopyPropertiesAtIndex(source, index, nil) as? [CFString: Any]

        let type = UTType.jpeg.identifier as CFString
        guard let destination = CGImageDestinationCreateWithURL(target as CFURL, type, 1, nil) else {
            throw CocoaError(.fileWriteUnknown)
        }
        let options: [CFString: Any] = [
            kCGImageDestinationLossyCompressionQuality: 0.92,
            kCGImagePropertyOrientation: properties?[kCGImagePropertyOrientation] ?? 1,
        ]
        CGImageDestinationAddImage(destination, image, options as CFDictionary)
        guard CGImageDestinationFinalize(destination) else { throw CocoaError(.fileWriteUnknown) }
    }

    /// How large an image is as displayed, from what it says about itself. Blocks.
    static func size(of url: URL) -> PageSize? {
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
            let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
            let width = properties[kCGImagePropertyPixelWidth] as? Double,
            let height = properties[kCGImagePropertyPixelHeight] as? Double
        else { return nil }
        // From 5 to 8 the photo is lying on its side.
        let orientation = properties[kCGImagePropertyOrientation] as? Int ?? 1
        let isTurned = (5...8).contains(orientation)
        return PageSize(width: Float(isTurned ? height : width), height: Float(isTurned ? width : height))
    }

    /// A document with an image as its only page, as "merge" would make it. Blocks.
    static func page(from url: URL, with service: PdfService) throws -> (url: URL, folder: PrivateFolder) {
        let folder = try PrivateFolder()
        let image = needsConversion(url) ? try convert(url, to: folder.url) : url
        let end = End()
        let request = JobRequest(
            tool: "images-to-pdf", files: [SourceFile(path: image.path, password: nil)], options: [],
            destination: folder.url.path)
        let job = try service.submit(request, listener: end)
        withExtendedLifetime(job) { end.wait() }
        if let failure = end.outcome?.failure { throw CoreError.Failed(failure: failure) }
        guard let made = end.outcome?.outputs.first else { throw CocoaError(.fileWriteUnknown) }
        // The result of the next job takes its name from this file.
        let name = url.deletingPathExtension().lastPathComponent + ".pdf"
        let target = folder.url.appendingPathComponent(name)
        try FileManager.default.moveItem(at: URL(fileURLWithPath: made), to: target)
        return (target, folder)
    }

    /// Waits for the end of a job.
    private final class End: JobListener, @unchecked Sendable {
        private let semaphore = DispatchSemaphore(value: 0)
        private(set) var outcome: Outcome?

        func progress(done: UInt32, total: UInt32) {}
        func fileDone(outcome: Outcome) { self.outcome = outcome }
        func finished(cancelled: Bool) { semaphore.signal() }
        func wait() { semaphore.wait() }
    }

    /// The files of a job with the photos converted, each in its own folder because two may have the same
    /// name. Gives back the same files when there is nothing to convert. Blocks.
    static func prepare(_ files: [SourceFile], isStopped: @escaping () -> Bool) throws -> Prepared {
        let photos = files.indices.filter { needsConversion(URL(fileURLWithPath: files[$0].path)) }
        guard !photos.isEmpty else { return Prepared(files: files, originals: [:], folder: nil) }
        let folder = try PrivateFolder()
        let results = Results(count: photos.count)
        DispatchQueue.concurrentPerform(iterations: photos.count) { step in
            if isStopped() || results.hasFailed { return }
            let result = Result {
                let inside = folder.url.appendingPathComponent(String(step), isDirectory: true)
                try FileManager.default.createDirectory(at: inside, withIntermediateDirectories: false)
                return try convert(URL(fileURLWithPath: files[photos[step]].path), to: inside)
            }
            results.set(step, result)
        }
        var prepared = files
        var originals: [String: String] = [:]
        for (step, index) in photos.enumerated() {
            guard let converted = try results.get(step) else { continue }
            prepared[index].path = converted.path
            originals[converted.path] = files[index].path
        }
        return Prepared(files: prepared, originals: originals, folder: folder)
    }

    struct Prepared {
        let files: [SourceFile]
        /// From the converted file to the photo.
        let originals: [String: String]
        /// Holds the converted files as long as it is there.
        let folder: PrivateFolder?
    }

    private final class Results: @unchecked Sendable {
        private let lock = NSLock()
        private var results: [Result<URL, Error>?]

        init(count: Int) { results = Array(repeating: nil, count: count) }

        func set(_ index: Int, _ result: Result<URL, Error>) { lock.withLock { results[index] = result } }
        func get(_ index: Int) throws -> URL? { try lock.withLock { results[index] }?.get() }
        var hasFailed: Bool {
            lock.withLock { results.contains { if case .failure? = $0 { true } else { false } } }
        }
    }
}
