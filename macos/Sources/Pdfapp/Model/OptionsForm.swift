import Foundation
import PdfappCore

/// The options of a tool while they are being filled in. It knows nothing of the single tools: everything
/// comes from the catalogue.
@MainActor
final class OptionsForm {
    let tool: Tool
    private var values: [String: OptionValue] = [:]
    var onChange: () -> Void = {}

    /// `saved` are the options of the last time. Those that are not in the catalogue are ignored.
    init(tool: Tool, saved: [NamedValue] = []) {
        self.tool = tool
        for option in tool.options {
            values[option.key] = saved.first { $0.key == option.key }?.value ?? option.kind.initial
        }
    }

    /// The options to show now, in order: some depend on the value of another.
    var visible: [ToolOption] {
        tool.options.filter { option in
            guard let when = option.when else { return true }
            return values[when.key] == .text(text: when.value)
        }
    }

    func value(_ key: String) -> OptionValue? { values[key] }

    /// The value of a choice, a text, a range of pages or a password.
    func string(_ key: String) -> String {
        switch values[key] {
        case .text(let text): text
        case .password(let password): password
        default: ""
        }
    }

    func set(_ key: String, _ value: OptionValue) {
        guard values[key] != value else { return }
        values[key] = value
        onChange()
    }

    private func isBlank(_ option: ToolOption) -> Bool {
        switch values[option.key] {
        case nil: true
        // An empty number is a mistake to correct: it has a default, so it is never just missing.
        case .text where option.kind.isNumber: false
        case .text(let text): text.trimmingCharacters(in: .whitespaces).isEmpty
        case .password(let password): password.isEmpty
        case .pages(let pages): pages.isEmpty
        case .number, .flag: false
        }
    }

    /// What to correct in what was typed, or `nil`. An empty field is not a mistake yet. With a page count,
    /// a page that does not exist is one too.
    func problem(_ option: ToolOption, pageCount: UInt32? = nil) -> String? {
        guard !isBlank(option), case .text(let typed)? = values[option.key] else { return nil }
        do {
            switch option.kind {
            case .pageRange:
                _ = try readPageRanges(language: Texts.language, text: typed, pageCount: pageCount)
            case .pageList:
                _ = try readPageList(language: Texts.language, text: typed)
            case .number(let min, let max, _):
                // A good number is kept as a number: this is what was typed in its place.
                return text("app.number.range", min.formatted(.number.grouping(.never)), max.formatted(.number.grouping(.never)))
            default: break
            }
            return nil
        } catch {
            return error.failure.message
        }
    }

    /// The required options still empty.
    var missing: [ToolOption] {
        visible.filter { $0.required && isBlank($0) }
    }

    func isReady(pageCount: UInt32? = nil) -> Bool {
        missing.isEmpty && visible.allSatisfy { problem($0, pageCount: pageCount) == nil }
    }

    /// The values for the engine.
    var request: [NamedValue] {
        visible.compactMap { option in
            guard !isBlank(option), let value = values[option.key] else { return nil }
            if case .pageList = option.kind, case .text(let typed) = value {
                guard let pages = try? readPageList(language: Texts.language, text: typed) else { return nil }
                return NamedValue(key: option.key, value: .pages(pages: pages))
            }
            return NamedValue(key: option.key, value: value)
        }
    }

    /// The new password, when the tool sets one: the results open only with it.
    var newPassword: String? {
        for option in visible {
            if case .password = option.kind, case .password(let password)? = values[option.key],
                !password.isEmpty
            {
                return password
            }
        }
        return nil
    }
}

extension OptionKind {
    var isNumber: Bool {
        if case .number = self { true } else { false }
    }

    var initial: OptionValue {
        switch self {
        case .choice(_, let initial): .text(text: initial)
        case .number(_, _, let initial): .number(number: initial)
        case .flag(let initial): .flag(flag: initial)
        // Left empty also when it has a default: the core puts it in.
        case .pageRange, .text, .pageList: .text(text: "")
        case .password: .password(password: "")
        }
    }
}
