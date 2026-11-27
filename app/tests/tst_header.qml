import QtQuick
import QtTest
import inkdash

Item {
    id: root
    width: 800; height: 600

    Component { id: spyC; SignalSpy {} }
    Component { id: headC; Masthead { width: 501.33; now: new Date(2026, 10, 26, 14, 47) } }

    TestCase {
        name: "Masthead"
        when: windowShown

        function test_day_beside_time_date_under_day() {
            const head = createTemporaryObject(headC, root)
            const time = findChild(head, "time"), day = findChild(head, "day"), date = findChild(head, "date")
            compare(head.height, Theme.h1[1])
            compare(day.x, time.width + 16)
            compare(day.text, "Thursday")
            compare(date.x, day.x)
            compare(date.text, "26 November")
            verify(date.y > day.y)
        }

        function test_long_date_keeps_the_month() {
            const head = createTemporaryObject(headC, root, { now: new Date(2026, 8, 30, 12, 47) })
            const date = findChild(head, "date")
            compare(date.text, "30 September")
            verify(date.x + date.width <= head.width)
        }

        function test_long_press_opens_the_menu() {
            const head = createTemporaryObject(headC, root)
            const spy = createTemporaryObject(spyC, root, { target: head, signalName: "menuRequested" })
            mousePress(head, head.width - 10, head.height / 2); wait(900); mouseRelease(head, head.width - 10, head.height / 2)
            compare(spy.count, 1)
        }
    }
}
