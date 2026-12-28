import Foundation

/// The command line of the app, made a command by a link in a folder of the PATH. Nothing that the app did not
/// make is ever changed.
struct CommandLineTool {
    /// The app.
    var app: URL
    /// The program inside it.
    var program: URL
    /// Where the link goes.
    var link: URL

    enum State: Equatable {
        /// The app runs from a disk image, or from the copy macOS makes of a download that was not moved:
        /// a link to it would stop working.
        case temporary
        case absent
        /// A link to a copy of the app that is no longer there.
        case stale
        case installed
        case taken(Occupant)
    }

    /// What is in the place of the link.
    enum Occupant: Equatable {
        case link(String)
        case file
        case folder
    }

    enum Refusal: Error { case notOurs }

    /// The one of the running app, linked into `folder`.
    static func bundled(name: String, in folder: URL = URL(fileURLWithPath: "/usr/local/bin")) -> CommandLineTool {
        let app = Bundle.main.bundleURL
        return CommandLineTool(
            app: app, program: app.appendingPathComponent("Contents/Helpers/\(name)"),
            link: folder.appendingPathComponent(name))
    }

    var state: State {
        if app.path.hasPrefix("/Volumes/") || app.path.contains("/AppTranslocation/") { return .temporary }
        let files = FileManager.default
        // Of the link itself, not of what it points to.
        guard let type = (try? files.attributesOfItem(atPath: link.path))?[.type] as? FileAttributeType else {
            return .absent
        }
        switch type {
        case .typeSymbolicLink:
            let written = (try? files.destinationOfSymbolicLink(atPath: link.path)) ?? ""
            let target = URL(fileURLWithPath: written, relativeTo: link.deletingLastPathComponent())
            if target.resolvingSymlinksInPath().path == program.resolvingSymlinksInPath().path { return .installed }
            let isOfSomeCopy = target.path.hasSuffix(".app/Contents/Helpers/\(program.lastPathComponent)")
            return isOfSomeCopy && isGone(target.path) ? .stale : .taken(.link(written))
        case .typeDirectory:
            return .taken(.folder)
        default:
            return .taken(.file)
        }
    }

    /// Not merely out of reach: a link into the folder of another person, which this one cannot look into,
    /// points to an app that may well be there.
    private func isGone(_ path: String) -> Bool {
        var found = stat()
        return stat(path, &found) != 0 && (errno == ENOENT || errno == ENOTDIR)
    }

    /// Throws when the folder cannot be written, or when the place is not free.
    func install() throws {
        let files = FileManager.default
        switch state {
        case .stale: try files.removeItem(at: link)
        case .absent:
            try files.createDirectory(at: link.deletingLastPathComponent(), withIntermediateDirectories: true)
        case .installed: return
        case .temporary, .taken: throw Refusal.notOurs
        }
        // Fails if something has appeared meanwhile.
        try files.createSymbolicLink(atPath: link.path, withDestinationPath: program.path)
    }

    func remove() throws {
        guard state == .installed else { throw Refusal.notOurs }
        try FileManager.default.removeItem(at: link)
    }

    /// What to type in a terminal to install, when only an administrator can.
    var installCommand: String {
        let folder = link.deletingLastPathComponent().path
        // Replacing is only for a link that is known to be ours and broken.
        let options = state == .stale ? "-sfh" : "-s"
        let make = "sudo ln \(options) \(quoted(program.path)) \(quoted(link.path))"
        return FileManager.default.fileExists(atPath: folder) ? make : "sudo mkdir -p \(quoted(folder)) && \(make)"
    }

    var removeCommand: String { "sudo rm \(quoted(link.path))" }

    /// As the shell reads it back, whatever the characters.
    private func quoted(_ path: String) -> String {
        let plain = CharacterSet(charactersIn: "/._-").union(.alphanumerics)
        if path.unicodeScalars.allSatisfy({ $0.isASCII && plain.contains($0) }) { return path }
        return "'" + path.replacingOccurrences(of: "'", with: "'\\''") + "'"
    }
}
