import QtQuick
import QtTest
import inkdash

Item {
    id: root
    width: 200; height: 100

    Component { id: policyC; RefreshPolicy {} }
    Component {
        id: hostC
        Item {
            id: host
            width: 200; height: 100
            property int clicks: 0
            property int touches: 0
            CircleButton { onClicked: host.clicks++ }
            PointHandler {
                target: null
                onActiveChanged: if (active) host.touches++
            }
        }
    }

    SignalSpy { id: spy; signalName: "fullRefreshDue" }

    TestCase {
        name: "RefreshPolicy"
        when: windowShown

        function make(props) {
            const p = createTemporaryObject(policyC, root, props || {});
            spy.target = p;
            spy.clear();
            return p;
        }

        function test_coalesces_frames() {
            const p = make();
            p.frame(0);
            p.frame(300);
            p.frame(999);
            compare(p.partials, 1);
            p.frame(1000);
            compare(p.partials, 2);
            p.frame(1500);
            compare(p.partials, 2);
        }

        function test_due_after_30() {
            const p = make();
            for (let i = 0; i < 29; ++i)
                p.frame(i * 2000);
            compare(p.partials, 29);
            verify(!p.due);
            p.frame(29 * 2000);
            compare(p.partials, 30);
            verify(p.due);
        }

        function test_waits_for_idle() {
            const p = make({partialsBeforeFull: 2});
            p.frame(0);
            p.frame(2000);
            verify(p.due);
            p.touched(10000);
            p.tick(new Date(15000));
            compare(spy.count, 0);
            p.tick(new Date(39999));
            compare(spy.count, 0);
            p.tick(new Date(40000));
            compare(spy.count, 1);
            p.tick(new Date(50000));
            compare(spy.count, 1);
            p.reset();
            p.frame(60000);
            p.frame(62000);
            p.tick(new Date(70000));
            compare(spy.count, 2);
        }

        function test_three_am() {
            const p = make();
            p.tick(new Date(2026, 10, 26, 2, 59, 59));
            verify(!p.due);
            p.tick(new Date(2026, 10, 26, 3, 0, 0));
            verify(p.due);
            compare(spy.count, 1);
            p.reset();
            p.tick(new Date(2026, 10, 26, 3, 0, 30));
            verify(!p.due);
            p.tick(new Date(2026, 10, 27, 3, 0, 5));
            verify(p.due);
            compare(spy.count, 2);
        }

        function test_disabled_when_zero() {
            const p = make({partialsBeforeFull: 0});
            for (let i = 0; i < 50; ++i)
                p.frame(i * 2000);
            compare(p.partials, 0);
            verify(!p.due);
            p.tick(new Date(2026, 10, 26, 3, 0, 0));
            verify(p.due);
            compare(spy.count, 1);
        }

        function test_reset() {
            const p = make({partialsBeforeFull: 2});
            p.frame(0);
            p.frame(2000);
            verify(p.due);
            p.reset();
            compare(p.partials, 0);
            verify(!p.due);
            p.frame(4000);
            compare(p.partials, 1);
        }

        // A passive PointHandler beside a button must not swallow its clicks.
        function test_pointHandlerLeavesClicks() {
            const h = createTemporaryObject(hostC, root);
            mouseClick(h, 22, 22);
            compare(h.clicks, 1);
        }
    }
}
