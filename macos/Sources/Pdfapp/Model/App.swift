import Foundation
import PdfappCore

extension DeskApp {
    /// With the worker that is beside the program of the app, and the habits of this person.
    static func ofThisUser() -> DeskApp {
        let environment = ProcessInfo.processInfo.environment
        let here = Bundle.main.executableURL?.resolvingSymlinksInPath().deletingLastPathComponent()
        let worker = environment["PDFAPP_WORKER"] ?? here?.appendingPathComponent("pdfapp-worker").path ?? ""
        let folder = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        var settings = folder.appendingPathComponent("\(appName())/settings.json").path
        #if DEBUG
            // Trying the app must not change the habits of the person who develops it.
            settings = environment["PDFAPP_SETTINGS"] ?? settings
        #endif
        return DeskApp(worker: worker, settings: settings, language: Texts.language, photos: SystemPhotos())
    }
}
