import Foundation
import PdfappCore

/// Every text shown to people comes from the core, so that all the apps say the same things.
enum Texts {
    /// The language macOS chose for this app: the one of the system, or the one set for this app alone in
    /// the system settings. English when we have neither.
    static var language: Language = languageNamed(
        locale: Bundle.main.preferredLocalizations.first ?? "en")
}

/// The text with this key, with the values in the place of `{0}`, `{1}`.
func text(_ key: String, _ values: String...) -> String {
    guard let found = findText(language: Texts.language, key: key, values: values) else {
        assertionFailure("no text for \(key)")
        return "?"
    }
    return found
}

/// For texts that have one form for a single thing and one for more: `key.one` and `key.many`.
func counted(_ key: String, _ count: Int) -> String {
    countInWords(language: Texts.language, key: key, count: UInt64(count))
}

/// Never `formatted()`, which follows the region of the system: the texts beside it come from the core, in the
/// language of the app, and the same window would have two ways of writing a number.
func number(_ number: Int) -> String { numberInWords(language: Texts.language, number: UInt64(number)) }
