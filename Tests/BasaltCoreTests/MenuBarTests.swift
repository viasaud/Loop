import Foundation
import Testing
@testable import BasaltCore

@Suite struct MenuBarTests {
    @Test func theGraphShowsAnIdleMac() {
        // Under a straight scale 1% and 12% would be the same stub; here they differ.
        let heights = [0.0, 0.01, 0.04, 0.12, 0.25, 0.5, 1.0].map { MenuBarLayout.barHeight($0, full: 13) }
        #expect(heights == [1, 1, 3, 5, 7, 9, 13])
        #expect(MenuBarLayout.barHeight(.nan, full: 13) == 1)
        #expect(MenuBarLayout.barHeight(7, full: 13) == 13)
    }

    @Test func barsAreTheBusiestOfTheirReadingsNewestLast() {
        // Ten readings, three bars of two: the oldest readings fall off the left.
        #expect(MenuBarLayout.bars([9, 9, 9, 9, 1, 2, 3, 4, 5, 6], count: 3, perBar: 2) == [2, 4, 6])
        // Too few readings: empty bars on the left, and a short first group still counts.
        #expect(MenuBarLayout.bars([0.5, 0.2, 0.7], count: 4, perBar: 2) == [0, 0, 0.5, 0.7])
        #expect(MenuBarLayout.bars([], count: 2, perBar: 3) == [0, 0])
        // Ten bars always span a minute.
        #expect(MenuBarLayout.readingsPerBar(interval: 1, count: 10) == 6)
        #expect(MenuBarLayout.readingsPerBar(interval: 2, count: 10) == 3)
        #expect(MenuBarLayout.readingsPerBar(interval: 5, count: 10) == 1)
        // The height the app draws with.
        #expect(MenuBarLayout.barHeight(0.03, full: 14) == 2)
        #expect(MenuBarLayout.barHeight(1, full: 14) == 14)
    }

    @Test func aSlotWidensAtOnceAndNarrowsOnlyAfterAWhile() {
        var slot = MenuBarLayout.StickyWidth(hold: 60)
        let start = Date(timeIntervalSince1970: 1_800_000_000)
        #expect(slot.width(for: 14, at: start) == 14)
        // "10%" needs more room: given immediately.
        #expect(slot.width(for: 21, at: start.addingTimeInterval(2)) == 21)
        // Back to one digit: the room is kept, so the item does not twitch.
        #expect(slot.width(for: 14, at: start.addingTimeInterval(4)) == 21)
        #expect(slot.width(for: 14, at: start.addingTimeInterval(61)) == 21)
        // A minute after it was last needed, it is given back.
        #expect(slot.width(for: 14, at: start.addingTimeInterval(63)) == 14)
        // Each use of the wider width restarts the wait.
        #expect(slot.width(for: 21, at: start.addingTimeInterval(70)) == 21)
        #expect(slot.width(for: 21, at: start.addingTimeInterval(120)) == 21)
        #expect(slot.width(for: 14, at: start.addingTimeInterval(170)) == 21)
        #expect(slot.width(for: 14, at: start.addingTimeInterval(181)) == 14)
    }
}
