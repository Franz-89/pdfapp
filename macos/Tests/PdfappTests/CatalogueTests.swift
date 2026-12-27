import AppKit
import PdfappCore
import XCTest

@testable import Pdfapp

final class CatalogueTests: XCTestCase {
    func testEveryToolHasASymbolThatExists() {
        for tool in Catalogue.tools {
            XCTAssertNotNil(Catalogue.symbols[tool.id], tool.id)
            let symbol = NSImage(systemSymbolName: Catalogue.symbol(for: tool.id), accessibilityDescription: nil)
            XCTAssertNotNil(symbol, tool.id)
        }
    }

    func testEveryToolIsInOneGroupAndUnknownOnesAreNotLost() {
        var tools = Catalogue.tools
        tools.append(
            Tool(
                id: "new", name: "New", description: "", acceptsPdf: true, acceptsImages: false, minFiles: 1,
                maxFiles: nil, together: false, options: []))
        let grouped = Catalogue.grouped(tools)
        XCTAssertEqual(grouped.flatMap(\.tools).map(\.id).sorted(), tools.map(\.id).sorted())
        XCTAssertEqual(grouped.last?.tools.last?.id, "new")
        XCTAssertEqual(Catalogue.grouped([]), [])
    }

    func testSearchLooksInNameAndDescriptionWithoutAccents() throws {
        let rotate = Tool(
            id: "x", name: "Unità", description: "Gira le pagine", acceptsPdf: true, acceptsImages: false,
            minFiles: 1, maxFiles: nil, together: false, options: [])
        XCTAssertTrue(rotate.matches("unita"))
        XCTAssertTrue(rotate.matches("  PAGINE gir "))
        XCTAssertTrue(rotate.matches(""))
        XCTAssertFalse(rotate.matches("unita password"))
    }

    /// Reads the sources: a text asked for but not written would show as "?".
    func testEveryTextOfTheAppExistsInEveryLanguage() throws {
        let sources = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
            .appendingPathComponent("../../Sources/Pdfapp").standardizedFileURL
        let found = FileManager.default.enumerator(at: sources, includingPropertiesForKeys: nil)
        let files = (found?.allObjects as? [URL] ?? []).filter { $0.pathExtension == "swift" }
        XCTAssertGreaterThan(files.count, 10)
        let call = try NSRegularExpression(pattern: #""((?:app|error)\.[a-z.-]+)""#)
        var keys: Set<String> = []
        for file in files {
            let code = try String(contentsOf: file, encoding: .utf8)
            for match in call.matches(in: code, range: NSRange(code.startIndex..., in: code)) {
                keys.insert(String(code[Range(match.range(at: 1), in: code)!]))
            }
        }
        XCTAssertGreaterThan(keys.count, 50)
        for language in [Language.english, .italian] {
            for key in keys {
                let exists = findText(language: language, key: key, values: []) != nil
                let isCounted = ["one", "many"].allSatisfy {
                    findText(language: language, key: "\(key).\($0)", values: []) != nil
                }
                XCTAssertTrue(exists || isCounted, "\(language) \(key)")
            }
        }
    }
}
