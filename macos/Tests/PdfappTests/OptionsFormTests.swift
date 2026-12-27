import PdfappCore
import XCTest

@testable import Pdfapp

@MainActor
final class OptionsFormTests: XCTestCase {
    private func keys(_ form: OptionsForm) -> [String] { form.visible.map(\.key) }

    func testAnOptionAppearsOnlyWhenItApplies() throws {
        let form = OptionsForm(tool: try tool("split"))
        XCTAssertEqual(keys(form), ["mode", "ranges"])
        form.set("ranges", .text(text: "1-2"))
        form.set("mode", .text(text: "every"))
        XCTAssertEqual(keys(form), ["mode", "every"])
        // What is not shown is not sent, even if it had been filled in.
        XCTAssertEqual(form.request.map(\.key), ["mode", "every"])
    }

    func testARequiredOptionBlocksWithoutBeingAMistake() throws {
        let form = OptionsForm(tool: try tool("split"))
        let ranges = try XCTUnwrap(form.visible.last)
        XCTAssertFalse(form.isReady())
        XCTAssertNil(form.problem(ranges))
        form.set("ranges", .text(text: "   "))
        XCTAssertFalse(form.isReady())
        form.set("ranges", .text(text: "1-3, 5"))
        XCTAssertTrue(form.isReady())
    }

    func testWrongPagesSayWhatToCorrect() throws {
        let form = OptionsForm(tool: try tool("extract"))
        let pages = try XCTUnwrap(form.visible.first { $0.key == "pages" })
        for wrong in ["8-3", "1,,2", "0", "abc"] {
            form.set("pages", .text(text: wrong))
            XCTAssertNotNil(form.problem(pages), wrong)
            XCTAssertFalse(form.isReady(), wrong)
        }
        form.set("pages", .text(text: "1-40"))
        XCTAssertNil(form.problem(pages))
        XCTAssertNotNil(form.problem(pages, pageCount: 12))
        XCTAssertFalse(form.isReady(pageCount: 12))
    }

    func testPagesWithADefaultCanStayEmpty() throws {
        let form = OptionsForm(tool: try tool("rotate"))
        XCTAssertEqual(form.string("pages"), "")
        XCTAssertTrue(form.isReady(pageCount: 3))
        XCTAssertEqual(form.request.map(\.key), ["angle"])
    }

    func testHabitsAreUsedAndStrangersIgnored() throws {
        let saved = [
            NamedValue(key: "angle", value: .text(text: "270")),
            NamedValue(key: "colour", value: .text(text: "red")),
        ]
        let form = OptionsForm(tool: try tool("rotate"), saved: saved)
        XCTAssertEqual(form.string("angle"), "270")
        XCTAssertNil(form.value("colour"))
    }

    func testTheTypedListOfPagesBecomesPages() throws {
        let form = OptionsForm(tool: try tool("organize"))
        form.set("pages", .text(text: "2, 1r90"))
        XCTAssertEqual(
            form.request,
            [
                NamedValue(
                    key: "pages",
                    value: .pages(pages: [
                        PageRef(source: 0, page: 1, rotate: 0), PageRef(source: 0, page: 0, rotate: 90),
                    ]))
            ])
        // A view with the pages can give them directly.
        form.set("pages", .pages(pages: [PageRef(source: 0, page: 4, rotate: 0)]))
        XCTAssertTrue(form.isReady())
        form.set("pages", .pages(pages: []))
        XCTAssertFalse(form.isReady())
    }

    func testTheNewPasswordIsKnownOnlyWhenThereIsOne() throws {
        let form = OptionsForm(tool: try tool("merge"))
        XCTAssertNil(form.newPassword)
        form.set("new-password", .password(password: "x"))
        XCTAssertEqual(form.newPassword, "x")
    }

    func testChangesAreToldOnlyWhenThereIsOne() throws {
        let form = OptionsForm(tool: try tool("rotate"))
        var changes = 0
        form.onChange = { changes += 1 }
        form.set("angle", .text(text: "90"))
        XCTAssertEqual(changes, 0)
        form.set("angle", .text(text: "180"))
        XCTAssertEqual(changes, 1)
    }
}

@MainActor
final class OptionRowTests: XCTestCase {
    private func descendants(_ view: NSView) -> [NSView] {
        view.subviews.flatMap { [$0] + descendants($0) }
    }

    /// Every option of every tool gives a control that can be reached and has a name for VoiceOver.
    func testEveryOptionOfTheCatalogueHasAControl() {
        for tool in Catalogue.tools {
            let form = OptionsForm(tool: tool)
            for option in tool.options {
                let row = OptionRow(option: option, form: form)
                XCTAssertNotNil(row.focus, "\(tool.id) \(option.key)")
                let label = (row.focus as? NSControl)?.accessibilityLabel() ?? ""
                let title = (row.focus as? NSButton)?.title ?? ""
                XCTAssertFalse(label.isEmpty && title.isEmpty, "\(tool.id) \(option.key)")
            }
        }
    }

    func testARadioButtonChangesTheOption() throws {
        let form = OptionsForm(tool: try tool("rotate"))
        let row = OptionRow(option: form.tool.options[0], form: form)
        let buttons = descendants(row).compactMap { $0 as? NSButton }
        XCTAssertEqual(buttons.map(\.state), [.on, .off, .off])
        buttons[2].performClick(nil)
        XCTAssertEqual(form.string("angle"), "270")
        XCTAssertEqual(buttons.map(\.state), [.off, .off, .on])
    }

    func testAnImpossibleNumberIsTold() throws {
        let form = OptionsForm(tool: try tool("split"))
        form.set("mode", .text(text: "every"))
        let option = try XCTUnwrap(form.visible.last)
        let row = OptionRow(option: option, form: form)
        let field = try XCTUnwrap(row.focus as? NSTextField)
        for (typed, isGood) in [("7", true), ("0", false), ("many", false), ("", false), ("-3", false), (" 12 ", true)] {
            field.stringValue = typed
            row.controlTextDidChange(Notification(name: NSControl.textDidChangeNotification, object: field))
            XCTAssertEqual(form.isReady(), isGood, typed)
            XCTAssertEqual(
                form.problem(option), isGood ? nil : text("app.number.range", "1", "100000"), typed)
        }
        XCTAssertEqual(form.value("every"), .number(number: 12))
        // The mistake of an option that is no longer shown stops nothing.
        form.set("every", .text(text: "0"))
        form.set("ranges", .text(text: "1"))
        form.set("mode", .text(text: "ranges"))
        XCTAssertTrue(form.isReady())
    }

    func testTheProblemTakesThePlaceOfTheHint() throws {
        let form = OptionsForm(tool: try tool("extract"))
        let row = OptionRow(option: form.tool.options[0], form: form)
        func texts() -> [String] {
            descendants(row).compactMap { $0 as? Label }.filter { !$0.isHidden }.map(\.stringValue)
        }
        XCTAssertTrue(texts().contains(form.tool.options[0].hint ?? "?"))
        row.showProblem("Wrong")
        XCTAssertTrue(texts().contains("Wrong"))
        XCTAssertFalse(texts().contains(form.tool.options[0].hint ?? "?"))
    }
}
