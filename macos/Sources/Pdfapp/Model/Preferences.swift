import Foundation
import PdfappCore

/// The habits shared by all the windows. The core keeps them, and leaves out passwords and pages.
@MainActor
final class Preferences {
    private let store: SettingsStore
    private let queue = DispatchQueue(label: "settings", qos: .utility)

    init(file: URL) {
        store = SettingsStore(file: file.path)
    }

    static func ofThisUser() -> Preferences {
        #if DEBUG
            // Trying the app must not change the habits of the person who develops it.
            if let file = ProcessInfo.processInfo.environment["PDFAPP_SETTINGS"] {
                return Preferences(file: URL(fileURLWithPath: file))
            }
        #endif
        let folder = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        return Preferences(file: folder.appendingPathComponent("\(appName())/settings.json"))
    }

    /// The folder for the results, or `nil` for next to each original. A folder that is no longer there, such
    /// as one on a disk taken away, does not count.
    var destination: URL? {
        get {
            guard let path = store.destination() else { return nil }
            var isFolder: ObjCBool = false
            let exists = FileManager.default.fileExists(atPath: path, isDirectory: &isFolder)
            return exists && isFolder.boolValue ? URL(fileURLWithPath: path, isDirectory: true) : nil
        }
        set {
            store.setDestination(folder: newValue?.path)
            save()
        }
    }

    func options(for tool: Tool) -> [NamedValue] { store.options(tool: tool.id) }

    func remember(_ values: [NamedValue], for tool: Tool) {
        store.remember(tool: tool.id, values: values)
        save()
    }

    private func save() {
        queue.async { [store] in _ = store.save() }
    }

    /// Waits for the file to be written: before quitting.
    func flush() { queue.sync {} }
}
