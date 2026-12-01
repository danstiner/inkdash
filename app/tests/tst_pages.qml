import QtQuick
import QtTest
import inkdash

// Pages: the navigation model behind every full-screen page.
Item {
    id: root
    width: 100; height: 100

    Component { id: policyC; QtObject { property int soon: 0; function refreshSoon() { soon++ } } }
    Component { id: pagesC; Pages {} }

    TestCase {
        name: "Pages"
        when: windowShown

        function init() { failOnWarning(/.?/); }
        function make(props) {
            const policy = createTemporaryObject(policyC, root);
            const p = createTemporaryObject(pagesC, root, Object.assign({ policy: policy }, props || {}));
            verify(p);
            return p;
        }

        function test_open_sets_page_from_and_refreshes() {
            const p = make();
            compare(p.page, "");
            compare(p.from, "dashboard");
            p.open("calendar");
            compare(p.page, "calendar");
            compare(p.from, "dashboard");
            compare(p.policy.soon, 1);
        }
        function test_open_same_page_is_noop() {
            const p = make();
            p.open("calendar");
            p.open("calendar", "contents");
            compare(p.page, "calendar");
            compare(p.from, "dashboard");
            compare(p.policy.soon, 1);
        }
        function test_switch_page_refreshes_once() {
            const p = make();
            p.open("contents");
            p.open("gallery", "contents");
            compare(p.page, "gallery");
            compare(p.from, "contents");
            compare(p.policy.soon, 2);
        }
        function test_close_and_close_twice() {
            const p = make();
            p.close();
            compare(p.policy.soon, 0);
            p.open("touch");
            p.close();
            compare(p.page, "");
            compare(p.policy.soon, 2);
            p.close();
            compare(p.policy.soon, 2);
        }
        function test_idle_closes() {
            const p = make({ idleMs: 400 });
            p.open("calendar");
            tryVerify(() => p.page === "", 2000);
            compare(p.policy.soon, 2);
        }
        function test_touched_restarts_idle() {
            const p = make({ idleMs: 600 });
            p.open("calendar");
            wait(400);
            p.touched();
            wait(400);
            compare(p.page, "calendar");
            compare(p.policy.soon, 1);
            tryVerify(() => p.page === "", 2000);
            compare(p.policy.soon, 2);
        }
        function test_touched_when_closed_is_noop() {
            const p = make({ idleMs: 200 });
            p.touched();
            wait(500);
            compare(p.policy.soon, 0);
        }
        function test_finished_timer_closes_only_new() {
            const p = make({ finishedTimers: ["k|rice"] });
            p.open("calendar");
            compare(p.policy.soon, 1);
            p.finishedTimers = ["k|rice"];
            p.finishedTimers = ["k|rice"].slice();
            compare(p.page, "calendar", "rice was finished before");
            p.finishedTimers = ["k|rice", "k|pasta"];
            compare(p.page, "");
            compare(p.policy.soon, 2);
            // Opened again with pasta finished: stays open until another finishes.
            p.open("calendar");
            p.finishedTimers = ["k|pasta"];
            compare(p.page, "calendar");
            p.finishedTimers = ["k|pasta", "k|tea"];
            compare(p.page, "");
        }
        function test_cooking_closes_without_refresh() {
            const p = make({ idleMs: 300 });
            p.open("contents");
            compare(p.policy.soon, 1);
            p.cooking = true;
            compare(p.page, "");
            compare(p.policy.soon, 1);
            wait(600);
            compare(p.policy.soon, 1, "idle timer stopped");
        }
        function test_open_while_cooking() {
            const p = make({ cooking: true });
            p.open("gallery");
            compare(p.page, "gallery");
            compare(p.policy.soon, 1);
        }
        function test_cooking_ends_clears_cook_flag() {
            const p = make();
            p.cooking = true;
            p.cookFromContents = true;
            p.cooking = false;
            verify(!p.cookFromContents);
            p.cookFromContents = true;
            p.cooking = true;
            verify(p.cookFromContents, "only the end clears it");
        }
    }
}
