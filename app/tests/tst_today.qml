import QtQuick
import QtTest
import inkdash

Item {
    id: root
    width: 800; height: 480

    Component {
        id: todayC
        TodayList { width: 232; height: 247; now: new Date(2026, 10, 26, 14, 47) }
    }
    Component {
        id: tightC
        TodayList { width: 232; height: 100; now: new Date(2026, 10, 26, 14, 47) }
    }

    TestCase {
        name: "TodayList"
        when: windowShown

        function test_rows() {
            const today = createTemporaryObject(todayC, root, {
                events: [{start: "13:30", end: "14:30", title: "b"},
                         {start: "10:00", end: "11:00", title: "a"},
                         {start: "16:00", end: "19:00", title: "c"}],
                tasks: [{id: "1", title: "x", done: false}, {id: "2", title: "y", done: true}]
            })
            compare(today.rows.map(r => [r.title, !!r.bold]),
                    [["a", false], ["b", false], ["c", true], ["x", false]])
        }

        function test_tightDropsFinishedFirst() {
            const tight = createTemporaryObject(tightC, root, {
                events: [{start: "10:00", end: "11:00", title: "a"}, {start: "16:00", end: "19:00", title: "c"}],
                tasks: [{id: "1", title: "x", done: false}, {id: "3", title: "z", done: false}]
            })
            compare(tight.maxRows, 3)
            compare(tight.rows.map(r => r.title), ["c", "x", "z"])
        }

        function test_tickedTaskLingersThenDrops() {
            const today = createTemporaryObject(todayC, root, {
                events: [{start: "13:30", end: "14:30", title: "b"},
                         {start: "10:00", end: "11:00", title: "a"},
                         {start: "16:00", end: "19:00", title: "c"}],
                tasks: [{id: "1", title: "x", done: false}, {id: "2", title: "y", done: true}]
            })
            today.toggle("1")
            compare(!!today.ticked["1"], true)
            compare(today.rows.length, 4)
            tryVerify(() => today.rows.length === 3, 5000)
            compare(today.rows.map(r => r.title), ["a", "b", "c"])
        }

        function test_today_keeps_tick_on_same_tasks() {
            const today = createTemporaryObject(todayC, root, {
                events: [],
                tasks: [{id: "1", title: "x", done: false}, {id: "2", title: "y", done: false}]
            })
            today.toggle("1")
            today.tasks = [{id: "1", title: "x", done: false}, {id: "2", title: "y", done: false}]
            compare(!!today.ticked["1"], true)
            today.tasks = [{id: "2", title: "y", done: false}]
            compare(!!today.ticked["1"], false)
        }

        function test_allDayFirst() {
            const today = createTemporaryObject(todayC, root, {
                events: [{start: "16:00", end: "19:00", title: "c"},
                         {title: "Thanksgiving", allDay: true},
                         {start: "10:00", end: "11:00", title: "a"}],
                tasks: []
            })
            compare(today.rows.map(r => [r.title, r.time, !!r.bold]),
                    [["Thanksgiving", "", false], ["a", "10:00", false], ["c", "4:00", true]])
        }

        function test_allDayKeptWhenTight() {
            const tight = createTemporaryObject(tightC, root, {
                events: [{title: "T", allDay: true},
                         {start: "10:00", end: "11:00", title: "a"},
                         {start: "16:00", end: "19:00", title: "c"}],
                tasks: [{id: "1", title: "x", done: false}]
            })
            compare(tight.maxRows, 3)
            compare(tight.rows.map(r => r.title), ["T", "c", "x"])
        }

        function test_allDayTitleStartsAtLeftEdge() {
            const today = createTemporaryObject(todayC, root, {
                events: [{title: "Thanksgiving", allDay: true},
                         {start: "10:00", end: "11:00", title: "a"}],
                tasks: []
            })
            const allDay = findChild(findChild(today, "row0"), "title")
            const timed = findChild(findChild(today, "row1"), "title")
            compare(allDay.x, 0)
            compare(allDay.width, today.width)
            verify(timed.x > 40)           // timed rows keep the time column
        }
    }
}
