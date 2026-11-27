import QtQuick
import QtTest
import inkdash
import "../qml/Fmt.js" as Fmt

// The dashboard shows the house's wall-clock time (Home Assistant's zone),
// whatever zone the device runs in (the tablet runs on UTC).
TestCase {
    name: "TimeZones"

    // 2026-11-27 21:30 UTC is 13:30 in Los Angeles (PST, UTC-8);
    // 2026-07-01 20:00 UTC is 13:00 there (PDT, UTC-7).
    readonly property double winter: Date.UTC(2026, 10, 27, 21, 30)
    readonly property double summer: Date.UTC(2026, 6, 1, 20, 0)

    function test_offsets() {
        compare(TimeZones.offsetSeconds("America/Los_Angeles", winter), -8 * 3600)
        compare(TimeZones.offsetSeconds("America/Los_Angeles", summer), -7 * 3600)
        compare(TimeZones.offsetSeconds("UTC", winter), 0)
    }

    function test_unknown_or_empty_zone_is_the_devices() {
        const device = -new Date(winter).getTimezoneOffset() * 60
        compare(TimeZones.offsetSeconds("", winter), device)
        compare(TimeZones.offsetSeconds("Not/AZone", winter), device)
    }

    function test_shifted_date_reads_the_house_wall_clock() {
        const t = Fmt.inZone(winter, TimeZones.offsetSeconds("America/Los_Angeles", winter))
        compare(t.getHours(), 13)
        compare(t.getMinutes(), 30)
        compare(t.getDate(), 27)
        const s = Fmt.inZone(summer, TimeZones.offsetSeconds("America/Los_Angeles", summer))
        compare(s.getHours(), 13)
        compare(s.getMonth(), 6)
    }
}
