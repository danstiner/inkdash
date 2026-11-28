import QtQuick
import QtTest
import inkdash
import "../qml/Fmt.js" as Fmt

Item {
    id: root
    width: 1872; height: 1404

    // 14:47:30 on a Thursday in Los Angeles, as the house clock shows it.
    readonly property double t0: Date.UTC(2026, 10, 26, 22, 47, 30)
    function la(ms) { return Fmt.inZone(ms, TimeZones.offsetSeconds("America/Los_Angeles", ms)); }
    function iso(ms, off) { return new Date(ms).toISOString().replace(".000Z", "Z"); }
    function timer(id, status, name, finishMs, remaining) {
        return { entity: "timer_list.k", id: id, name: name, status: status,
                 finishesAt: finishMs === null ? null : iso(finishMs), remaining: remaining === undefined ? null : remaining };
    }

    Component {
        id: fakeC
        QtObject {
            property bool live: true
            property var sent: []
            property int nextId: 1
            property bool refuse: false
            signal actionResult(int id, bool ok, string error)
            function send(a) {
                if (refuse) return -1;
                const id = nextId++;
                sent = sent.concat([{ id: id, a: a }]);
                return id;
            }
        }
    }
    Component {
        id: panelC
        ActivityPanel {
            width: 549; height: 760
            houseTime: ms => root.la(ms)
            now: root.la(root.t0)
            confirmTimeoutMs: 300
        }
    }
    Component {
        id: dashC
        Dashboard {
            d: ({ cards: [] })
            now: root.la(root.t0); art: undefined; artBase: ""
            houseTime: ms => root.la(ms)
        }
    }
    Component { id: policyC; RefreshPolicy {} }
    SignalSpy { id: failedSpy; signalName: "failed" }
    SignalSpy { id: dueSpy; signalName: "fullRefreshDue" }

    function find(it, name) {
        if (it.objectName === name) return it;
        for (const c of it.children) {
            const f = find(c, name);
            if (f) return f;
        }
        return null;
    }
    function texts(r) {
        const out = [];
        (function walk(it) {
            if (it.text !== undefined && it.visible && it.text !== "") out.push(it.text);
            for (const c of it.children) walk(c);
        })(r);
        return out;
    }
    function count(r, name) {
        let n = 0;
        (function walk(it) {
            if (it.objectName === name && it.visible) n++;
            for (const c of it.children) walk(c);
        })(r);
        return n;
    }

    TestCase {
        name: "Activity"
        when: windowShown

        function tapOn(item) { mouseClick(item, item.width / 2, item.height / 2); }

        function test_no_activity_shows_the_artwork() {
            const dash = createTemporaryObject(dashC, root)
            verify(find(dash, "art").visible)
            verify(!find(dash, "activity").visible)
            dash.d = ({ cards: [], activity: { timers: [timer("a", "active", "Pasta", root.t0 + 11 * 60000)] } })
            verify(!find(dash, "art").visible)
            verify(find(dash, "activity").visible)
            dash.d = ({ cards: [], activity: { timers: [] } })
            verify(find(dash, "art").visible)
        }

        function test_running_timer_counts_down_on_the_minute() {
            const p = createTemporaryObject(panelC, root, {
                activity: { timers: [timer("a", "active", "Pasta", root.t0 + 11 * 60000 + 30000)] } })
            verify(texts(p).indexOf("12") >= 0 || texts(p).join("|").indexOf("12") >= 0, texts(p).join("|"))
            compare(p.shownTimers[0].minutes, 12)
            p.now = root.la(root.t0 + 60000)
            compare(p.shownTimers[0].minutes, 11)
            p.now = root.la(root.t0 + 11 * 60000 + 29000)
            compare(p.shownTimers[0].minutes, 1)        // the last minute reads 1 min
        }

        function test_finish_time_in_house_time() {
            // 18:42 in Los Angeles, UTC-8, is 02:42 UTC the next day.
            const p = createTemporaryObject(panelC, root, {
                activity: { timers: [{ entity: "timer_list.k", id: "a", name: "Pasta", status: "active",
                                       finishesAt: "2026-11-27T02:42:00Z", remaining: null }] } })
            compare(p.shownTimers[0].doneText, "done 6:42")
            verify(texts(p).indexOf("done 6:42") >= 0, texts(p).join("|"))
        }

        function test_paused_shows_remaining() {
            const p = createTemporaryObject(panelC, root, {
                activity: { timers: [timer("a", "paused", "Tea", null, 290)] } })
            compare(p.shownTimers[0].minutes, 5)
            verify(texts(p).indexOf("paused") >= 0, texts(p).join("|"))
        }

        function test_finished_is_inverted_and_tap_dismisses() {
            const fake = createTemporaryObject(fakeC, root)
            const p = createTemporaryObject(panelC, root, { actions: fake,
                activity: { timers: [timer("a", "finished", "Pasta", root.t0 - 60000)] } })
            const blk = find(p, "finished0")
            verify(blk && blk.visible)
            compare(blk.fill, "#000000")
            tapOn(blk)
            compare(fake.sent.length, 1)
            compare(fake.sent[0].a, { action: "timer.dismiss", entity: "timer_list.k", timer: "a" })
            verify(!find(p, "finished0"))
            verify(!p.active)
        }

        function test_dismiss_failure_restores_it() {
            const fake = createTemporaryObject(fakeC, root)
            const p = createTemporaryObject(panelC, root, { actions: fake,
                activity: { timers: [timer("a", "finished", "Pasta", root.t0 - 60000)] } })
            failedSpy.target = p; failedSpy.clear()
            tapOn(find(p, "finished0"))
            verify(!find(p, "finished0"))
            fake.actionResult(fake.sent[0].id, false, "nope")
            verify(find(p, "finished0"))
            compare(failedSpy.count, 1)
            compare(failedSpy.signalArguments[0][0], "Couldn't reach Pasta")
        }

        function test_dismiss_restored_when_unconfirmed() {
            const fake = createTemporaryObject(fakeC, root)
            const p = createTemporaryObject(panelC, root, { actions: fake,
                activity: { timers: [timer("a", "finished", "Pasta", root.t0 - 60000)] } })
            failedSpy.target = p; failedSpy.clear()
            tapOn(find(p, "finished0"))
            tryVerify(() => find(p, "finished0") !== null, 1000)
            compare(failedSpy.count, 1)
        }

        function test_refused_send_restores_at_once() {
            const fake = createTemporaryObject(fakeC, root, { refuse: true })
            const p = createTemporaryObject(panelC, root, { actions: fake,
                activity: { timers: [timer("a", "finished", "Pasta", root.t0 - 60000)] } })
            failedSpy.target = p; failedSpy.clear()
            tapOn(find(p, "finished0"))
            verify(find(p, "finished0"))
            compare(failedSpy.count, 1)
        }

        function test_add_minute_and_cancel() {
            const fake = createTemporaryObject(fakeC, root)
            const p = createTemporaryObject(panelC, root, { actions: fake,
                activity: { timers: [{ entity: "timer_list.k", id: "a", name: "Pasta", status: "active",
                                       finishesAt: "2026-11-27T02:42:00Z", remaining: null }] } })
            tapOn(find(p, "add"))
            compare(fake.sent[0].a, { action: "timer.add", entity: "timer_list.k", timer: "a" })
            compare(p.shownTimers[0].doneText, "done 6:43")
            // the add-on confirms with the new finish time
            p.activity = { timers: [{ entity: "timer_list.k", id: "a", name: "Pasta", status: "active",
                                      finishesAt: "2026-11-27T02:43:00Z", remaining: null }] }
            compare(p.shownTimers[0].doneText, "done 6:43")
            tapOn(find(p, "cancel"))
            compare(fake.sent[1].a, { action: "timer.cancel", entity: "timer_list.k", timer: "a" })
            verify(!p.active)
        }

        function test_tap_ignored_when_actions_are_not_live() {
            const fake = createTemporaryObject(fakeC, root, { live: false })
            const p = createTemporaryObject(panelC, root, { actions: fake,
                activity: { timers: [timer("a", "finished", "Pasta", root.t0 - 60000)] } })
            tapOn(find(p, "finished0"))
            verify(find(p, "finished0"))
            compare(fake.sent.length, 0)
        }

        function test_long_countdown_drops_to_h2() {
            const p = createTemporaryObject(panelC, root, {
                activity: { timers: [timer("a", "active", "Roast", root.t0 + 240 * 60000)] } })
            compare(p.shownTimers[0].minutes, 240)
            verify(find(p, "large"))
        }

        function test_taps_elsewhere_do_nothing() {
            const fake = createTemporaryObject(fakeC, root)
            const p = createTemporaryObject(panelC, root, { actions: fake,
                activity: { timers: [timer("a", "active", "Pasta", root.t0 + 600000)] } })
            mouseClick(p, p.width / 2, p.height - 10)
            mouseClick(p, 20, 20)
            compare(fake.sent.length, 0)
        }

        function test_overflow_rules() {
            const run = [timer("r1", "active", "Laundry", root.t0 + 40 * 60000), timer("r2", "active", "Tea", root.t0 + 50 * 60000)]
            const p = createTemporaryObject(panelC, root, {
                activity: { timers: [timer("f", "finished", "Pasta", root.t0 - 60000)].concat(run) } })
            compare(count(p, "finished0"), 1)
            compare(count(p, "row"), 2)
            compare(count(p, "add"), 0)
            compare(count(p, "cancel"), 0)
            p.activity = { timers: [timer("f1", "finished", "A", root.t0 - 1), timer("f2", "finished", "B", root.t0 - 2),
                                    timer("f3", "finished", "C", root.t0 - 3)] }
            compare(count(p, "line"), 2)
            compare(count(p, "finished0"), 0)
            verify(texts(p).indexOf("+1 more done") >= 0, texts(p).join("|"))
        }

        function test_soonest_running_is_large_with_buttons() {
            const p = createTemporaryObject(panelC, root, {
                activity: { timers: [timer("r1", "active", "Laundry", root.t0 + 40 * 60000), timer("r2", "active", "Tea", root.t0 + 50 * 60000)] } })
            compare(count(p, "large"), 1)
            compare(count(p, "row"), 1)
            compare(count(p, "add"), 1)
            compare(count(p, "cancel"), 1)
        }

        function test_what_does_not_fit_is_counted() {
            const ts = []
            for (let i = 0; i < 12; i++) ts.push(timer("r" + i, "active", "T" + i, root.t0 + (10 + i) * 60000))
            const p = createTemporaryObject(panelC, root, { activity: { timers: ts } })
            const shown = count(p, "large") + count(p, "row")
            verify(shown < 12)
            verify(texts(p).indexOf("+" + (12 - shown) + " more") >= 0, texts(p).join("|"))
        }

        function test_refresh_soon_after_the_inverted_block_clears() {
            const policy = createTemporaryObject(policyC, root)
            const fake = createTemporaryObject(fakeC, root)
            const p = createTemporaryObject(panelC, root, { actions: fake, policy: policy,
                activity: { timers: [timer("a", "finished", "Pasta", root.t0 - 60000)] } })
            dueSpy.target = policy; dueSpy.clear()
            tapOn(find(p, "finished0"))
            compare(dueSpy.count, 0)
            dueSpy.wait(2600)
            compare(dueSpy.count, 1)
        }
    }
}
