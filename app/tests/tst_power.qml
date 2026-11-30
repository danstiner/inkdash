import QtQuick
import QtTest
import "../qml/Power.js" as Power

TestCase {
    name: "Power"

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
