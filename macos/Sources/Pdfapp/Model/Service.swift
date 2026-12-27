import Foundation
import PdfappCore

/// What the app asks of the engine. Tests put a fake one in its place.
protocol PdfService: AnyObject, Sendable {
    /// These block: they are called away from the main thread.
    func inspect(_ file: SourceFile) throws -> Document
    func render(_ file: SourceFile, page: UInt32, maxPixels: UInt32) throws -> Bitmap
    func submit(_ request: JobRequest, listener: JobListener) throws -> RunningJob
    /// Closes a file that was drawn: the engine keeps it open for a while.
    func release(_ path: String)
}

protocol RunningJob: AnyObject, Sendable {
    func cancel()
}

extension Job: RunningJob {}

/// The real engine. It is created the first time it is needed, or by `prepare`, always in the background:
/// the window does not wait for it.
final class EngineService: PdfService, @unchecked Sendable {
    private let worker: String
    private let lock = NSLock()
    private var created: Result<Engine, Error>?

    init(worker: String) {
        self.worker = worker
    }

    /// The worker is beside the program of the app.
    static func bundled() -> EngineService {
        let here = Bundle.main.executableURL?.resolvingSymlinksInPath().deletingLastPathComponent()
        let worker =
            ProcessInfo.processInfo.environment["PDFAPP_WORKER"]
            ?? here?.appendingPathComponent("pdfapp-worker").path ?? ""
        return EngineService(worker: worker)
    }

    func prepare() {
        DispatchQueue.global(qos: .userInitiated).async { _ = try? self.engine() }
    }

    private func engine() throws -> Engine {
        try lock.withLock {
            if let created { return try created.get() }
            let result = Result { try Engine(worker: worker, language: Texts.language) }
            created = result
            return try result.get()
        }
    }

    func inspect(_ file: SourceFile) throws -> Document {
        try engine().inspect(file: file)
    }

    func render(_ file: SourceFile, page: UInt32, maxPixels: UInt32) throws -> Bitmap {
        try engine().render(file: file, page: page, maxPixels: maxPixels)
    }

    func submit(_ request: JobRequest, listener: JobListener) throws -> RunningJob {
        try engine().submit(request: request, listener: listener)
    }

    func release(_ path: String) { try? engine().release(path: path) }
}

/// Runs what blocks away from the main thread. Tests run it on the spot.
protocol Executor: Sendable {
    /// Returns the work, so that it can be cancelled before it starts.
    @discardableResult
    func background<T>(
        _ work: @escaping () throws -> T, then done: @escaping @MainActor (Result<T, Error>) -> Void
    ) -> Operation?

    /// Goes to the main thread, keeping the order of the calls.
    func main(_ work: @escaping @MainActor () -> Void)

    /// Goes to the main thread after some seconds.
    func main(after seconds: TimeInterval, _ work: @escaping @MainActor () -> Void)

    /// Goes to the main thread after a moment too short to be noticed, to do once what many events ask for.
    func soon(_ work: @escaping @MainActor () -> Void)
}

final class QueueExecutor: Executor, @unchecked Sendable {
    private let queue = OperationQueue()

    init() {
        queue.qualityOfService = .userInitiated
        // Each waits for a worker process: more of them would only wait in another place.
        queue.maxConcurrentOperationCount = 4
    }

    @discardableResult
    func background<T>(
        _ work: @escaping () throws -> T, then done: @escaping @MainActor (Result<T, Error>) -> Void
    ) -> Operation? {
        let operation = BlockOperation()
        operation.addExecutionBlock { [unowned operation] in
            if operation.isCancelled { return }
            let result = Result { try work() }
            DispatchQueue.main.async { MainActor.assumeIsolated { done(result) } }
        }
        queue.addOperation(operation)
        return operation
    }

    func main(_ work: @escaping @MainActor () -> Void) {
        DispatchQueue.main.async { MainActor.assumeIsolated { work() } }
    }

    func main(after seconds: TimeInterval, _ work: @escaping @MainActor () -> Void) {
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { MainActor.assumeIsolated { work() } }
    }

    func soon(_ work: @escaping @MainActor () -> Void) { main(after: 0.03, work) }
}

extension URL {
    /// Whether there is a folder here now.
    var isFolder: Bool {
        var isFolder: ObjCBool = false
        return FileManager.default.fileExists(atPath: path, isDirectory: &isFolder) && isFolder.boolValue
    }
}

extension Error {
    /// The failure told by the core, or a generic one.
    var failure: Failure {
        if case .Failed(let failure)? = self as? CoreError { return failure }
        return Failure(kind: .other, code: "internal", message: text("error.internal"))
    }
}
