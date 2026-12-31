import AppKit
import PdfappCore
import ImageIO
import UniformTypeIdentifiers

/// Pictures from other programs: dropped on a page, pasted, or chosen among the files.
extension CanvasView {
    /// What a page takes, besides files: the pixels themselves, or a file that the other program has still to make.
    static let droppedTypes: [NSPasteboard.PasteboardType] =
        [.fileURL, .png, .tiff, jpeg, heic] + NSFilePromiseReceiver.readableDraggedTypes.map { .init($0) }
    static let jpeg = NSPasteboard.PasteboardType(UTType.jpeg.identifier)
    static let heic = NSPasteboard.PasteboardType(UTType.heic.identifier)

    static func isImage(_ url: URL) -> Bool {
        UTType(filenameExtension: url.pathExtension)?.conforms(to: .image) ?? false
    }

    /// A picture that the Mac reads and a PDF does not hold, such as a TIFF.
    static func isOtherImage(_ url: URL) -> Bool {
        guard let type = UTType(filenameExtension: url.pathExtension), type.conforms(to: .image) else { return false }
        return ![UTType.jpeg, .png, .heic, .heif].contains { type.conforms(to: $0) }
            && (CGImageSourceCopyTypeIdentifiers() as? [String] ?? []).contains(type.identifier)
    }

    /// Whether there is a picture in the file, by taking a small one out of it.
    static func canRead(_ url: URL) -> Bool {
        let small = [kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceThumbnailMaxPixelSize: 32] as [CFString: Any]
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil) else { return false }
        return CGImageSourceCreateThumbnailAtIndex(source, 0, small as CFDictionary) != nil
    }

    /// The same picture as a PNG, the right way up. Slow with a large one.
    nonisolated static func converted(_ url: URL) -> Data? {
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
            let about = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
            let width = about[kCGImagePropertyPixelWidth] as? Int, let height = about[kCGImagePropertyPixelHeight] as? Int,
            let image = CGImageSourceCreateThumbnailAtIndex(
                source, 0,
                [
                    kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true,
                    kCGImageSourceThumbnailMaxPixelSize: max(width, height),
                ] as [CFString: Any] as CFDictionary)
        else { return nil }
        return NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])
    }

    /// Pictures of any kind that the Mac reads. Those let go on a page have a point, and one can take the place of
    /// another.
    func addImages(_ files: [URL], at: EditorPoint?, isDropped: Bool = false) {
        let others = files.filter(Self.isOtherImage)
        let usual = files.filter { !others.contains($0) }
        // More than one that come separately must not each take the place of the same image.
        let arrival = at.map { isDropped && files.count == 1 ? Arrival.dropped($0) : .added($0) } ?? .added(nil)
        if !usual.isEmpty { bring(usual, arrival) }
        for file in others {
            DispatchQueue.global(qos: .userInitiated).async { [weak self] in
                let bytes = Self.converted(file)
                DispatchQueue.main.async {
                    MainActor.assumeIsolated {
                        // One that cannot be read is told as every other: by its name.
                        if let bytes { self?.bring(bytes, arrival) } else { self?.bring([file], arrival) }
                    }
                }
            }
        }
    }

    enum Arrival {
        /// Chosen or pasted.
        case added(EditorPoint?)
        case dropped(EditorPoint)
    }

    private func bring(_ files: [URL], _ at: Arrival) {
        let paths = files.map(\.path)
        workspace.edit {
            switch at {
            case .added(let at): $0.addImages(paths: paths, at: at)
            case .dropped(let at): $0.dropImages(paths: paths, at: at)
            }
        }
    }

    private func bring(_ bytes: Data, _ at: Arrival) {
        workspace.edit {
            switch at {
            case .added(let at): $0.addImageBytes(bytes: bytes, at: at)
            case .dropped(let at): $0.dropImageBytes(bytes: bytes, at: at)
            }
        }
    }

    // MARK: Dropped

    private func files(_ board: NSPasteboard) -> [URL] {
        board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
    }

    override func draggingEntered(_ info: NSDraggingInfo) -> NSDragOperation { held(info) }
    override func draggingUpdated(_ info: NSDraggingInfo) -> NSDragOperation { held(info) }
    override func draggingExited(_ info: NSDraggingInfo?) { over.isTaken = false }
    override func draggingEnded(_ info: NSDraggingInfo) { over.isTaken = false }

    /// Marks what one picture let go here would take the place of.
    private func held(_ info: NSDraggingInfo) -> NSDragOperation {
        let operation = operation(info)
        let at = EditorPoint(convert(info.draggingLocation, from: nil))
        over.isTaken = operation != [] && workspace.canvas.dropTarget(at: at) != nil && isOnePicture(info.draggingPasteboard)
        return operation
    }

    private func isOnePicture(_ board: NSPasteboard) -> Bool {
        let files = files(board)
        if !files.isEmpty { return files.count == 1 && Self.isImage(files[0]) }
        return (board.pasteboardItems?.count ?? 1) == 1
    }

    private func operation(_ info: NSDraggingInfo) -> NSDragOperation {
        guard workspace.desk.canAddFiles() else { return [] }
        let files = files(info.draggingPasteboard)
        // With files the names say what they are, and not the picture that some programs put beside them.
        guard files.isEmpty else {
            return files.contains(where: Self.isOtherImage) || workspace.desk.couldDrop(paths: files.map(\.path)) ? .copy : []
        }
        return info.draggingPasteboard.availableType(from: Self.droppedTypes) != nil ? .copy : []
    }

    override func performDragOperation(_ info: NSDraggingInfo) -> Bool {
        over.isTaken = false
        window?.makeKeyAndOrderFront(nil)
        window?.makeFirstResponder(self)
        return drop(info.draggingPasteboard, at: EditorPoint(convert(info.draggingLocation, from: nil)))
    }

    /// Pictures go where they are let go; the desk says what to do with everything else.
    func drop(_ board: NSPasteboard, at: EditorPoint) -> Bool {
        let files = files(board)
        if !files.isEmpty {
            let images = files.filter(Self.isImage)
            let others = files.filter { !Self.isImage($0) }
            if !images.isEmpty { addImages(images, at: at, isDropped: true) }
            if !others.isEmpty { workspace.add(others) }
            return true
        }
        if let bytes = Self.picture(board) {
            bring(bytes, .dropped(at))
            return true
        }
        let promises = board.readObjects(forClasses: [NSFilePromiseReceiver.self]) as? [NSFilePromiseReceiver] ?? []
        promises.forEach { receive($0, promises.count == 1 ? .dropped(at) : .added(at)) }
        return !promises.isEmpty
    }

    /// A program such as Photos makes the file only now. It is read at once, and not kept.
    private func receive(_ promise: NSFilePromiseReceiver, _ at: Arrival) {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        guard (try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)) != nil else { return }
        let queue = OperationQueue()
        promise.receivePromisedFiles(atDestination: folder, options: [:], operationQueue: queue) { [weak self] url, error in
            let bytes = error == nil ? try? Data(contentsOf: url) : nil
            try? FileManager.default.removeItem(at: folder)
            guard let bytes else { return }
            DispatchQueue.main.async {
                MainActor.assumeIsolated { self?.bring(bytes, at) }
            }
        }
    }

    /// The pixels of a picture as a file that the engine reads: as they are, when it can, and otherwise as a PNG.
    static func picture(_ board: NSPasteboard) -> Data? {
        for type in [jpeg, heic, .png] {
            if let bytes = board.data(forType: type) { return bytes }
        }
        guard let bytes = board.data(forType: .tiff) else { return nil }
        return NSBitmapImageRep(data: bytes)?.representation(using: .png, properties: [:])
    }

    // MARK: Chosen

    func chooseImages() {
        guard let window, window.attachedSheet == nil else { return }
        let picker = NSOpenPanel()
        // One takes the place of one.
        picker.allowsMultipleSelection = !workspace.canvas.can(command: .replaceImage)
        picker.allowedContentTypes = [.jpeg, .png, .heic, .heif, .tiff]
        picker.beginSheetModal(for: window) { [weak self] answer in
            guard let self, answer == .OK else { return }
            self.addImages(picker.urls, at: nil)
            self.window?.makeFirstResponder(self)
        }
    }
}
