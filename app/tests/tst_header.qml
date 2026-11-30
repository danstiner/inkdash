import QtQuick
import QtTest
import inkdash

Item {
    id: root
    width: 1872; height: 1404

    Component { id: spyC; SignalSpy {} }
    Component { id: headC; Masthead { width: Theme.px(501.33); now: new Date(2026, 10, 26, 14, 47) } }
    Component { id: wxC; Weather { width: 549 } }
    readonly property var sample: ({ condition: "rainy", temperature: 52, high: 54, low: 41, daily: [
        {day: "Fri", condition: "rainy", high: 50, low: 39}, {day: "Sat", condition: "cloudy", high: 47, low: 36},
        {day: "Sun", condition: "partlycloudy", high: 49, low: 38}] })

    TestCase {
        name: "Masthead"
        when: windowShown

        function test_day_beside_time_date_under_day() {
            const head = createTemporaryObject(headC, root)
            const time = findChild(head, "time"), day = findChild(head, "day"), date = findChild(head, "date")
            compare(head.height, Theme.h1[1])
            verify(day.x >= time.width + Theme.px(16))
            compare(day.text, "Thursday")
            compare(date.x, day.x)
            compare(date.text, "26 November")
            verify(date.y > day.y)
        }

        function dayXAt(h, m) {
            const head = createTemporaryObject(headC, root, { now: new Date(2026, 10, 26, h, m) })
            const time = findChild(head, "time"), day = findChild(head, "day")
            verify(day.x >= time.width + Theme.px(16), time.text)
            return day.x
        }

        function test_day_does_not_move_as_minutes_change() {
            const x = dayXAt(2, 11)
            compare(dayXAt(2, 47), x)
            compare(dayXAt(9, 8), x)
            compare(dayXAt(13, 0), x)               // 1:00 pm
            const x5 = dayXAt(10, 0)
            compare(dayXAt(12, 47), x5)
            compare(dayXAt(22, 31), x5)
            verify(x5 > x)
        }

        function test_day_clears_every_time() {
            for (let h = 0; h < 24; h++)
                for (let m = 0; m < 60; m += 13) {
                    const head = createTemporaryObject(headC, root, { now: new Date(2026, 10, 26, h, m) })
                    verify(findChild(head, "day").x >= findChild(head, "time").width + Theme.px(16), h + ":" + m)
                    head.destroy()
                }
        }

        function test_long_date_keeps_the_month() {
            const head = createTemporaryObject(headC, root, { now: new Date(2026, 8, 30, 12, 47) })
            const date = findChild(head, "date")
            compare(date.text, "30 September")
            verify(date.x + date.width <= head.width)
            const wide = createTemporaryObject(headC, root, { now: new Date(2026, 10, 25, 10, 8) })
            const wday = findChild(wide, "day")
            compare(wday.text, "Wednesday")
            verify(wday.x + wday.width <= wide.width)
        }

        function test_battery_hidden_at_step_0() {
            const head = createTemporaryObject(headC, root)
            verify(!findChild(head, "battery").visible)
            head.batteryStep = 50
            verify(findChild(head, "battery").visible)
        }

        function test_battery_fill_ratio() {
            const head = createTemporaryObject(headC, root, { batteryStep: 20 })
            const fill = findChild(head, "fill")
            const w20 = fill.width
            head.batteryStep = 100
            compare(fill.width / w20, 5)
            head.batteryStep = 60
            compare(fill.width / w20, 3)
        }

        function test_battery_colour_and_bolt() {
            const head = createTemporaryObject(headC, root, { batteryStep: 40 })
            const fill = findChild(head, "fill"), bolt = findChild(head, "bolt")
            compare(fill.color, Theme.grey)
            verify(!bolt.visible)
            head.batteryLow = true
            compare(fill.color, Theme.ink)
            head.batteryLow = false
            head.batteryCharging = true
            verify(bolt.visible)
            compare(fill.color, Theme.grey)
        }

        function test_battery_top_right_beside_day() {
            const head = createTemporaryObject(headC, root, { now: new Date(2026, 10, 25, 12, 59), batteryStep: 100, batteryCharging: true })
            const b = findChild(head, "battery"), day = findChild(head, "day"), bolt = findChild(head, "bolt")
            compare(day.text, "Wednesday")
            compare(b.x + b.width, head.width)
            verify(b.x >= 0 && b.y >= 0)
            verify(day.x + day.width <= b.x + bolt.x, "day ends %1, bolt starts %2".arg(day.x + day.width).arg(b.x + bolt.x))
            const mid = b.y + b.height / 2
            verify(mid > day.y && mid < day.y + day.height)
        }

        function test_long_press_opens_the_menu() {
            const head = createTemporaryObject(headC, root)
            const spy = createTemporaryObject(spyC, root, { target: head, signalName: "menuRequested" })
            mousePress(head, head.width - 10, head.height / 2); wait(900); mouseRelease(head, head.width - 10, head.height / 2)
            compare(spy.count, 1)
        }
    }

    TestCase {
        name: "Weather"
        when: windowShown

        function test_fills_the_column() {
            const wx = createTemporaryObject(wxC, root, { weather: sample })
            compare(wx.height, 157)                  // 2 x (49 + 5) + 49
            fuzzyCompare(wx.tempsX + wx.tempsWidth, wx.width, 0.5)
            verify(wx.gap > Theme.px(9))             // ~10.3 with the sample
            compare(wx.nowSize, Theme.h2[0])
            fuzzyCompare(wx.iconX - (wx.dayX + wx.dayWidth), wx.gap, 0.01)
        }

        function test_hot_and_cold_still_fit() {
            for (const t of [[100, 85, 102, 88], [-10, -15, -12, -20]]) {
                const w = { condition: "sunny", temperature: t[0], high: t[0], low: t[1], daily: [
                    {day: "Wed", condition: "sunny", high: t[2], low: t[3]},
                    {day: "Thu", condition: "sunny", high: t[2], low: t[3]},
                    {day: "Fri", condition: "sunny", high: t[2], low: t[3]}] }
                const wx = createTemporaryObject(wxC, root, { weather: w })
                verify(wx.gap >= Theme.px(6), String(t))
                verify(wx.tempsX + wx.tempsWidth <= wx.width + 0.5, String(t))
                verify(wx.nowSize < Theme.h2[0] && wx.nowSize > Theme.h3[0], String(t))   // ~30-32: shrinks to fit, not to H3
            }
        }

        function test_no_weather() {
            const wx = createTemporaryObject(wxC, root, { weather: null })
            verify(wx)
        }
    }
}
