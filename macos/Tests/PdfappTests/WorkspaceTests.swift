import PdfappCore
import XCTest

@testable import Pdfapp

@MainActor
final class WorkspaceTests: XCTestCase {
    private func names(_ workspace: Workspace) -> [String] { workspace.shown.map(\.url.lastPathComponent) }

    // MARK: Tools and files

    func testOnlyTheToolsThatTakeEveryFileAreOffered() throws {
        let workspace = try makeWorkspace()
        XCTAssertEqual(workspace.offeredTools.count, Catalogue.tools.count)
        workspace.add(files("a.pdf"))
        XCTAssertFalse(workspace.offeredTools.contains { $0.id == "images-to-pdf" })
        XCTAssertTrue(workspace.offeredTools.contains { $0.id == "rotate" })
        workspace.add(files("b.JPG"))
        XCTAssertEqual(workspace.offeredTools.map(\.id), ["merge"])
        workspace.remove([workspace.files[0].id])
        XCTAssertEqual(workspace.offeredTools.map(\.id), ["merge", "images-to-pdf"])
    }

    func testFilesOfAnotherKindAreLeftOutAndTold() throws {
        let workspace = try makeWorkspace()
        var told: [String] = []
        workspace.onSkipped = { told.append($0) }
        workspace.add(files("a.pdf", "notes.txt", "b.png"))
        XCTAssertEqual(names(workspace), ["a.pdf", "b.png"])
        XCTAssertEqual(told, [counted("app.skipped", 1)])

        // Choosing a tool that takes only some of them.
        workspace.choose(try tool("rotate"))
        XCTAssertEqual(names(workspace), ["a.pdf"])
        workspace.add(files("c.png"))
        XCTAssertEqual(names(workspace), ["a.pdf"])
        XCTAssertEqual(told.count, 3)
    }

    func testTheSameFileTwiceOnlyWhenPuttingFilesTogether() throws {
        let workspace = try makeWorkspace()
        workspace.add(files("a.pdf", "a.pdf"))
        workspace.add(files("a.pdf"))
        XCTAssertEqual(workspace.files.count, 1)
        workspace.choose(try tool("merge"))
        workspace.add(files("a.pdf"))
        XCTAssertEqual(workspace.files.count, 2)
    }

    func testAFolderGivesItsFilesInOrder() throws {
        let folder = try temporaryFolder()
        let inner = folder.appendingPathComponent("inner")
        try FileManager.default.createDirectory(at: inner, withIntermediateDirectories: true)
        for path in ["page 10.pdf", "page 2.pdf", ".hidden.pdf", "readme.txt", "inner/z.png"] {
            try Data().write(to: folder.appendingPathComponent(path))
        }
        let workspace = try makeWorkspace()
        workspace.add([URL(fileURLWithPath: folder.path, isDirectory: true)])
        XCTAssertEqual(names(workspace), ["z.png", "page 2.pdf", "page 10.pdf"])
    }

    func testMovingFiles() throws {
        let workspace = try makeWorkspace()
        workspace.add(files("a.pdf", "b.pdf", "c.pdf", "d.pdf"))
        func move(_ which: [String], to position: Int) {
            workspace.move(
                Set(workspace.files.filter { which.contains($0.url.lastPathComponent) }.map(\.id)), to: position)
        }
        move(["a.pdf"], to: 2)
        XCTAssertEqual(names(workspace), ["b.pdf", "a.pdf", "c.pdf", "d.pdf"])
        move(["b.pdf", "d.pdf"], to: 3)
        XCTAssertEqual(names(workspace), ["a.pdf", "c.pdf", "b.pdf", "d.pdf"])
        move(["d.pdf"], to: 0)
        XCTAssertEqual(names(workspace), ["d.pdf", "a.pdf", "c.pdf", "b.pdf"])
        var changes = 0
        workspace.observe { _ in changes += 1 }
        move(["d.pdf"], to: 1)
        XCTAssertEqual(changes, 0, "dropping a file where it was changes nothing")
    }

    // MARK: Before starting

    func testWhatIsMissingIsTold() throws {
        let workspace = try makeWorkspace()
        workspace.choose(try tool("merge"))
        XCTAssertEqual(workspace.whatIsMissing, text("app.needs.files"))
        workspace.add(files("a.pdf"))
        XCTAssertEqual(workspace.whatIsMissing, text("error.too-few-files", "2"))
        XCTAssertFalse(workspace.canRun)
        workspace.add(files("b.pdf"))
        XCTAssertNil(workspace.whatIsMissing)
        XCTAssertTrue(workspace.canRun)
    }

    /// What is known of a file is of when it was opened: it must not close the door for ever.
    func testAFileThatChangesIsLookedAtAgain() throws {
        let folder = try temporaryFolder()
        let url = folder.appendingPathComponent("a.pdf")
        let service = FakeService()
        for way in ["back in the app", "another tool", "dropped again"] {
            try Data("half".utf8).write(to: url)
            service.broken = ["a.pdf"]
            service.documents["a.pdf"] = nil
            let workspace = try makeWorkspace(service)
            func again() throws {
                switch way {
                case "back in the app": workspace.lookAgain()
                case "another tool":
                    let current = try XCTUnwrap(workspace.tool)
                    workspace.choose(try tool("rotate"))
                    workspace.choose(current)
                default: workspace.add([url])
                }
            }
            workspace.add([url])
            workspace.choose(try tool("unlock"))
            XCTAssertEqual(workspace.whatIsMissing, "damaged-pdf", way)

            // The download ends: it can be read, and has no password.
            try Data("the whole of it".utf8).write(to: url)
            service.broken = []
            try again()
            XCTAssertEqual(workspace.whatIsMissing, text("error.not-protected"), way)
            XCTAssertNil(workspace.startFailure, "nothing had been seen of it")

            // Another program protects it.
            try Data("the whole of it, encrypted".utf8).write(to: url)
            service.documents["a.pdf"] = FakeService.document(encrypted: true)
            try again()
            XCTAssertNil(workspace.whatIsMissing, way)
            XCTAssertTrue(workspace.canRun, way)
            XCTAssertEqual(workspace.files.count, 1, way)

            // Nothing has changed: it is not opened once more.
            let version = workspace.files[0].version
            try again()
            XCTAssertEqual(workspace.files[0].version, version, way)
        }
    }

    /// The files change while the tools are on screen, where there is no place to say it.
    func testAChangeIsToldWhenAToolIsChosenAndOnlyOnce() throws {
        let folder = try temporaryFolder()
        let url = folder.appendingPathComponent("a.pdf")
        let one = text("app.changed.one", "a.pdf")
        for (count, expected) in [(3, one), (5, one + " " + text("app.changed.pages"))] {
            try Data("before".utf8).write(to: url)
            let service = FakeService()
            service.documents["a.pdf"] = FakeService.document(pages: 3)
            let workspace = try makeWorkspace(service)
            workspace.add([url])
            workspace.choose(try tool("organize"))
            workspace.pageEditor?.move([2], to: 0)
            workspace.goBack()

            try Data("after, \(count) pages".utf8).write(to: url)
            service.documents["a.pdf"] = FakeService.document(pages: count)
            workspace.lookAgain()
            // Neither coming back again nor another file makes it forget.
            workspace.lookAgain()
            workspace.add(files("b.pdf"))
            workspace.remove([workspace.files[1].id])
            workspace.choose(try tool("organize"))
            XCTAssertEqual(workspace.startFailure, expected)
            XCTAssertEqual(workspace.pageEditor?.edits.isChanged, count == 3)

            workspace.choose(try tool("rotate"))
            XCTAssertNil(workspace.startFailure, "it has been read already")
            workspace.goBack()
            workspace.choose(try tool("organize"))
            XCTAssertNil(workspace.startFailure)

            // Of a file that is no longer here there is nothing to say.
            workspace.goBack()
            try Data("once more".utf8).write(to: url)
            workspace.lookAgain()
            workspace.add(files("c.pdf"))
            workspace.remove([workspace.files[0].id])
            workspace.choose(try tool("rotate"))
            XCTAssertNil(workspace.startFailure)
        }
    }

    /// The worker may have crashed or taken too long: the same file can open the next time.
    func testAFileThatFailedCanBeTriedAgain() throws {
        let service = FakeService()
        service.broken = ["a.pdf", "b.pdf"]
        let workspace = try makeWorkspace(service)
        workspace.add(files("a.pdf"))
        workspace.choose(try tool("rotate"))
        XCTAssertEqual(workspace.advice.map(\.kind), [.failed])
        XCTAssertEqual(workspace.advice.map(\.message), ["damaged-pdf"])
        workspace.retry()
        XCTAssertFalse(workspace.canRun)
        service.broken = ["b.pdf"]
        workspace.retry()
        XCTAssertTrue(workspace.canRun)
        XCTAssertEqual(workspace.advice, [])

        workspace.add(files("b.pdf"))
        XCTAssertEqual(workspace.advice.map(\.message), [counted("app.advice.failed", 1)])
        service.broken = []
        workspace.add(files("b.pdf"))
        XCTAssertEqual(workspace.files.compactMap(\.document).count, 2, "dropping it again is trying again")
        XCTAssertEqual(workspace.files.count, 2)
    }

    func testWhatIsUselessIsToldBeforeStarting() throws {
        let service = FakeService()
        service.documents["secret.pdf"] = FakeService.document(encrypted: true)
        service.passwords["locked.pdf"] = "x"
        service.broken = ["broken.pdf"]
        func missing(_ id: String, _ names: String...) throws -> String? {
            let workspace = try makeWorkspace(service)
            workspace.add(names.map { URL(fileURLWithPath: "/files/\($0)") })
            workspace.choose(try tool(id))
            workspace.form?.set("new-password", .password(password: "new"))
            XCTAssertEqual(workspace.canRun, workspace.whatIsMissing == nil)
            return workspace.whatIsMissing
        }
        XCTAssertEqual(try missing("unlock", "plain.pdf"), text("error.not-protected"))
        XCTAssertNil(try missing("unlock", "secret.pdf"))
        XCTAssertNil(try missing("unlock", "locked.pdf"), "the password will be asked for")
        XCTAssertEqual(try missing("protect", "secret.pdf"), text("error.already-protected"))
        XCTAssertEqual(try missing("protect", "locked.pdf"), text("error.already-protected"))
        XCTAssertNil(try missing("protect", "plain.pdf"))
        XCTAssertNotNil(try missing("rotate", "broken.pdf"))
        XCTAssertNil(try missing("repair", "broken.pdf"))
        XCTAssertNil(try missing("unlock", "plain.pdf", "secret.pdf"), "one of them can be done")
    }

    func testASignedFileIsToldBeforeTouchingIt() throws {
        let service = FakeService()
        service.documents["a.pdf"] = FakeService.document(signed: true)
        let workspace = try makeWorkspace(service)
        workspace.add(files("a.pdf", "b.pdf"))
        workspace.choose(try tool("rotate"))
        XCTAssertEqual(workspace.advice.map(\.kind), [.signed])
        // Making images of a signed file does not touch the signature.
        workspace.choose(try tool("pdf-to-images"))
        XCTAssertEqual(workspace.advice, [])
    }

    func testADamagedFileIsToldExceptToRepairIt() throws {
        let service = FakeService()
        service.documents["a.pdf"] = FakeService.document(damaged: true)
        let workspace = try makeWorkspace(service)
        workspace.add(files("a.pdf", "b.pdf"))
        workspace.choose(try tool("rotate"))
        XCTAssertEqual(workspace.advice.map(\.message), [counted("app.advice.damaged", 1)])
        workspace.choose(try tool("repair"))
        XCTAssertEqual(workspace.advice, [])
    }

    func testAFileTakenAwayIsLetGo() throws {
        let service = FakeService()
        let workspace = try makeWorkspace(service)
        workspace.add(files("a.pdf", "b.pdf"))
        workspace.remove([workspace.files[0].id])
        XCTAssertEqual(service.released, ["/files/a.pdf"])
        workspace.close()
        XCTAssertEqual(service.released, ["/files/a.pdf", "/files/b.pdf"])
    }

    func testAMergeThatFailsShowsWhichFileIsToBlame() throws {
        let service = FakeService()
        let workspace = try running(service, "merge", "a.pdf", "b.pdf", "c.pdf")
        service.listener?.fileDone(
            outcome: Outcome(
                inputs: ["/files/a.pdf", "/files/b.pdf", "/files/c.pdf"], outputs: [], failure: someFailure,
                failedInput: 1, notices: [], bytesBefore: 0, bytesAfter: 0))
        service.listener?.finished(cancelled: false)
        XCTAssertEqual(workspace.summary?.problems, [Summary.Problem(file: "b.pdf", message: "damaged")])
        XCTAssertEqual(names(workspace), ["a.pdf", "b.pdf", "c.pdf"])
        XCTAssertEqual(workspace.files.map(\.jobFailure), [nil, "damaged", nil])
    }

    func testMergingAProtectedFileWarnsUntilThereIsANewPassword() throws {
        let service = FakeService()
        service.documents["a.pdf"] = FakeService.document(encrypted: true)
        let workspace = try makeWorkspace(service)
        workspace.add(files("a.pdf", "b.pdf"))
        workspace.choose(try tool("merge"))
        XCTAssertEqual(workspace.advice.map(\.kind), [.passwordLost])
        workspace.form?.set("new-password", .password(password: "new"))
        XCTAssertEqual(workspace.advice, [])
        workspace.choose(try tool("rotate"))
        XCTAssertEqual(workspace.advice, [], "one file alone keeps its password")
    }

    func testARightPasswordOpensTheOthersWithTheSame() throws {
        let service = FakeService()
        service.passwords = ["a.pdf": "one", "b.pdf": "one", "c.pdf": "two"]
        let workspace = try makeWorkspace(service)
        workspace.add(files("a.pdf", "b.pdf", "c.pdf"))
        workspace.choose(try tool("compress"))
        XCTAssertEqual(workspace.lockedFiles.count, 3)
        XCTAssertEqual(workspace.advice.map(\.kind), [.locked])

        var answers: [Bool] = []
        workspace.unlock(workspace.files[0], with: "wrong") { answers.append($0) }
        XCTAssertEqual(workspace.lockedFiles.count, 3)
        workspace.unlock(workspace.files[0], with: "one") { answers.append($0) }
        XCTAssertEqual(answers, [false, true])
        XCTAssertEqual(workspace.lockedFiles.map(\.url.lastPathComponent), ["c.pdf"])
        XCTAssertNil(workspace.files[2].password)
    }

    func testThePreviewTurnsOnlyIfTheFirstPageDoes() throws {
        let service = FakeService()
        service.documents["a.pdf"] = FakeService.document(pages: 5)
        let workspace = try makeWorkspace(service)
        workspace.add(files("a.pdf"))
        let file = workspace.files[0]
        XCTAssertEqual(workspace.previewAngle(of: file), 0)
        workspace.choose(try tool("rotate"))
        XCTAssertEqual(workspace.previewAngle(of: file), 90)
        workspace.form?.set("angle", .text(text: "270"))
        workspace.form?.set("pages", .text(text: "2-"))
        XCTAssertEqual(workspace.previewAngle(of: file), 0)
        workspace.form?.set("pages", .text(text: "1, 3"))
        XCTAssertEqual(workspace.previewAngle(of: file), 270)
        workspace.form?.set("pages", .text(text: "1-9"))
        XCTAssertEqual(workspace.previewAngle(of: file), 0)
    }

    // MARK: The job

    private func running(_ service: FakeService, _ id: String, _ names: String...) throws -> Workspace {
        let workspace = try makeWorkspace(service)
        workspace.add(names.map { URL(fileURLWithPath: "/files/\($0)") })
        workspace.choose(try tool(id))
        workspace.start()
        XCTAssertEqual(workspace.stage, .running)
        return workspace
    }

    func testAJobFromStartToEnd() throws {
        let service = FakeService()
        service.passwords = ["b.pdf": "secret"]
        let workspace = try makeWorkspace(service)
        workspace.add(files("a.pdf", "b.pdf", "c.pdf"))
        workspace.unlock(workspace.files[1], with: "secret") { _ in }
        workspace.choose(try tool("rotate"))
        workspace.form?.set("angle", .text(text: "180"))
        workspace.start()

        let request = try XCTUnwrap(service.request)
        XCTAssertEqual(request.tool, "rotate")
        XCTAssertEqual(request.files.map(\.password), [nil, "secret", nil])
        XCTAssertEqual(request.options, [NamedValue(key: "angle", value: .text(text: "180"))])
        XCTAssertNil(request.destination)

        service.listener?.progress(done: 500, total: 2000)
        XCTAssertEqual(workspace.progress, 0.25)
        // They end in any order.
        service.passwords["b-rotated.pdf"] = "secret"
        service.listener?.fileDone(outcome: outcome("/files/c.pdf", failure: someFailure))
        service.listener?.fileDone(outcome: outcome("/files/b.pdf", ["/files/b-rotated.pdf"], notices: ["note"]))
        service.listener?.fileDone(outcome: outcome("/files/a.pdf", ["/files/a-rotated.pdf"], notices: ["note"]))
        service.listener?.finished(cancelled: false)

        XCTAssertEqual(workspace.stage, .results)
        XCTAssertEqual(names(workspace), ["a-rotated.pdf", "b-rotated.pdf", "c.pdf"])
        XCTAssertEqual(workspace.results.compactMap(\.document).count, 3, "the protected result opens too")
        XCTAssertEqual(workspace.results[2].jobFailure, "damaged")
        let summary = try XCTUnwrap(workspace.summary)
        XCTAssertEqual(summary.title, text("app.result.partly"))
        XCTAssertEqual(summary.notes, [Summary.Note(message: "note", files: 2)])
        XCTAssertEqual(summary.problems, [Summary.Problem(file: "c.pdf", message: "damaged")])

        // The next tool gets the results, without the original that failed.
        workspace.continueWithResults()
        XCTAssertEqual(workspace.stage, .tools)
        XCTAssertEqual(names(workspace), ["a-rotated.pdf", "b-rotated.pdf"])
    }

    func testStoppingBeforeAnythingIsDoneGoesBackToTheOptions() throws {
        let service = FakeService()
        let workspace = try running(service, "rotate", "a.pdf")
        workspace.stop()
        XCTAssertTrue(service.job.isCancelled)
        XCTAssertTrue(workspace.isStoppingJob)
        service.listener?.finished(cancelled: true)
        XCTAssertEqual(workspace.stage, .options)
        XCTAssertTrue(workspace.canRun)
    }

    func testStoppingHalfwayShowsWhatWasDone() throws {
        let service = FakeService()
        let workspace = try running(service, "rotate", "a.pdf", "b.pdf")
        service.listener?.fileDone(outcome: outcome("/files/a.pdf", ["/files/a-rotated.pdf"]))
        workspace.stop()
        service.listener?.finished(cancelled: true)
        XCTAssertEqual(workspace.stage, .results)
        XCTAssertEqual(workspace.summary?.title, text("app.result.stopped"))
        XCTAssertEqual(names(workspace), ["a-rotated.pdf"])
    }

    func testARequestThatCannotStartStaysOnTheOptions() throws {
        let service = FakeService()
        service.refusal = Failure(kind: .other, code: "worker-unavailable", message: "missing part")
        let workspace = try makeWorkspace(service)
        workspace.add(files("a.pdf"))
        workspace.choose(try tool("rotate"))
        workspace.start()
        XCTAssertEqual(workspace.stage, .options)
        XCTAssertEqual(workspace.startFailure, "missing part")
        workspace.form?.set("angle", .text(text: "180"))
        XCTAssertNil(workspace.startFailure)
    }

    func testAToolNotReadyIsToldOnceAndNotForEveryFile() throws {
        let service = FakeService()
        let workspace = try running(service, "rotate", "a.pdf", "b.pdf")
        let notReady = Failure(kind: .notReady, code: "not-implemented", message: "not ready")
        service.listener?.fileDone(outcome: outcome("/files/a.pdf", failure: notReady))
        service.listener?.fileDone(outcome: outcome("/files/b.pdf", failure: notReady))
        service.listener?.finished(cancelled: false)
        XCTAssertEqual(workspace.summary?.isNotReady, true)
        XCTAssertEqual(names(workspace), ["a.pdf", "b.pdf"])
        XCTAssertNil(workspace.files[0].jobFailure)
        workspace.goBack()
        XCTAssertEqual(workspace.stage, .options)
    }

    func testNewFilesAfterAJobStartOver() throws {
        let service = FakeService()
        let workspace = try running(service, "rotate", "a.pdf")
        workspace.add(files("during.pdf"))
        XCTAssertEqual(workspace.files.count, 1, "nothing is added to a job in progress")
        service.listener?.fileDone(outcome: outcome("/files/a.pdf", ["/files/a-rotated.pdf"]))
        service.listener?.finished(cancelled: false)
        workspace.add(files("b.pdf"))
        XCTAssertEqual(workspace.stage, .options)
        XCTAssertEqual(names(workspace), ["b.pdf"])
    }

    func testLateEventsOfAnotherJobAreIgnored() throws {
        let service = FakeService()
        let workspace = try running(service, "rotate", "a.pdf")
        let old = service.listener
        old?.finished(cancelled: true)
        workspace.start()
        old?.finished(cancelled: true)
        XCTAssertEqual(workspace.stage, .running)
    }

    func testHabitsComeBackAndPasswordsDoNot() throws {
        let service = FakeService()
        let workspace = try makeWorkspace(service)
        workspace.add(files("a.pdf"))
        workspace.choose(try tool("rotate"))
        workspace.form?.set("angle", .text(text: "270"))
        workspace.form?.set("pages", .text(text: "1"))
        workspace.start()
        service.listener?.finished(cancelled: true)
        workspace.choose(try tool("protect"))
        workspace.form?.set("new-password", .password(password: "hunter2"))
        workspace.start()
        service.listener?.finished(cancelled: true)

        workspace.choose(try tool("rotate"))
        XCTAssertEqual(workspace.form?.string("angle"), "270")
        XCTAssertEqual(workspace.form?.string("pages"), "")
        workspace.choose(try tool("protect"))
        XCTAssertEqual(workspace.form?.string("new-password"), "")
    }

    /// The results must never go to another place in silence.
    func testADestinationThatIsGoneStopsTheStart() throws {
        let service = FakeService()
        let workspace = try makeWorkspace(service)
        let folder = try temporaryFolder().appendingPathComponent("Results")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        workspace.preferences.destination = folder
        workspace.add(files("a.pdf"))
        workspace.choose(try tool("rotate"))
        try FileManager.default.removeItem(at: folder)
        workspace.start()
        XCTAssertEqual(workspace.stage, .options)
        XCTAssertNil(service.request)
        XCTAssertEqual(workspace.startFailure, text("app.destination.missing", "Results"))
        XCTAssertEqual(workspace.preferences.destination?.path, folder.path)

        // The disk is back.
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        workspace.start()
        XCTAssertEqual(service.request?.destination, folder.path)
    }

    // MARK: Leaving

    func testLeavingWaitsForTheEndOfTheJob() throws {
        let service = FakeService()
        let workspace = try running(service, "rotate", "a.pdf")
        var isOver = false
        workspace.stop { isOver = true }
        XCTAssertTrue(service.job.isCancelled)
        XCTAssertFalse(isOver, "the temporary files are still there")
        service.listener?.finished(cancelled: true)
        XCTAssertTrue(isOver)
        isOver = false
        workspace.stop { isOver = true }
        XCTAssertTrue(isOver, "nothing to wait for")
    }

    func testLeavingDoesNotWaitForEver() throws {
        let service = FakeService()
        let workspace = try makeWorkspace(service, executor: QueueExecutor())
        workspace.add(files("a.pdf"))
        while workspace.isChecking { RunLoop.main.run(until: Date().addingTimeInterval(0.01)) }
        workspace.choose(try tool("rotate"))
        workspace.start()
        var calls = 0
        workspace.stop(limit: 0.1) { calls += 1 }
        RunLoop.main.run(until: Date().addingTimeInterval(0.4))
        XCTAssertEqual(calls, 1)
        service.listener?.finished(cancelled: true)
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))
        XCTAssertEqual(calls, 1, "the end that comes late is not told twice")
    }

    // MARK: Undo

    func testRemovingAndReorderingAreUndone() throws {
        let workspace = try makeWorkspace()
        workspace.choose(try tool("merge"))
        workspace.add(files("a.pdf", "b.pdf", "c.pdf"))
        workspace.move([workspace.files[2].id], to: 0)
        workspace.remove([workspace.files[1].id])
        XCTAssertEqual(names(workspace), ["c.pdf", "b.pdf"])
        XCTAssertEqual(workspace.undo.undoActionName, text("app.action.remove"))
        workspace.undo.undo()
        XCTAssertEqual(names(workspace), ["c.pdf", "a.pdf", "b.pdf"])
        workspace.undo.undo()
        XCTAssertEqual(names(workspace), ["a.pdf", "b.pdf", "c.pdf"])
        workspace.undo.redo()
        workspace.undo.redo()
        XCTAssertEqual(names(workspace), ["c.pdf", "b.pdf"])
    }

    /// Without any event between the two, as when a folder has just been read.
    func testTwoChangesInARowAreTwoSteps() throws {
        let workspace = try makeWorkspace()
        workspace.add(files("a.pdf", "b.pdf"))
        workspace.remove([workspace.files[0].id])
        workspace.undo.undo()
        XCTAssertEqual(names(workspace), ["a.pdf", "b.pdf"])
    }

    func testThePasswordOfARemovedFileIsForgotten() throws {
        let service = FakeService()
        service.passwords = ["a.pdf": "secret"]
        let workspace = try makeWorkspace(service)
        workspace.add(files("a.pdf", "b.pdf"))
        let file = workspace.files[0]
        workspace.unlock(file, with: "secret") { _ in }
        XCTAssertNotNil(file.document)
        workspace.remove([file.id])
        XCTAssertNil(file.password)
        workspace.undo.undo()
        XCTAssertEqual(names(workspace), ["a.pdf", "b.pdf"])
        XCTAssertEqual(workspace.lockedFiles.count, 1, "it is asked for again")

        // The same when it is the undo that takes the file away.
        workspace.unlock(file, with: "secret") { _ in }
        workspace.undo.undo()
        XCTAssertEqual(names(workspace), [])
        XCTAssertNil(file.password)
    }

    func testUndoGivesTheToolOnlyFilesItTakes() throws {
        let workspace = try makeWorkspace()
        workspace.add(files("a.pdf", "b.png", "c.pdf"))
        workspace.remove(Set(workspace.files.dropFirst().map(\.id)))
        workspace.choose(try tool("rotate"))
        workspace.undo.undo()
        XCTAssertEqual(names(workspace), ["a.pdf", "c.pdf"])
    }

    func testAJobIsNotUndone() throws {
        let service = FakeService()
        let workspace = try running(service, "rotate", "a.pdf")
        XCTAssertFalse(workspace.undo.canUndo)
        service.listener?.fileDone(outcome: outcome("/files/a.pdf", ["/files/a-rotated.pdf"]))
        service.listener?.finished(cancelled: false)
        workspace.continueWithResults()
        XCTAssertFalse(workspace.undo.canUndo)
    }

    func testTheFilesToKnowAboutAreMarked() throws {
        let service = FakeService()
        service.documents["a.pdf"] = FakeService.document(signed: true)
        service.documents["b.pdf"] = FakeService.document(signed: true, damaged: true)
        let workspace = try makeWorkspace(service)
        workspace.add(files("a.pdf", "b.pdf", "c.pdf"))
        let (signed, damaged) = (text("app.file.signed"), text("app.file.damaged"))
        XCTAssertEqual(workspace.files.map(\.mark), [signed, "\(damaged) · \(signed)", nil])
    }
}

final class SummaryTests: XCTestCase {
    func testTheSavingCountsOnlyTheFilesWritten() throws {
        let summary = Summary(
            tool: try tool("compress"),
            outcomes: [
                outcome("/a.pdf", ["/a-compressed.pdf"], before: 1000, after: 250),
                outcome("/b.pdf", notices: ["already small"], before: 5000, after: 5000),
            ], cancelled: false)
        XCTAssertEqual(summary.saving, 0.75)
        XCTAssertEqual(summary.bytesBefore, 1000)
        XCTAssertEqual(summary.title, text("app.result.done"))
    }

    func testASavingIsNeverNothingNorEverything() throws {
        for (after, expected) in [(3_000, 0.99), (962_999, 0.01), (481_500, 0.5), (0, 1.0)] as [(UInt64, Double)] {
            let one = [outcome("/a.pdf", ["/b.pdf"], before: 963_000, after: after)]
            let summary = Summary(tool: try tool("compress"), outcomes: one, cancelled: false)
            XCTAssertEqual(summary.savingTold, expected.formatted(.percent.precision(.fractionLength(0))), "\(after)")
        }
    }

    func testNoSavingWithoutASmallerFileOrForOtherTools() throws {
        let one = [outcome("/a.pdf", ["/b.pdf"], before: 1000, after: 250)]
        XCTAssertNil(Summary(tool: try tool("rotate"), outcomes: one, cancelled: false).saving)
        let nothing = Summary(
            tool: try tool("compress"), outcomes: [outcome("/a.pdf", notices: ["small"], before: 9, after: 9)],
            cancelled: false)
        XCTAssertNil(nothing.saving)
        XCTAssertEqual(nothing.title, text("app.result.nothing"))
    }

    func testTheSameProblemIsToldOnce() throws {
        let long = Failure(kind: .other, code: "password-too-long", message: "too long")
        let outcomes = [
            outcome("/a.pdf", failure: long), outcome("/b.pdf", failure: someFailure), outcome("/c.pdf", failure: long),
        ]
        let summary = Summary(tool: try tool("protect"), outcomes: outcomes, cancelled: false)
        XCTAssertEqual(
            summary.told,
            [
                Summary.Problem(file: counted("app.files", 2), message: "too long"),
                Summary.Problem(file: "b.pdf", message: "damaged"),
            ])
    }

    func testTheFoldersOfTheResultsAreToldOnce() throws {
        let outputs = ["/x/1.jpg", "/x/2.jpg", "/y/3.jpg", "/x/4.jpg"]
        let summary = Summary(tool: try tool("pdf-to-images"), outcomes: [outcome("/a.pdf", outputs)], cancelled: false)
        XCTAssertEqual(summary.folders.map(\.path), ["/x", "/y"])
    }
}
