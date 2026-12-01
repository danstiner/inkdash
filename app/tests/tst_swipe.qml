import QtQuick
import QtTest
import inkdash
import "../qml/Swipe.js" as Swipe
import "touch.js" as Touch

TestCase {
    id: tc
    name: "SwipeLayer"
    width: 1872
    height: 1404
    visible: true
    when: windowShown

    property int clicks: 0
    property int cancels: 0
    property int holds: 0

    Item {
        id: root
        anchors.fill: parent

        MouseArea {
            anchors.fill: parent
            pressAndHoldInterval: 800
            onClicked: tc.clicks++
            onCanceled: tc.cancels++
            onPressAndHold: tc.holds++
        }
        SwipeLayer {
            id: layer
            anchors.fill: parent
        }
    }

    Item {
        id: turned
        width: 1872
        height: 1404
        x: (tc.width - width) / 2
        y: (tc.height - height) / 2
        visible: false
        SwipeLayer {
            id: turnedLayer
            anchors.fill: parent
        }
    }

    SignalSpy { id: spy; target: layer; signalName: "swiped" }
    SignalSpy { id: turnedSpy; target: turnedLayer; signalName: "swiped" }

    function init() {
        clicks = 0; cancels = 0; holds = 0;
        spy.clear();
        turnedSpy.clear();
        wait(500);
    }

    function test_kind_data() {
        return [
            { tag: "up", dx: 0, dy: -141, want: "up" },
            { tag: "up at min", dx: 0, dy: -140, want: "" },
            { tag: "down", dx: 0, dy: 141, want: "down" },
            { tag: "right", dx: 141, dy: 0, want: "right" },
            { tag: "left", dx: -141, dy: 0, want: "left" },
            { tag: "up 2:1", dx: 70, dy: -141, want: "up" },
            { tag: "up past 2:1", dx: 71, dy: -141, want: "" },
            { tag: "right 2:1", dx: 141, dy: 70, want: "right" },
            { tag: "right past 2:1", dx: 141, dy: 71, want: "" },
            { tag: "zero", dx: 0, dy: 0, want: "" },
        ];
    }
    function test_kind(d) { compare(Swipe.kind(d.dx, d.dy, 140), d.want); }

    function test_tap_passes() {
        Touch.tap(tc, root, 900, 700);
        compare(clicks, 1);
        compare(spy.count, 0);
    }
    function test_long_press_passes() {
        Touch.hold(tc, root, 900, 700, 900);
        compare(holds, 1);
        compare(spy.count, 0);
    }
    function test_short_move_is_tap() {
        Touch.swipe(tc, root, 900, 700, 900, 561);
        compare(clicks, 1);
        compare(spy.count, 0);
    }
    function test_swipe_up() {
        Touch.swipe(tc, root, 900, 1000, 900, 600);
        compare(spy.count, 1);
        const a = spy.signalArguments[0];
        compare(a[0], "up");
        compare(a[1], 900);
        compare(a[2], 1000);
        compare(clicks, 0);
    }
    function test_swipe_each_direction_data() {
        return [
            { tag: "down", x1: 900, y1: 1100, want: "down" },
            { tag: "left", x1: 500, y1: 700, want: "left" },
            { tag: "right", x1: 1300, y1: 700, want: "right" },
        ];
    }
    function test_swipe_each_direction(d) {
        Touch.swipe(tc, root, 900, 700, d.x1, d.y1);
        compare(spy.count, 1);
        compare(spy.signalArguments[0][0], d.want);
        compare(clicks, 0);
    }
    function test_diagonal_is_nothing() {
        Touch.swipe(tc, root, 900, 700, 1100, 450);
        compare(spy.count, 0);
        compare(clicks, 0);
    }
    function test_mouse_click_passes() {
        mouseClick(root, 900, 700);
        compare(clicks, 1);
    }
    function test_rotated_parent_data() {
        return [{ tag: "90", rot: 90 }, { tag: "270", rot: 270 }];
    }
    function test_rotated_parent(d) {
        turned.visible = true;
        turned.rotation = d.rot;
        const a = turnedLayer.mapToItem(tc, 900, 1000);
        const b = turnedLayer.mapToItem(tc, 900, 600);
        Touch.swipe(tc, tc, a.x, a.y, b.x, b.y);
        turned.visible = false;
        compare(turnedSpy.count, 1);
        compare(turnedSpy.signalArguments[0][0], "up");
        verify(Math.abs(turnedSpy.signalArguments[0][1] - 900) <= 1);
        verify(Math.abs(turnedSpy.signalArguments[0][2] - 1000) <= 1);
    }
}
