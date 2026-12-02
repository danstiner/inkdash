import QtQuick
import QtTest
import inkdash

Item {
    id: root
    width: 200; height: 100

    Component { id: policyC; RefreshPolicy {} }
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

        function test_counting_off_by_default() {
            const p = make();
            for (let i = 0; i < 50; ++i)
                p.frame(i * 2000);
            compare(p.partials, 0);
            verify(!p.due);
        }

        function test_coalesces_frames() {
            const p = make({partialsBeforeFull: 30});
            p.frame(0);
            p.frame(300);
            p.frame(999);
            compare(p.partials, 1);
            p.frame(1000);
            compare(p.partials, 2);
            p.frame(1500);
            compare(p.partials, 2);
        }

        function test_due_after_n() {
            const p = make({partialsBeforeFull: 30});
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
            p.tick(15000);
            compare(spy.count, 0);
            p.tick(39999);
            compare(spy.count, 0);
            p.tick(40000);
            compare(spy.count, 1);
            p.tick(50000);
            compare(spy.count, 1);
            p.reset();
            p.frame(60000);
            p.frame(62000);
            p.tick(70000);
            compare(spy.count, 2);
        }

        function test_midnight() {
            const p = make();
            const mid = 1800000000000;          // any instant: the house's day is passed in
            p.tick(mid - 1000, "2026-11-26");   // the first tick only learns the day
            verify(!p.due);
            p.tick(mid, "2026-11-27");
            verify(p.due);
            compare(spy.count, 0);              // waits for the add-on's midnight update
            p.tick(mid + 9999, "2026-11-27");
            compare(spy.count, 0);
            p.tick(mid + 10000, "2026-11-27");
            compare(spy.count, 1);
            p.reset();
            p.tick(mid + 60000, "2026-11-27");
            verify(!p.due);
            p.tick(mid + 86400000, "2026-11-28");
            verify(p.due);
        }

        function test_no_refresh_at_start() {
            const p = make();
            p.tick(1800000000000, "2026-11-27");
            p.tick(1800000030000, "2026-11-27");
            verify(!p.due);
            compare(spy.count, 0);
        }

        function test_midnight_waits_for_idle() {
            const p = make();
            const mid = 1800000000000;
            p.tick(mid - 1000, "2026-11-26");
            p.touched(mid + 5000);
            p.tick(mid + 10000, "2026-11-27");
            p.tick(mid + 34999, "2026-11-27");
            compare(spy.count, 0);
            p.tick(mid + 35000, "2026-11-27");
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

        function test_reset_cancels_refresh_soon() {
            const p = make();
            p.refreshSoon();
            p.reset();
            wait(2300);
            compare(spy.count, 0);
            p.refreshSoon();
            tryCompare(spy, "count", 1, 3000);
        }
    }
}
