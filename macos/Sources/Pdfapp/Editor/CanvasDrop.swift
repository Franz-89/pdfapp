import AppKit
import PdfappCore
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

    // MARK: Dropped

    private func files(_ board: NSPasteboard) -> [URL] {
        board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
    }

    override func draggingEntered(_ info: NSDraggingInfo) -> NSDragOperation { operation(info) }
    override func draggingUpdated(_ info: NSDraggingInfo) -> NSDragOperation { operation(info) }

    private func operation(_ info: NSDraggingInfo) -> NSDragOperation {
        guard workspace.desk.canAddFiles() else { return [] }
        let files = files(info.draggingPasteboard)
        // With files the names say what they are, and not the picture that some programs put beside them.
        guard files.isEmpty else {
            return files.contains { Self.isImage($0) || workspace.desk.canAdd(path: $0.path) } ? .copy : []
        }
        return info.draggingPasteboard.availableType(from: Self.droppedTypes) != nil ? .copy : []
    }

    override func performDragOperation(_ info: NSDraggingInfo) -> Bool {
        window?.makeKeyAndOrderFront(nil)
        window?.makeFirstResponder(self)
        return drop(info.draggingPasteboard, at: EditorPoint(convert(info.draggingLocation, from: nil)))
    }

    /// Pictures go where they are let go; the desk says what to do with everything else.
    func drop(_ board: NSPasteboard, at: EditorPoint?) -> Bool {
        let files = files(board)
        if !files.isEmpty {
            let images = files.filter(Self.isImage)
            let others = files.filter { !Self.isImage($0) }
            if !images.isEmpty { workspace.edit { $0.addImages(paths: images.map(\.path), at: at) } }
            if !others.isEmpty { workspace.add(others) }
            return true
        }
        if let bytes = Self.picture(board) {
            workspace.edit { $0.addImageBytes(bytes: bytes, at: at) }
            return true
        }
        let promises = board.readObjects(forClasses: [NSFilePromiseReceiver.self]) as? [NSFilePromiseReceiver] ?? []
        promises.forEach { receive($0, at: at) }
        return !promises.isEmpty
    }

    /// A program such as Photos makes the file only now. It is read at once, and not kept.
    private func receive(_ promise: NSFilePromiseReceiver, at: EditorPoint?) {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        guard (try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)) != nil else { return }
        let queue = OperationQueue()
        promise.receivePromisedFiles(atDestination: folder, options: [:], operationQueue: queue) { [weak self] url, error in
            let bytes = error == nil ? try? Data(contentsOf: url) : nil
            try? FileManager.default.removeItem(at: folder)
            guard let bytes else { return }
            DispatchQueue.main.async {
                MainActor.assumeIsolated { self?.workspace.edit { $0.addImageBytes(bytes: bytes, at: at) } }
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
        picker.allowsMultipleSelection = true
        picker.allowedContentTypes = [.jpeg, .png, .heic, .heif]
        picker.beginSheetModal(for: window) { [weak self] answer in
            guard let self, answer == .OK else { return }
            self.workspace.edit { $0.addImages(paths: picker.urls.map(\.path), at: nil) }
            self.window?.makeFirstResponder(self)
        }
    }
}
