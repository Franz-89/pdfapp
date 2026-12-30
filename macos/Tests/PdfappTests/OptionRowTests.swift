import AppKit
import PdfappCore
import XCTest

@testable import Pdfapp

@MainActor
final class OptionRowTests: DeskTestCase {
    private func row(_ key: String, of tool: String, in workspace: Workspace) throws -> OptionRow {
        workspace.choose(tool)
        let option = try XCTUnwrap(workspace.desk.options().first { $0.key == key })
        let row = OptionRow(option, workspace: workspace)
        workspace.observe { [weak row, workspace] _ in
            if let now = workspace.desk.options().first(where: { $0.key == key }) { row?.follow(now) }
        }
        return row
    }

    private func texts(_ row: OptionRow) -> [String] {
        descendants(row, of: Label.self).filter { !$0.isHidden }.map(\.stringValue)
    }

    private func type(_ typed: String, in row: OptionRow) throws {
        let field = try XCTUnwrap(row.focus as? NSTextField)
        field.stringValue = typed
        row.controlTextDidChange(Notification(name: NSControl.textDidChangeNotification, object: field))
    }

    /// Every option of every tool gives a control that can be reached and has a name for VoiceOver.
    func testEveryOptionOfTheCatalogueHasAControl() {
        let workspace = makeWorkspace()
        var seen: Set<String> = []
        for tool in Catalogue.tools {
            workspace.choose(tool.id)
            // Some options are there only with one of the choices of another.
            var choices: [(key: String, value: String)] = []
            for case .choice(let all, _) in workspace.desk.options().map(\.control) {
                let key = workspace.desk.options().first { if case .choice(all, _) = $0.control { true } else { false } }!.key
                choices += all.map { (key, $0.value) }
            }
            for choice in choices + [("", "")] {
                workspace.choose(choice.value, for: choice.key)
                for option in workspace.desk.options() {
                    seen.insert("\(tool.id) \(option.key)")
                    let row = OptionRow(option, workspace: workspace)
                    XCTAssertNotNil(row.focus, "\(tool.id) \(option.key)")
                    let label = (row.focus as? NSControl)?.accessibilityLabel() ?? ""
                    let title = (row.focus as? NSButton)?.title ?? ""
                    XCTAssertFalse(label.isEmpty && title.isEmpty, "\(tool.id) \(option.key)")
                }
            }
        }
        XCTAssertTrue(seen.isSuperset(of: ["split ranges", "split every", "protect new-password", "rotate angle"]), "\(seen)")
    }

    func testARadioButtonChangesTheOption() throws {
        let workspace = makeWorkspace()
        let row = try row("angle", of: "rotate", in: workspace)
        let buttons = descendants(row, of: NSButton.self)
        XCTAssertEqual(buttons.map(\.state), [.on, .off, .off])
        buttons[2].performClick(nil)
        XCTAssertEqual(workspace.typed("angle"), "270")
        XCTAssertEqual(buttons.map(\.state), [.off, .off, .on])
    }

    func testAnImpossibleNumberIsTold() throws {
        let workspace = makeWorkspace()
        workspace.choose("split")
        workspace.choose("every", for: "mode")
        let option = try XCTUnwrap(workspace.desk.options().last)
        let row = OptionRow(option, workspace: workspace)
        workspace.observe { [workspace] _ in workspace.desk.options().last.map(row.follow) }
        let problem = text("app.number.range", "1", "100000")
        for (typed, isGood) in [("7", true), ("0", false), ("many", false), ("", false), ("-3", false), (" 12 ", true)] {
            try type(typed, in: row)
            XCTAssertEqual(texts(row).contains(problem), !isGood, typed)
        }
        XCTAssertEqual(descendants(row, of: NSStepper.self).first?.integerValue, 12)
        XCTAssertEqual((row.focus as? NSTextField)?.stringValue, " 12 ", "what is being typed is not rewritten")
        let stepper = try XCTUnwrap(descendants(row, of: NSStepper.self).first)
        stepper.integerValue = 13
        stepper.sendAction(stepper.action, to: stepper.target)
        XCTAssertEqual(workspace.typed("every"), "13")
        XCTAssertEqual((row.focus as? NSTextField)?.stringValue, "13")
    }

    func testTheProblemTakesThePlaceOfTheHint() throws {
        let workspace = makeWorkspace()
        let row = try row("pages", of: "extract", in: workspace)
        let hint = try XCTUnwrap(workspace.desk.options().first?.hint)
        XCTAssertTrue(texts(row).contains(hint))
        try type("8-3", in: row)
        XCTAssertFalse(texts(row).contains(hint))
        XCTAssertTrue(texts(row).contains { $0.contains("3-8") }, "\(texts(row))")
    }
}
