import QtQuick
import QtTest
import inkdash

Item {
    width: 800; height: 480

    TodayList {
        id: today
        width: 232; height: 247
        now: new Date(2026, 10, 26, 14, 47)
        events: [{start: "13:30", end: "14:30", title: "b"},
                 {start: "10:00", end: "11:00", title: "a"},
                 {start: "16:00", end: "19:00", title: "c"}]
        tasks: [{id: "1", title: "x", done: false}, {id: "2", title: "y", done: true}]
    }
    TodayList {
        id: tight
        width: 232; height: 100
        now: new Date(2026, 10, 26, 14, 47)
        events: [{start: "10:00", end: "11:00", title: "a"}, {start: "16:00", end: "19:00", title: "c"}]
        tasks: [{id: "1", title: "x", done: false}, {id: "3", title: "z", done: false}]
    }

    TestCase {
        name: "TodayList"
        when: windowShown

        function test_rows() {
            compare(today.rows.map(r => [r.title, !!r.bold]),
                    [["a", false], ["b", false], ["c", true], ["x", false]])
        }

        function test_tightDropsFinishedFirst() {
            compare(tight.maxRows, 3)
            compare(tight.rows.map(r => r.title), ["c", "x", "z"])
        }

        // Runs last (alphabetical), as it toggles shared state.
        function test_zTickedTaskLingersThenDrops() {
            today.toggle("1")
            compare(!!today.ticked["1"], true)
            compare(today.rows.length, 4)
            tryVerify(() => today.rows.length === 3, 5000)
            compare(today.rows.map(r => r.title), ["a", "b", "c"])
        }
    }
}
