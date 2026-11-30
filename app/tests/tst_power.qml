import QtQuick
import QtTest
import "../qml/Power.js" as Power

TestCase {
    name: "Power"

    function test_warningStep_data() {
        return [
            { tag: "20 is not under 20", known: true, level: 20, charging: false, step: 0 },
            { tag: "19", known: true, level: 19, charging: false, step: 20 },
            { tag: "15", known: true, level: 15, charging: false, step: 20 },
            { tag: "14", known: true, level: 14, charging: false, step: 15 },
            { tag: "10", known: true, level: 10, charging: false, step: 15 },
            { tag: "9", known: true, level: 9, charging: false, step: 10 },
            { tag: "6", known: true, level: 6, charging: false, step: 10 },
            { tag: "5: the low screen instead", known: true, level: 5, charging: false, step: 0 },
            { tag: "charging", known: true, level: 12, charging: true, step: 0 },
            { tag: "unknown", known: false, level: 12, charging: false, step: 0 },
        ]
    }
    function test_warningStep(d) { compare(Power.warningStep(d.known, d.level, d.charging), d.step) }

    function test_warningText() {
        compare(Power.warningText(0), "")
        compare(Power.warningText(20), "Battery < 20%")
        compare(Power.warningText(15), "Battery < 15%")
        compare(Power.warningText(10), "Battery < 10%")
    }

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
}
