import Foundation

/// A temporary folder that only this user can read, removed when nobody needs it any more.
///
/// If the app is closed by force the folder stays: `sweep` removes it at the next launch.
final class PrivateFolder: @unchecked Sendable {
    let url: URL

    private static let prefix = "pdfapp-private-"
    private static let lock = NSLock()
    nonisolated(unsafe) private static var open: Set<URL> = []

    init(in parent: URL = FileManager.default.temporaryDirectory) throws {
        url = parent.appendingPathComponent("\(Self.prefix)\(getpid())-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(
            at: url, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
        _ = Self.lock.withLock { Self.open.insert(url) }
    }

    deinit { remove() }

    private func remove() {
        try? FileManager.default.removeItem(at: url)
        _ = Self.lock.withLock { Self.open.remove(url) }
    }

    /// Before quitting: nobody is told to let go of anything then.
    static func removeAll() {
        lock.withLock { open }.forEach { try? FileManager.default.removeItem(at: $0) }
    }

    /// Removes the folders left by a program that is no longer running.
    static func sweep(_ parent: URL = FileManager.default.temporaryDirectory) {
        let found = try? FileManager.default.contentsOfDirectory(at: parent, includingPropertiesForKeys: nil)
        for folder in found ?? [] where folder.lastPathComponent.hasPrefix(prefix) {
            let owner = folder.lastPathComponent.dropFirst(prefix.count).prefix { $0 != "-" }
            guard let process = pid_t(owner), process != getpid() else { continue }
            // Signal 0 only asks whether the process is there.
            if kill(process, 0) != 0, errno == ESRCH { try? FileManager.default.removeItem(at: folder) }
        }
    }
}
