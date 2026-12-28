import Foundation
import PdfappCore

/// What came out of a job, ready to be told.
struct Summary: Equatable {
    struct Problem: Equatable {
        let file: String
        let message: String
    }

    struct Note: Equatable {
        let message: String
        /// How many files it is about.
        var files: Int
    }

    let tool: Tool
    let cancelled: Bool
    let created: [URL]
    let problems: [Problem]
    let notes: [Note]
    let bytesBefore: UInt64
    let bytesAfter: UInt64
    /// The tool is in the list but does not work yet: there is no point in repeating it for every file.
    let isNotReady: Bool

    init(tool: Tool, outcomes: [Outcome], cancelled: Bool) {
        self.tool = tool
        self.cancelled = cancelled
        created = outcomes.flatMap(\.outputs).map { URL(fileURLWithPath: $0) }
        isNotReady = !outcomes.isEmpty && outcomes.allSatisfy { $0.failure?.kind == .notReady }
        problems = outcomes.compactMap { outcome in
            guard let failure = outcome.failure else { return nil }
            let name =
                outcome.culprit.map { URL(fileURLWithPath: $0).lastPathComponent }
                ?? counted("app.files", outcome.inputs.count)
            return Problem(file: name, message: failure.message)
        }

        var notes: [Note] = []
        for message in outcomes.flatMap(\.notices) {
            if let index = notes.firstIndex(where: { $0.message == message }) {
                notes[index].files += 1
            } else {
                notes.append(Note(message: message, files: 1))
            }
        }
        self.notes = notes

        // A file left as it was would make the saving look smaller than it is.
        let written = outcomes.filter { !$0.outputs.isEmpty }
        bytesBefore = written.reduce(0) { $0 + $1.bytesBefore }
        bytesAfter = written.reduce(0) { $0 + $1.bytesAfter }
    }

    /// The problems to tell. The same one for many files, such as a password that is too long, is told once: the
    /// files are marked on the desk.
    var told: [Problem] {
        var groups: [(message: String, files: [String])] = []
        for problem in problems {
            if let index = groups.firstIndex(where: { $0.message == problem.message }) {
                groups[index].files.append(problem.file)
            } else {
                groups.append((problem.message, [problem.file]))
            }
        }
        return groups.map { group in
            let title = group.files.count == 1 ? group.files[0] : counted("app.files", group.files.count)
            return Problem(file: title, message: group.message)
        }
    }

    /// The folders where the results are, in order.
    var folders: [URL] {
        var seen: Set<String> = []
        return created.map { $0.deletingLastPathComponent() }.filter { seen.insert($0.path).inserted }
    }

    /// How much smaller the results are, from 0 to 1. Only for the tool that exists for this.
    var saving: Double? {
        guard tool.id == "compress", !created.isEmpty, bytesBefore > 0, bytesAfter < bytesBefore else {
            return nil
        }
        return 1 - Double(bytesAfter) / Double(bytesBefore)
    }

    /// The saving as it is told, such as `35%`. Something was saved and something is left: never 0%, and 100% only
    /// when the results are empty.
    var savingTold: String? {
        saving.map { saving in
            min(max(saving, 0.01), bytesAfter == 0 ? 1 : 0.99).formatted(.percent.precision(.fractionLength(0)))
        }
    }

    var title: String {
        if isNotReady { return text("app.result.not-ready") }
        if cancelled { return text("app.result.stopped") }
        if created.isEmpty { return text("app.result.nothing") }
        return problems.isEmpty ? text("app.result.done") : text("app.result.partly")
    }

    /// How many files were made.
    var detail: String {
        if isNotReady { return text("app.result.not-ready.detail") }
        if created.isEmpty { return text("app.result.nothing.detail") }
        return counted("app.result.created", created.count)
    }
}

extension Outcome {
    /// The file that made it fail, when it is known.
    var culprit: String? {
        guard failure != nil else { return nil }
        if inputs.count == 1 { return inputs[0] }
        return failedInput.flatMap { inputs.indices.contains(Int($0)) ? inputs[Int($0)] : nil }
    }
}
