import QtQuick
import QtTest
import inkdash
import "../qml/Power.js" as Power

Item {
    id: root
    width: 800; height: 600
    Component { id: markC; BatteryMark { known: true; level: 60; charging: false } }
    SignalSpy { id: partsSpy; signalName: "partsChanged" }
    SignalSpy { id: colorSpy; signalName: "colorChanged" }

TestCase {
    name: "Power"
    when: windowShown

    function test_lowScreen_data() {
        return [
            { tag: "enter at 5", was: false, known: true, level: 5, charging: false, low: true },
            { tag: "not at 6", was: false, known: true, level: 6, charging: false, low: false },
            { tag: "stays at 9", was: true, known: true, level: 9, charging: false, low: true },
            { tag: "stays at 10", was: true, known: true, level: 10, charging: false, low: true },
            { tag: "leaves above 10", was: true, known: true, level: 11, charging: false, low: false },
            { tag: "leaves charging", was: true, known: true, level: 3, charging: true, low: false },
            { tag: "unknown stays low", was: true, known: false, level: 3, charging: false, low: true },
            { tag: "unknown stays out", was: false, known: false, level: 3, charging: false, low: false },
        ]
    }
    function test_lowScreen(d) { compare(Power.lowScreen(d.was, d.known, d.level, d.charging), d.low) }

    function test_low_from_start() {
        verify(Power.lowScreen(false, true, 3, false))
    }

    function test_low_hysteresis() {
        let low = Power.lowScreen(false, true, 3, false)
        verify(low)
        low = Power.lowScreen(low, true, 4, true)       // plugged in
        verify(!low)
        low = Power.lowScreen(low, true, 7, false)      // unplugged at 7%: stays out
        verify(!low)
    }

    function test_reportMessage() {
        compare(Power.reportMessage({ known: true, level: 87, charging: false }),
                { type: "device", battery: { level: 87, charging: false } })
        compare(Power.reportMessage({ known: true, level: 3, charging: true }).battery.charging, true)
    }

    function test_noReportWhenUnknown() {
        compare(Power.reportMessage({ known: false, level: 0, charging: false }), null)
    }

    function test_batteryParts_data() {
        return [
            { level: 100, parts: 4 }, { level: 76, parts: 4 }, { level: 75, parts: 3 },
            { level: 51, parts: 3 }, { level: 50, parts: 2 }, { level: 26, parts: 2 },
            { level: 25, parts: 1 }, { level: 1, parts: 1 }, { level: 0, parts: 0 },
            { level: -5, parts: 0 }, { level: 120, parts: 4 },
        ]
    }
    function test_batteryParts(d) { compare(Power.batteryParts(d.level), d.parts) }

    function test_batteryLow() {
        verify(Power.batteryLow(20, false))
        verify(!Power.batteryLow(21, false))
        verify(!Power.batteryLow(20, true))
        verify(Power.batteryLow(0, false))
    }

    function test_mark_parts_visible() {
        const m = createTemporaryObject(markC, root, { level: 60 })
        compare(m.parts, 3)
        for (let i = 0; i < 4; i++)
            compare(findChild(m, "part" + i).visible, i < 3)
        m.level = 100
        for (let i = 0; i < 4; i++)
            verify(findChild(m, "part" + i).visible)
    }

    function test_mark_colour() {
        const m = createTemporaryObject(markC, root, { level: 60 })
        compare(m.color, Qt.color("#aaaaaa"))
        m.level = 20
        compare(m.color, Theme.ink)
        m.charging = true
        compare(m.color, Qt.color("#aaaaaa"))
        compare(findChild(m, "body").border.color, Qt.color("#aaaaaa"))
    }

    function test_mark_hidden_unknown() {
        const m = createTemporaryObject(markC, root, { known: false })
        verify(!m.visible)
        m.known = true
        verify(m.visible)
    }

    function test_mark_no_change_within_quarter() {
        const m = createTemporaryObject(markC, root, { level: 74 })
        partsSpy.target = m; colorSpy.target = m
        partsSpy.clear(); colorSpy.clear()
        m.level = 51
        m.level = 60
        compare(partsSpy.count, 0)
        compare(colorSpy.count, 0)
        m.level = 50
        compare(partsSpy.count, 1)
        compare(colorSpy.count, 0)
    }

    function test_mark_size() {
        const m = createTemporaryObject(markC, root)
        const body = findChild(m, "body")
        compare(body.width, Theme.px(15))
        compare(body.height, Theme.px(7.5))
        compare(body.border.width, Theme.px(1.1))
        compare(body.radius, Theme.px(1.6))
        compare(m.width, Theme.px(15) + Theme.px(0.6) + Theme.px(1.2))
    }

    function test_mark_whole_pixels() {
        const m = createTemporaryObject(markC, root)
        const body = findChild(m, "body")
        const nub = findChild(m, "nub")
        compare(body.y % 1, 0)
        compare(nub.x % 1, 0)
        compare(nub.y % 1, 0)
        for (let i = 0; i < 4; i++) {
            const p = findChild(m, "part" + i)
            compare(p.x % 1, 0); compare(p.y % 1, 0); compare(p.width % 1, 0); compare(p.height % 1, 0)
        }
    }

    function test_batteryOrigin_whole_pixels() {
        const w = Theme.px(15), h = Theme.px(7.5)
        const o = Power.batteryOrigin(Theme.canvasWidth, Theme.canvasHeight, Theme.pad, w, h)
        compare(o.x % 1, 0)
        compare(o.y % 1, 0)
        verify(Math.abs(o.x + w / 2 - Theme.canvasWidth / 2) <= 0.5)
        verify(Math.abs(o.y + h / 2 - (Theme.canvasHeight - Theme.pad / 2)) <= 0.5)
    }
}
}
