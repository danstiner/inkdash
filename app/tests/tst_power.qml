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
    SignalSpy { id: badgeSpy; signalName: "badgeChanged" }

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
            { level: 100, parts: 4 }, { level: 81, parts: 4 }, { level: 80, parts: 3 },
            { level: 61, parts: 3 }, { level: 60, parts: 2 }, { level: 41, parts: 2 },
            { level: 40, parts: 1 }, { level: 21, parts: 1 }, { level: 20, parts: 0 },
            { level: 1, parts: 0 }, { level: 0, parts: 0 },
            { level: -5, parts: 0 }, { level: 120, parts: 4 },
        ]
    }
    function test_batteryParts(d) { compare(Power.batteryParts(d.level), d.parts) }

    function test_empty_is_low() {
        // No parts lit exactly when the battery is in its black "low" range.
        for (let level = 0; level <= 100; level++)
            compare(Power.batteryParts(level) === 0, Power.batteryLow(level, false), "level " + level)
    }

    function test_batteryLow() {
        verify(Power.batteryLow(20, false))
        verify(!Power.batteryLow(21, false))
        verify(!Power.batteryLow(20, true))
        verify(Power.batteryLow(0, false))
    }

    function test_mark_parts_visible() {
        const m = createTemporaryObject(markC, root, { level: 70 })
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

    function test_mark_no_change_within_step() {
        const m = createTemporaryObject(markC, root, { level: 79 })
        partsSpy.target = m; colorSpy.target = m; badgeSpy.target = m
        partsSpy.clear(); colorSpy.clear(); badgeSpy.clear()
        m.level = 61
        m.level = 70
        compare(partsSpy.count, 0)
        compare(colorSpy.count, 0)
        compare(badgeSpy.count, 0)
        m.level = 60
        compare(partsSpy.count, 1)
        compare(colorSpy.count, 0)
        compare(badgeSpy.count, 0)
        m.level = 20                // low: black and "!", once
        compare(badgeSpy.count, 1)
        m.level = 10
        compare(badgeSpy.count, 1)
        m.charging = true           // the bolt, once
        compare(badgeSpy.count, 2)
        m.level = 60
        compare(badgeSpy.count, 2)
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

    function test_mark_badge() {
        const m = createTemporaryObject(markC, root, { level: 60 })
        const badge = findChild(m, "badge")
        const body = findChild(m, "body")
        const plain = m.width
        compare(m.badge, "")
        verify(!badge.visible)
        compare(m.lead, 0)
        compare(body.x, 0)

        m.charging = true
        compare(m.badge, "bolt")
        verify(badge.visible)
        compare(m.lead, Theme.px(5.1) + Theme.px(1.7))
        compare(body.x, m.lead)
        compare(m.width, plain + m.lead)
        verify(!findChild(m, "alertBar").visible)
        verify(!findChild(m, "alertDot").visible)
        compare(findChild(m, "bolt").count, 13)

        m.charging = false
        m.level = 15
        compare(m.badge, "alert")
        compare(m.color, Theme.ink)
        verify(findChild(m, "alertBar").visible)
        verify(findChild(m, "alertDot").visible)
        compare(findChild(m, "bolt").count, 0)

        m.charging = true           // low but plugged in: the bolt, grey
        compare(m.badge, "bolt")
        compare(m.color, Qt.color("#aaaaaa"))
    }

    // Screen px at the rM2's scale (Theme.px(v) = round(v * 2.34)).
    function test_mark_badge_geometry() {
        const m = createTemporaryObject(markC, root, { level: 15 })
        const badge = findChild(m, "badge")
        compare(badge.width, 12)
        compare(badge.height, 18)
        const bar = findChild(m, "alertBar"), dot = findChild(m, "alertDot")
        compare([bar.x, bar.y, bar.width, bar.height], [4, 0, 4, 11])
        compare([dot.x, dot.y, dot.width, dot.height], [4, 14, 4, 4])
        compare(findChild(m, "part0").x, findChild(m, "body").x + Theme.px(m.inset))
        compare(findChild(m, "nub").x, findChild(m, "body").x + Theme.px(15) + Theme.px(0.6))
    }

    function test_mark_bolt_pixels() {
        const m = createTemporaryObject(markC, root, { level: 60, charging: true })
        m.x = 0; m.y = 0           // on screen, for the grab
        waitForRendering(m)
        const img = grabImage(m)
        const grey = (x, y) => img.red(x, y) === 0xaa && img.alpha(x, y) === 255
        // The bolt's top and bottom tips, its widest rows, and empty corners.
        verify(grey(6, 0)); verify(grey(7, 0)); verify(!grey(5, 0)); verify(!grey(8, 0))
        verify(grey(11, 7)); verify(grey(0, 10)); verify(!grey(11, 10)); verify(!grey(0, 7))
        verify(grey(4, 17)); verify(grey(5, 17)); verify(!grey(6, 17)); verify(!grey(0, 17))
        verify(!grey(13, 9))         // the gap before the body
        verify(grey(m.lead, 9))      // the body's left edge
    }

    function test_mark_places_itself() {
        const m = createTemporaryObject(markC, root, { level: 60 })
        const body = findChild(m, "body")
        const plain = Power.batteryOrigin(Theme.canvasWidth, Theme.canvasHeight, Theme.pad, Theme.px(15), Theme.px(7.5))
        compare(m.x, plain.x)
        compare(m.y, plain.y)
        const bodyX = m.x + body.x
        m.charging = true
        // badge and body centred together; the body moves right by half the lead
        verify(Math.abs(m.x + (m.lead + body.width) / 2 - Theme.canvasWidth / 2) <= 0.5)
        compare(m.x + body.x, bodyX + 8)
        compare(m.y, plain.y)
    }

    function test_mark_alert_pixels() {
        const m = createTemporaryObject(markC, root, { level: 15 })
        m.x = 0; m.y = 0           // on screen, for the grab
        waitForRendering(m)
        const img = grabImage(m)
        const black = (x, y) => img.red(x, y) === 0 && img.alpha(x, y) === 255
        verify(black(5, 5)); verify(black(6, 10)); verify(!black(5, 12)); verify(black(5, 15))
        verify(!black(1, 5)); verify(!black(10, 5))
    }

    function test_batteryOrigin_with_badge() {
        const w = Theme.px(15), h = Theme.px(7.5), lead = Theme.px(5.1) + Theme.px(1.7)
        const plain = Power.batteryOrigin(Theme.canvasWidth, Theme.canvasHeight, Theme.pad, w, h)
        const o = Power.batteryOrigin(Theme.canvasWidth, Theme.canvasHeight, Theme.pad, w, h, lead)
        compare(o.x % 1, 0)
        compare(o.y, plain.y)
        verify(Math.abs(o.x + (lead + w) / 2 - Theme.canvasWidth / 2) <= 0.5)
        compare(Power.batteryOrigin(Theme.canvasWidth, Theme.canvasHeight, Theme.pad, w, h, 0).x, plain.x)
    }
}
}
