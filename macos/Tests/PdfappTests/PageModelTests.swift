import PdfappCore
import XCTest

@testable import Pdfapp

final class PageEditsTests: XCTestCase {
    /// `a1` is the first page of the first file; `a1>` is turned to the right.
    private func shown(_ edits: PageEdits) -> String {
        let turns = [0: "", 90: ">", 180: "v", 270: "<"]
        return edits.pages.map { "\("abc".map(String.init)[$0.source])\($0.page + 1)\(turns[$0.rotation]!)" }
            .joined(separator: " ")
    }

    private func ids(_ edits: PageEdits, _ positions: Int...) -> Set<Int> { Set(positions.map { edits.pages[$0].id }) }

    func testTheFilesFollowOneAnother() {
        let edits = PageEdits(pageCounts: [2, 0, 1])
        XCTAssertEqual(shown(edits), "a1 a2 c1")
        XCTAssertFalse(edits.isChanged || edits.canUndo || edits.canRedo)
        XCTAssertEqual(PageEdits(pageCounts: []).pages, [])
    }

    func testEveryKindOfChange() {
        var edits = PageEdits(pageCounts: [5])
        edits.perform(.move(ids(edits, 3, 0), to: 3))
        XCTAssertEqual(shown(edits), "a2 a3 a1 a4 a5")
        edits.perform(.rotate(ids(edits, 0, 1), by: -90))
        edits.perform(.rotate(ids(edits, 1), by: 180))
        XCTAssertEqual(shown(edits), "a2< a3> a1 a4 a5")
        let copies = edits.copies(of: ids(edits, 0, 4))
        edits.perform(.insert(copies, at: 5))
        XCTAssertEqual(shown(edits), "a2< a3> a1 a4 a5 a2< a5")
        // A copy is another page: removing it leaves the first one.
        edits.perform(.remove(ids(edits, 5)))
        XCTAssertEqual(shown(edits), "a2< a3> a1 a4 a5 a5")
        let new = edits.newPages(source: 1, count: 2)
        edits.perform(.insert(new, at: 1))
        XCTAssertEqual(shown(edits), "a2< b1 b2 a3> a1 a4 a5 a5")
        XCTAssertEqual(Set(edits.pages.map(\.id)).count, 8)
        edits.perform(.reset)
        XCTAssertEqual(shown(edits), "a1 a2 a3 a4 a5")
        XCTAssertFalse(edits.isChanged)

        // All the way back and forth, the reset included.
        var backwards: [String] = []
        while edits.canUndo {
            edits.undo()
            backwards.append(shown(edits))
        }
        XCTAssertEqual(backwards.first, "a2< b1 b2 a3> a1 a4 a5 a5")
        XCTAssertEqual(backwards.last, "a1 a2 a3 a4 a5")
        while edits.canRedo { edits.redo() }
        XCTAssertEqual(shown(edits), "a1 a2 a3 a4 a5")
        XCTAssertEqual(edits.done, 7)
    }

    func testWhatMakesNoDifferenceIsNotRemembered() {
        var edits = PageEdits(pageCounts: [3])
        for change in [
            PageChange.move(ids(edits, 1), to: 1), .move(ids(edits, 1), to: 2), .move([], to: 0),
            .rotate(ids(edits, 0), by: 360), .remove([]), .remove([99]), .insert([], at: 0), .reset,
        ] {
            XCTAssertFalse(edits.perform(change), "\(change)")
        }
        XCTAssertFalse(edits.canUndo)
    }

    func testDoingSomethingElseForgetsWhatWasUndone() {
        var edits = PageEdits(pageCounts: [3])
        edits.perform(.remove(ids(edits, 0)))
        edits.undo()
        XCTAssertTrue(edits.canRedo)
        edits.perform(.rotate(ids(edits, 0), by: 90))
        XCTAssertFalse(edits.canRedo)
        XCTAssertEqual(shown(edits), "a1> a2 a3")
    }

    func testPositionsOutOfPlaceAreTheEnds() {
        var edits = PageEdits(pageCounts: [3])
        edits.perform(.move(ids(edits, 0), to: 99))
        XCTAssertEqual(shown(edits), "a2 a3 a1")
        edits.perform(.move(ids(edits, 2), to: -5))
        XCTAssertEqual(shown(edits), "a1 a2 a3")
    }

    /// Random changes, compared at every step with a list of what the pages were.
    func testUndoIsExactWithManyChanges() {
        var random = Seeded(state: 7)
        var edits = PageEdits(pageCounts: [40, 10])
        var history = [edits.pages]
        for _ in 0..<2000 {
            if Int.random(in: 0..<10, using: &random) < 3, history.count > 1 {
                edits.undo()
                history.removeLast()
            } else {
                let some = Set(edits.pages.shuffled(using: &random).prefix(3).map(\.id))
                let place = Int.random(in: 0...edits.pages.count, using: &random)
                let change: PageChange =
                    switch Int.random(in: 0..<5, using: &random) {
                    case 0: .insert(edits.copies(of: some), at: place)
                    case 1: .remove(some)
                    case 2: .rotate(some, by: 90)
                    default: .move(some, to: place)
                    }
                if edits.perform(change) { history.append(edits.pages) }
            }
            XCTAssertEqual(edits.pages, history.last)
        }
        XCTAssertGreaterThan(history.count, 300)
        let last = edits.pages
        let steps = edits.done
        while edits.canUndo { edits.undo() }
        XCTAssertEqual(edits.pages, edits.original)
        for _ in 0..<steps { edits.redo() }
        XCTAssertEqual(edits.pages, last)
    }

    func testThousandsOfPagesAreQuick() {
        var edits = PageEdits(pageCounts: [5000])
        let start = Date()
        for step in 0..<300 { edits.perform(.move(ids(edits, step, step + 700), to: 4000)) }
        for _ in 0..<300 { edits.undo() }
        XCTAssertEqual(edits.pages, edits.original)
        let each = Date().timeIntervalSince(start) / 600
        print("a change on 5000 pages: \((each * 1000).formatted()) ms")
        XCTAssertLessThan(each, 0.1)
    }

    private struct Seeded: RandomNumberGenerator {
        var state: UInt64
        mutating func next() -> UInt64 {
            state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return state ^ (state >> 29)
        }
    }
}

final class PageSelectionTests: XCTestCase {
    private func selection(_ text: String, _ count: Int = 10) throws -> PageSelection {
        let groups = try readPageGroups(language: .english, text: text, pageCount: UInt32(count))
        return PageSelection(count: count, parts: groups.map { Int($0.first)...Int($0.last) })
    }

    func testTextAndPagesAreTheSameThing() throws {
        for text in ["1", "1-3, 5", "1-3, 4-8", "10", "5, 1-2", "1-10"] {
            XCTAssertEqual(try selection(text).text, text)
        }
        XCTAssertEqual(try selection("8-").text, "8-10")
        XCTAssertEqual(try selection("1-3, 5").pages, IndexSet([0, 1, 2, 4]))
        XCTAssertEqual(PageSelection(count: 10).text, "")
    }

    func testChoosingPagesJoinsThoseNextToEachOther() {
        var selection = PageSelection(count: 10)
        selection.choose([4, 0, 1, 2, 9])
        XCTAssertEqual(selection.text, "1-3, 5, 10")
        selection.choose([])
        XCTAssertEqual(selection.text, "")
    }

    func testCuts() throws {
        var selection = PageSelection(count: 10)
        selection.toggleCut(before: 3)
        XCTAssertEqual(selection.text, "1-3, 4-10")
        selection.toggleCut(before: 7)
        XCTAssertEqual(selection.text, "1-3, 4-7, 8-10")
        XCTAssertEqual((0..<10).filter(selection.isCut), [3, 7])
        XCTAssertEqual(selection.part(of: 5), 1)
        selection.toggleCut(before: 3)
        XCTAssertEqual(selection.text, "1-7, 8-10")
        // At the ends there is nothing to cut.
        selection.toggleCut(before: 0)
        selection.toggleCut(before: 10)
        XCTAssertEqual(selection.text, "1-7, 8-10")
    }

    func testChoosingOtherPagesKeepsTheCuts() throws {
        var typed = try selection("1-3, 4-8")
        typed.choose(IndexSet(integersIn: 0..<10))
        XCTAssertEqual(typed.text, "1-3, 4-10")
        typed.choose([4])
        XCTAssertEqual(typed.text, "5")
        typed.choose(IndexSet(integersIn: 1..<6))
        XCTAssertEqual(typed.text, "2-3, 4-6")
    }

    func testDividingAroundSomePages() {
        var selection = PageSelection(count: 10)
        selection.divide(around: [3, 4, 5])
        XCTAssertEqual(selection.text, "1-3, 4-6, 7-10")
        selection.divide(around: [0])
        XCTAssertEqual(selection.text, "1, 2-3, 4-6, 7-10")
        selection.divide(around: [9])
        XCTAssertEqual(selection.text, "1, 2-3, 4-6, 7-9, 10")
    }

    func testPartsThatOverlapAreShownAndNotLost() throws {
        let typed = try selection("1-5, 3-8")
        XCTAssertEqual(typed.text, "1-5, 3-8")
        XCTAssertEqual(typed.part(of: 3), 0)
        XCTAssertEqual(typed.part(of: 7), 1)
    }
}
