import AppKit
import PdfappCore
import XCTest

@testable import Pdfapp

/// Does everything on the spot, so that a test reads from top to bottom.
struct ImmediateExecutor: Executor {
    func background<T>(
        _ work: @escaping () throws -> T, then done: @escaping @MainActor (Result<T, Error>) -> Void
    ) -> Operation? {
        let result = Result { try work() }
        MainActor.assumeIsolated { done(result) }
        return nil
    }

    func main(_ work: @escaping @MainActor () -> Void) { MainActor.assumeIsolated { work() } }
    func main(after seconds: TimeInterval, _ work: @escaping @MainActor () -> Void) {}
    func soon(_ work: @escaping @MainActor () -> Void) { main(work) }
}

final class FakeJob: RunningJob, @unchecked Sendable {
    var isCancelled = false
    func cancel() { isCancelled = true }
}

/// An engine that answers what the test says, by the name of the file.
final class FakeService: PdfService, @unchecked Sendable {
    var documents: [String: Document] = [:]
    var passwords: [String: String] = [:]
    var broken: Set<String> = []
    var refusal: Failure?
    private(set) var request: JobRequest?
    private(set) var listener: JobListener?
    let job = FakeJob()
    private(set) var released: [String] = []
    private let lock = NSLock()
    private var drawn = 0
    /// How many pages were drawn.
    var renders: Int { lock.withLock { drawn } }

    static func document(
        pages: Int = 1, encrypted: Bool = false, signed: Bool = false, damaged: Bool = false
    ) -> Document {
        Document(
            pages: Array(repeating: PageSize(width: 595, height: 842), count: pages), encrypted: encrypted,
            restricted: false, signed: signed, damaged: damaged)
    }

    func inspect(_ file: SourceFile) throws -> Document {
        let name = URL(fileURLWithPath: file.path).lastPathComponent
        if broken.contains(name) { throw failed(.other, "damaged-pdf") }
        if let password = passwords[name] {
            guard let given = file.password else { throw failed(.passwordRequired, "password-required") }
            guard given == password else { throw failed(.wrongPassword, "wrong-password") }
        }
        return documents[name] ?? Self.document()
    }

    func render(_ file: SourceFile, page: UInt32, maxPixels: UInt32) throws -> Bitmap {
        lock.withLock { drawn += 1 }
        return Bitmap(width: 2, height: 3, rgba: Data(repeating: 255, count: 24))
    }

    func submit(_ request: JobRequest, listener: JobListener) throws -> RunningJob {
        if let refusal { throw CoreError.Failed(failure: refusal) }
        self.request = request
        self.listener = listener
        return job
    }

    func release(_ path: String) { released.append(path) }

    private func failed(_ kind: FailureKind, _ code: String) -> CoreError {
        .Failed(failure: Failure(kind: kind, code: code, message: code))
    }
}

func outcome(
    _ input: String, _ outputs: [String] = [], failure: Failure? = nil, notices: [String] = [],
    before: UInt64 = 0, after: UInt64 = 0
) -> Outcome {
    Outcome(
        inputs: [input], outputs: outputs, failure: failure, failedInput: nil, notices: notices, bytesBefore: before,
        bytesAfter: after)
}

let someFailure = Failure(kind: .other, code: "damaged-pdf", message: "damaged")

extension XCTestCase {
    func temporaryFolder() throws -> URL {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        // The temporary folder is behind a link: the engine answers with the real path.
        return folder.resolvingSymlinksInPath()
    }

    @MainActor
    func makeWorkspace(_ service: PdfService = FakeService(), executor: Executor = ImmediateExecutor()) throws
        -> Workspace
    {
        let settings = try temporaryFolder().appendingPathComponent("settings.json")
        return Workspace(service: service, executor: executor, preferences: Preferences(file: settings))
    }

    func tool(_ id: String) throws -> Tool { try XCTUnwrap(Catalogue.tool(id)) }
}

func files(_ names: String...) -> [URL] { names.map { URL(fileURLWithPath: "/files/\($0)") } }
