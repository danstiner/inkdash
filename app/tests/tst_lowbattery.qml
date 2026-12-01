import QtQuick
import QtTest
import inkdash

Item {
    id: root
    width: 800; height: 600

    // 2026-11-29 22:42 UTC, a Sunday
    readonly property real entered: Date.UTC(2026, 10, 29, 22, 42)
    // A house zone nine hours behind UTC, as a fixed shift of the fields.
    readonly property var west: ms => new Date(ms - 9 * 3600000 + new Date(ms).getTimezoneOffset() * 60000)
    Component { id: lowC; LowBattery { anchors.fill: parent } }

    TestCase {
        name: "LowBattery"
        when: windowShown

        function test_since_hidden_until_the_zone_is_known() {
            const low = createTemporaryObject(lowC, root, { sinceMs: root.entered, houseTime: root.west })
            const since = findChild(low, "since")
            verify(!since.visible)
            low.zoneKnown = true
            verify(since.visible)
        }

        function test_since_formats_the_stored_instant_in_the_house_zone() {
            const low = createTemporaryObject(lowC, root, { sinceMs: root.entered, houseTime: root.west, zoneKnown: true })
            compare(findChild(low, "since").text, "Since 1:42\u202fpm Sun 29 Nov")
        }
    }
}
