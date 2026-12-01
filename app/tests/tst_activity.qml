import QtQuick
import QtTest
import inkdash
import "../qml/Fmt.js" as Fmt

Item {
    id: root
    width: 1872; height: 1404

    // 14:47:30 on a Thursday in Los Angeles, as the house clock shows it.
    readonly property double t0: Date.UTC(2026, 10, 26, 22, 47, 30)
    // Column 3 on the dashboard, as Dashboard lays it out: from the summary's line box top
    // (the weather's bottom + headerGap) to the cards' gap. 801 screen px (≈ 342.3).
    readonly property real panelHeight: (Theme.canvasHeight - Theme.pad - Theme.px(95) - Theme.cardsGap)
        - (Theme.pad + 3 * Theme.text[1] + 2 * Theme.px(2) + Theme.headerGap)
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
            function resolve(path) { return "http://stub/" + path; }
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
            width: Theme.px(234.7); height: root.panelHeight
            houseTime: ms => root.la(ms)
            now: root.la(root.t0)
            confirmTimeoutMs: 300
            clock: () => root.t0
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
    Component {
        id: artC
        Artwork {
            width: Theme.px(234.7); height: root.panelHeight
            base: "http://stub/"
            art: ({ id: "a", title: "Wheat Field with Cypresses", artist: "Vincent van Gogh", date: "1889" })
        }
    }
    Component { id: timerRowC; TimerRow { width: Theme.px(234.7) } }
    Component { id: mediaRowC; MediaRow { width: Theme.px(234.7) } }
    // The hero at the panel's size, 549 x 801 screen px. It counts coverFailed itself:
    // a cover without a provider fails while the hero is still being created.
    Component {
        id: heroC
        MediaHero {
            width: Theme.px(234.7); height: root.panelHeight
            property int coverFailures: 0
            onCoverFailed: coverFailures++
        }
    }
    Component { id: boxC; Rectangle { color: "white" } }
    SignalSpy { id: actionSpy; signalName: "action" }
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
        function player(n, title, extra) {
            return Object.assign({ entity: "media_player." + n, player: n.toUpperCase(), title: title, artist: "Artist " + n,
                state: "playing", cover: null, canPrevious: true, canNext: true }, extra || {})
        }
        function mk(fake, timers, media, props) {
            return createTemporaryObject(panelC, root, Object.assign({}, props || {}, { actions: fake,
                activity: { timers: timers, media: media || [] } }))
        }
        // The rows with this objectName, top to bottom.
        function rows(p, name) {
            const out = [];
            (function walk(it) {
                if (it.objectName === name) out.push(it);
                for (const c of it.children) walk(c);
            })(p);
            return out.sort((a, b) => a.mapToItem(p, 0, 0).y - b.mapToItem(p, 0, 0).y);
        }
        function active(name, min, extra) { return timer(name, "active", name, root.t0 + min * 60000, undefined); }
        function titles(p) { return rows(p, "timerRow").map(r => find(r, "timerTitle").text); }

        // Every visible IconButton under r.
        function iconButtons(r) {
            const out = [];
            (function walk(it) {
                if (it.iconName !== undefined && it.visible) out.push(it);
                for (const c of it.children) walk(c);
            })(r);
            return out;
        }
        function test_controls_are_grey() {
            const p = mk(null, [active("A", 5), timer("b", "paused", "Tea", null, 300), timer("f", "finished", "Rice", root.t0 - 60000)]);
            const q = mk(null, [], [player("a", "T")]);
            const rs = rows(p, "timerRow"), ms = rows(q, "mediaRow");
            compare(rs.length, 3);
            compare(ms.length, 1);
            const finished = rs.filter(r => r.finished);
            compare(finished.length, 1);
            compare(find(finished[0], "cancelButton").iconName, "x-white");
            for (const r of rs.concat(ms))
                for (const b of iconButtons(r))
                    if (b !== find(finished[0], "cancelButton"))
                        verify(b.iconName.endsWith("-grey"), b.objectName + " is " + b.iconName);
        }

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

        function test_two_timers_and_a_player_fit() {
            const p = mk(null, [active("A", 5), active("B", 9)], [player("a", "T")])
            compare(count(p, "timerRow"), 2)
            compare(count(p, "mediaRow"), 1)
            compare(count(p, "moreLine"), 0)
            const r = rows(p, "timerRow"), m = rows(p, "mediaRow")[0]
            compare(r[0].mapToItem(p, 0, 0).y, 0)
            compare(r[1].mapToItem(p, 0, 0).y, Theme.px(92) + Theme.px(16))
            compare(m.mapToItem(p, 0, 0).y, 2 * Theme.px(92) + 2 * Theme.px(16))
        }

        function test_three_timers_fit() {
            const p = mk(null, [active("A", 5), active("B", 9), active("C", 12)])
            compare(count(p, "timerRow"), 3)
            compare(count(p, "moreLine"), 0)
        }

        function test_timer_and_two_players_fit() {
            const p = mk(null, [active("A", 5)], [player("a", "T"), player("b", "U")])
            compare(count(p, "timerRow"), 1)
            compare(count(p, "mediaRow"), 2)
            compare(count(p, "moreLine"), 0)
            const last = rows(p, "mediaRow")[1]
            compare(last.mapToItem(p, 0, 0).y, Theme.px(92) + Theme.px(108) + 2 * Theme.px(16))
            verify(last.mapToItem(p, 0, 0).y + Theme.px(108) <= p.height)
        }

        function test_three_players_overflow() {
            const p = mk(null, [], [player("a", "T"), player("b", "U"), player("c", "V")])
            compare(count(p, "mediaRow"), 2)
            compare(find(p, "moreLine").text, "+1 more")
            const more = find(p, "moreLine").mapToItem(p, 0, 0).y
            const last = rows(p, "mediaRow")[1].mapToItem(p, 0, 0).y + Theme.px(108)
            compare(more, last + Theme.px(12))
            verify(more + find(p, "moreLine").height <= p.height)
        }

        function test_four_timers_show_three_and_more() {
            const p = mk(null, [active("A", 5), active("B", 9), active("C", 12), active("D", 15)])
            compare(count(p, "timerRow"), 3)
            compare(find(p, "moreLine").text, "+1 more")
            const more = find(p, "moreLine")
            const y = more.mapToItem(p, 0, 0).y
            compare(y, 3 * Theme.px(92) + 2 * Theme.px(16) + Theme.px(12))
            verify(y + more.height <= p.height)
        }

        function test_order_is_the_add_ons() {
            const p = mk(null, [timer("b", "finished", "Rice", root.t0 - 60000), active("Pasta", 5)])
            compare(titles(p), ["RICE TIMER", "PASTA TIMER"])
        }

        function test_finished_row_extends_half_the_gap() {
            let p = mk(null, [timer("f", "finished", "Rice", root.t0 - 60000), active("A", 5)])
            let r = rows(p, "timerRow")
            compare(r[0].extTop, 0)
            compare(r[0].extBottom, Theme.px(8))
            compare(r[1].extTop, 0)
            p = mk(null, [active("A", 5), timer("f", "finished", "Rice", root.t0 - 60000)])
            r = rows(p, "timerRow")
            compare(r[1].extTop, Theme.px(8))
            compare(r[1].extBottom, 0)
            // the "+k more" line follows the last row shown
            p = mk(null, [active("A", 5), active("B", 7), timer("f", "finished", "Rice", root.t0 - 60000), active("D", 12)])
            r = rows(p, "timerRow")
            compare(r.length, 3)
            compare(r[2].extTop, Theme.px(8))
            compare(r[2].extBottom, Theme.px(8))
        }

        function test_running_timer_counts_down_on_the_minute() {
            const p = mk(null, [timer("a", "active", "Pasta", root.t0 + 11 * 60000 + 30000)])
            compare(find(p, "timerNumber").text, "12")
            p.now = root.la(root.t0 + 60000)
            compare(find(p, "timerNumber").text, "11")
            p.now = root.la(root.t0 + 11 * 60000 + 29000)
            compare(find(p, "timerNumber").text, "1")        // the last minute reads 1 min
        }

        function test_finished_reads_zero_and_last_seconds_read_one() {
            let p = mk(null, [timer("a", "finished", "Pasta", root.t0 - 60000)])
            compare(find(p, "timerNumber").text, "0")
            compare(find(p, "timerUnit").text, "min")
            p = mk(null, [timer("a", "active", "Pasta", root.t0 + 5000)])
            compare(find(p, "timerNumber").text, "1")
        }

        function test_timer_pushed_mid_minute_counts_from_its_arrival() {
            const p = mk(null, [])
            p.clock = () => root.t0 + 30000                // the tick was 30 s ago
            p.activity = { timers: [timer("a", "active", "Pasta", root.t0 + 30000 + 10 * 60000)] }
            compare(find(p, "timerNumber").text, "10")
            p.now = root.la(root.t0 + 60000)               // the next tick counts normally
            compare(find(p, "timerNumber").text, "10")     // 9.5 min left
            p.now = root.la(root.t0 + 120000)
            compare(find(p, "timerNumber").text, "9")
        }

        function test_resume_then_confirm_keeps_the_number() {
            const fake = createTemporaryObject(fakeC, root)
            const p = mk(fake, [timer("a", "paused", "Tea", null, 300)])
            p.clock = () => root.t0 + 30000
            tapOn(find(p, "pauseButton"))
            compare(find(p, "timerNumber").text, "5")
            p.clock = () => root.t0 + 31000
            p.activity = { timers: [timer("a", "active", "Tea", root.t0 + 31000 + 300000)] }
            compare(find(p, "timerNumber").text, "5")
            compare(find(p, "pauseButton").iconName, "pause-grey")
            p.now = root.la(root.t0 + 120000)
            compare(find(p, "timerNumber").text, "4")      // 3.85 min left
        }

        function test_failure_names_the_timer_in_a_sentence() {
            const fake = createTemporaryObject(fakeC, root)
            const p = mk(fake, [timer("a", "active", "10 min", root.t0 + 600000),
                                timer("b", "active", "Pasta timer", root.t0 + 700000)])
            failedSpy.target = p; failedSpy.clear()
            tapOn(find(rows(p, "timerRow")[0], "pauseButton"))
            fake.actionResult(fake.sent[0].id, false, "x")
            tapOn(find(rows(p, "timerRow")[1], "pauseButton"))
            fake.actionResult(fake.sent[1].id, false, "x")
            compare(failedSpy.signalArguments[0][0], "Couldn't reach 10 min timer")
            compare(failedSpy.signalArguments[1][0], "Couldn't reach Pasta timer")
        }

        function test_a_timer_that_finishes_meanwhile_shows_finished() {
            const fake = createTemporaryObject(fakeC, root)
            const p = mk(fake, [timer("a", "active", "Pasta", root.t0 + 600000)])
            tapOn(find(p, "pauseButton"))                  // pending pause...
            p.activity = { timers: [timer("a", "finished", "Pasta", root.t0 - 1000)] }   // ...it finished first
            verify(find(p, "finishedFill").visible)
            compare(find(p, "timerNumber").text, "0")
            tapOn(find(p, "timerRow"))
            compare(fake.sent[1].a.action, "timer.dismiss")
        }

        function test_refresh_when_black_moves_or_shrinks() {
            const policy = createTemporaryObject(policyC, root)
            const fake = createTemporaryObject(fakeC, root)
            const f = (id, ago) => timer(id, "finished", id, root.t0 - ago)
            const p = mk(fake, [f("a", 3000), f("b", 2000)], [], { policy: policy })
            dueSpy.target = policy; dueSpy.clear()
            p.activity = { timers: [f("b", 2000)] }        // one of two finished goes: the other moves up
            dueSpy.wait(2600)
            compare(dueSpy.count, 1)
            p.activity = { timers: [active("x", 5), f("b", 2000)] }   // black moves down (grows from nothing above)
            dueSpy.clear()
            p.activity = { timers: [f("b", 2000)] }        // the row above goes: it moves up
            dueSpy.wait(2600)
            compare(dueSpy.count, 1)
        }

        function test_pausing_without_a_finish_time_stays_blank() {
            const fake = createTemporaryObject(fakeC, root)
            const p = mk(fake, [timer("a", "active", "Pasta", null)])
            tapOn(find(p, "pauseButton"))
            compare(find(p, "pauseButton").iconName, "play-grey")
            compare(p.shownTimers[0].minutes, null)
        }

        function test_paused_shows_remaining_and_play() {
            const p = mk(null, [timer("a", "paused", "Tea", null, 290)])
            compare(find(p, "timerNumber").text, "5")
            compare(find(p, "pauseButton").iconName, "play-grey")
        }

        function test_null_finish_time_shows_no_nan() {
            const p = mk(null, [timer("a", "active", "Pasta", null), timer("b", "finished", "Rice", null)])
            const all = texts(p).join("|")
            verify(all.indexOf("NaN") < 0 && all.indexOf("undefined") < 0, all)
            compare(titles(p), ["PASTA TIMER", "RICE TIMER"])
        }

        function test_countdown_is_real_time_across_a_dst_change() {
            // 01:45 PDT, a half hour before 01:15 PST: the clocks go back in between.
            const t = Date.UTC(2026, 10, 1, 8, 45, 0)
            const p = mk(null, [], [], { now: root.la(t) })
            p.clock = () => t
            p.activity = { timers: [timer("a", "active", "Pasta", t + 30 * 60000)] }
            compare(find(p, "timerNumber").text, "30")
        }

        function test_pause_is_optimistic_and_settles() {
            const fake = createTemporaryObject(fakeC, root)
            const p = mk(fake, [timer("a", "active", "Pasta", root.t0 + 11 * 60000 + 30000)])
            compare(find(p, "pauseButton").iconName, "pause-grey")
            tapOn(find(p, "pauseButton"))
            compare(fake.sent.length, 1)
            compare(fake.sent[0].a, { action: "timer.pause", entity: "timer_list.k", timer: "a" })
            compare(find(p, "pauseButton").iconName, "play-grey")          // at once
            p.now = root.la(root.t0 + 3 * 60000)
            compare(find(p, "timerNumber").text, "12")                // frozen
            p.activity = { timers: [timer("a", "paused", "Pasta", null, 690)] }       // the add-on confirms
            compare(Object.keys(p.pending).length, 0)
            compare(find(p, "pauseButton").iconName, "play-grey")
            wait(450)                                                  // no revert after the timeout
            compare(find(p, "pauseButton").iconName, "play-grey")
        }

        function test_second_pause_tap_while_pending_is_ignored() {
            const fake = createTemporaryObject(fakeC, root)
            const p = mk(fake, [timer("a", "active", "Pasta", root.t0 + 600000)])
            tapOn(find(p, "pauseButton"))
            tapOn(find(p, "pauseButton"))
            const at = find(p, "timerRow").mapToItem(p, Theme.px(20), Theme.px(60))
            mouseClick(p, at.x, at.y)                                  // elsewhere on the row, too
            compare(fake.sent.length, 1)
        }

        function test_pause_reverts_on_failure_and_timeout() {
            const fake = createTemporaryObject(fakeC, root)
            const p = mk(fake, [timer("a", "active", "Pasta", root.t0 + 600000)])
            failedSpy.target = p; failedSpy.clear()
            tapOn(find(p, "pauseButton"))
            fake.actionResult(fake.sent[0].id, false, "nope")
            compare(find(p, "pauseButton").iconName, "pause-grey")
            compare(find(p, "timerNumber").text, "10")
            compare(failedSpy.count, 1)
            compare(failedSpy.signalArguments[0][0], "Couldn't reach Pasta timer")
            tapOn(find(p, "pauseButton"))                              // live again
            compare(fake.sent.length, 2)
            compare(find(p, "pauseButton").iconName, "play-grey")
            failedSpy.clear(); failedSpy.wait(1000)
            compare(find(p, "pauseButton").iconName, "pause-grey")
            compare(failedSpy.signalArguments[0][0], "Couldn't reach Pasta timer")
        }

        function test_resume_from_paused() {
            const fake = createTemporaryObject(fakeC, root)
            const p = mk(fake, [timer("a", "paused", "Tea", null, 290)])
            tapOn(find(p, "pauseButton"))
            compare(fake.sent[0].a, { action: "timer.resume", entity: "timer_list.k", timer: "a" })
            compare(find(p, "pauseButton").iconName, "pause-grey")
            compare(find(p, "timerNumber").text, "5")
            p.now = root.la(root.t0 + 60000)
            compare(find(p, "timerNumber").text, "4")                  // counts from the minutes it had
        }

        function test_refused_send_restores_at_once() {
            const fake = createTemporaryObject(fakeC, root, { refuse: true })
            const p = mk(fake, [timer("a", "active", "Pasta", root.t0 + 600000)])
            failedSpy.target = p; failedSpy.clear()
            tapOn(find(p, "pauseButton"))
            compare(find(p, "pauseButton").iconName, "pause-grey")
            compare(failedSpy.count, 1)
            tapOn(find(p, "cancelButton"))
            verify(find(p, "timerRow"))
            compare(failedSpy.count, 2)
            tapOn(find(p, "timerRow"))
            compare(failedSpy.count, 3)
        }

        function test_cancel_keeps_the_row_until_confirmed() {
            const fake = createTemporaryObject(fakeC, root)
            const p = mk(fake, [active("A", 5), active("B", 9)])
            const y0 = rows(p, "timerRow")[1].mapToItem(p, 0, 0).y
            tapOn(find(rows(p, "timerRow")[0], "cancelButton"))
            tapOn(find(rows(p, "timerRow")[0], "cancelButton"))
            tapOn(rows(p, "timerRow")[0])                              // inert
            compare(fake.sent.length, 1)
            compare(fake.sent[0].a, { action: "timer.cancel", entity: "timer_list.k", timer: "A" })
            compare(count(p, "timerRow"), 2)
            compare(rows(p, "timerRow")[1].mapToItem(p, 0, 0).y, y0)  // B has not moved up
            p.activity = { timers: [active("B", 9)] }
            compare(count(p, "timerRow"), 1)
            compare(rows(p, "timerRow")[0].mapToItem(p, 0, 0).y, 0)
        }

        function test_failed_cancel_restores_the_buttons() {
            const fake = createTemporaryObject(fakeC, root)
            const p = mk(fake, [active("A", 5)])
            failedSpy.target = p; failedSpy.clear()
            tapOn(find(p, "cancelButton"))
            fake.actionResult(fake.sent[0].id, false, "nope")
            compare(failedSpy.count, 1)
            tapOn(find(p, "cancelButton"))
            compare(fake.sent.length, 2)
        }

        function test_finished_tap_dismisses() {
            const fake = createTemporaryObject(fakeC, root)
            const p = mk(fake, [timer("a", "finished", "Pasta", root.t0 - 60000)])
            tapOn(find(p, "timerRow"))
            compare(fake.sent.length, 1)
            compare(fake.sent[0].a, { action: "timer.dismiss", entity: "timer_list.k", timer: "a" })
            verify(find(p, "timerRow"))                  // keeps its slot until the add-on confirms
            tapOn(find(p, "timerRow"))                   // inert meanwhile
            compare(fake.sent.length, 1)
            p.activity = { timers: [] }                  // confirmed
            verify(!find(p, "timerRow"))
            verify(!p.active)
        }

        function test_dismiss_failure_and_timeout_restore_it() {
            const fake = createTemporaryObject(fakeC, root)
            const p = mk(fake, [timer("a", "finished", "Pasta", root.t0 - 60000)])
            failedSpy.target = p; failedSpy.clear()
            tapOn(find(p, "timerRow"))
            fake.actionResult(fake.sent[0].id, false, "nope")
            tapOn(find(p, "timerRow"))                   // live again after the failure
            compare(fake.sent.length, 2)
            compare(failedSpy.count, 1)
            compare(failedSpy.signalArguments[0][0], "Couldn't reach Pasta timer")
            tryVerify(() => failedSpy.count === 2, 1000) // unconfirmed
            tapOn(find(p, "timerRow"))
            compare(fake.sent.length, 3)
        }

        function test_tap_ignored_when_actions_are_not_live() {
            const fake = createTemporaryObject(fakeC, root, { live: false })
            const p = mk(fake, [timer("a", "finished", "Pasta", root.t0 - 60000)], [player("a", "T")])
            tapOn(find(p, "timerRow"))
            tapOn(find(p, "playPauseButton"))
            verify(find(p, "timerRow"))
            compare(fake.sent.length, 0)
        }

        function test_play_pause_is_optimistic_and_reverts() {
            const fake = createTemporaryObject(fakeC, root)
            const p = mk(fake, [], [player("a", "A")])
            verify(p.shownMedia[0].playing)
            compare(find(p, "playPauseButton").iconName, "pause-grey")
            tapOn(find(p, "playPauseButton"))
            compare(fake.sent[0].a, { action: "media.play_pause", entity: "media_player.a" })
            verify(!p.shownMedia[0].playing)
            compare(find(p, "playPauseButton").iconName, "play-grey")
            failedSpy.target = p; failedSpy.clear()
            fake.actionResult(fake.sent[0].id, false, "x")
            verify(p.shownMedia[0].playing)
            compare(failedSpy.count, 1)
            compare(failedSpy.signalArguments[0][0], "Couldn't reach A")
            // unconfirmed: reverts after the timeout
            tapOn(find(p, "playPauseButton"))
            verify(!p.shownMedia[0].playing)
            failedSpy.clear(); failedSpy.wait(1000)
            verify(p.shownMedia[0].playing)
            // confirmed by the add-on: stays
            tapOn(find(p, "playPauseButton"))
            p.activity = { media: [player("a", "A", { state: "paused" })] }
            verify(!p.shownMedia[0].playing)
            wait(450)
            verify(!p.shownMedia[0].playing)
        }

        function test_second_player_play_pause() {
            const fake = createTemporaryObject(fakeC, root)
            const p = mk(fake, [], [player("a", "First"), player("b", "Second", { state: "paused" })])
            tapOn(find(rows(p, "mediaRow")[1], "playPauseButton"))
            compare(fake.sent.length, 1)
            compare(fake.sent[0].a.entity, "media_player.b")
            verify(p.shownMedia[1].playing)
            verify(p.shownMedia[0].playing)
            failedSpy.target = p; failedSpy.clear()
            fake.actionResult(fake.sent[0].id, false, "x")
            verify(!p.shownMedia[1].playing)
            compare(failedSpy.signalArguments[0][0], "Couldn't reach B")
        }

        function test_skip_sends_and_reports_failure() {
            const fake = createTemporaryObject(fakeC, root)
            const p = mk(fake, [], [player("a", "A")])
            tapOn(find(p, "nextButton"))
            compare(fake.sent[0].a, { action: "media.next", entity: "media_player.a" })
            tapOn(find(p, "previousButton"))
            compare(fake.sent[1].a.action, "media.previous")
            failedSpy.target = p; failedSpy.clear()
            fake.actionResult(fake.sent[1].id, false, "x")
            compare(failedSpy.count, 1)
            verify(p.shownMedia[0].playing)
            fake.refuse = true
            tapOn(find(p, "nextButton"))
            compare(failedSpy.count, 2)
            fake.refuse = false
            fake.live = false
            tapOn(find(p, "playPauseButton"))
            compare(fake.sent.length, 2)
        }

        function test_cover_address() {
            const fake = createTemporaryObject(fakeC, root)
            const p = mk(fake, [], [player("a", "A", { cover: { key: "spotify_dan", rev: "abc" } }), player("b", "B", { cover: null })])
            const r = rows(p, "mediaRow")
            compare(p.shownMedia[0].cover, "http://stub/media/spotify_dan-row.png?v=abc")
            compare(find(r[0], "cover").source.toString(), Theme.artSource("http://stub/media/spotify_dan-row.png?v=abc", "crop"))
            compare(p.shownMedia[1].cover, "")
        }

        function hp(n) { return player("a", "A", { cover: { key: n || "spotify_dan", rev: "r1" }, canVolume: true }); }

        function test_lone_player_with_cover_is_the_hero() {
            const p = mk(null, [], [hp()])
            compare(p.layout.length, 1)
            compare(p.layout[0].kind, "hero")
            compare(p.layout[0].y, 0)
            compare(p.layout[0].h, p.height)
            compare(count(p, "mediaHero"), 1)
            compare(count(p, "mediaRow"), 0)
            compare(find(p, "mediaHero").height, p.height)
        }

        function test_no_hero_when_not_allowed() {
            const p = mk(null, [], [hp()], { allowHero: false })
            compare(p.layout[0].kind, "media")
            compare(count(p, "mediaHero"), 0)
            compare(count(p, "mediaRow"), 1)
        }

        function test_two_players_or_a_timer_are_rows() {
            const two = mk(null, [], [hp(), player("b", "B", { cover: { key: "k2", rev: "r" } })])
            compare(count(two, "mediaHero"), 0)
            compare(count(two, "mediaRow"), 2)
            const t = mk(null, [active("A", 5)], [hp()])
            compare(count(t, "mediaHero"), 0)
            compare(count(t, "timerRow"), 1)
            compare(count(t, "mediaRow"), 1)
        }

        function test_no_cover_is_a_row() {
            const p = mk(null, [], [player("a", "A")])
            compare(count(p, "mediaHero"), 0)
            compare(count(p, "mediaRow"), 1)
        }

        function test_hero_cover_address() {
            const p = mk(createTemporaryObject(fakeC, root), [], [hp()])
            compare(p.shownMedia[0].coverHero, "http://stub/media/spotify_dan-hero.png?v=r1")
            compare(find(p, "heroCover").source.toString(), Theme.artSource("http://stub/media/spotify_dan-hero.png?v=r1", "crop"))
            compare(p.shownMedia[0].canVolume, true)
            compare(mk(null, [], [player("a", "A")]).shownMedia[0].canVolume, false)
        }

        function test_hero_cover_error_falls_back_to_the_row() {
            ignoreWarning(/Failed to get image from provider/)     // the hero cover, then its one retry
            ignoreWarning(/Failed to get image from provider/)
            const p = mk(null, [], [hp("fails")])
            tryVerify(() => p.heroRetried["media/fails-hero.png?v=r1"] === true && p.heroFailed["media/fails-hero.png?v=r1"] === true)
            compare(p.layout[0].kind, "media")
            compare(count(p, "mediaHero"), 0)
            compare(count(p, "mediaRow"), 1)
            // a new cover gets a new try
            p.activity = { media: [hp("fine")] }
            compare(p.layout[0].kind, "hero")
            compare(count(p, "mediaHero"), 1)
        }

        // The row's cover loading clears a failed hero once; a second failure sticks (no loop).
        function test_hero_failure_is_retried_once_after_the_row_loads() {
            ignoreWarning(/Failed to get image from provider/)
            ignoreWarning(/Failed to get image from provider/)
            const p = mk(null, [], [hp("fails")])
            const url = "media/fails-hero.png?v=r1"
            tryVerify(() => p.heroRetried[url] === true)             // cleared by the row's load, hero tried again
            tryVerify(() => p.heroFailed[url] === true && p.layout[0].kind === "media")   // and failed again
            wait(200)
            compare(p.layout[0].kind, "media")
            compare(count(p, "mediaHero"), 0)
            // the same cover on the next push stays failed
            p.activity = { media: [hp("fails")] }
            compare(p.layout[0].kind, "media")
            wait(100)
            verify(p.heroFailed[url])
            // gone from the listing: forgotten
            p.activity = { media: [] }
            compare(Object.keys(p.heroFailed).length, 0)
            compare(Object.keys(p.heroRetried).length, 0)
        }

        function test_a_push_keeps_the_hero_and_a_new_cover_swaps_in_place() {
            const p = mk(null, [], [hp()])
            const h = find(p, "mediaHero")
            const cover = find(h, "heroCover")
            tryCompare(cover, "status", Image.Ready)
            compare(find(h, "heroPrevious").visible, false)
            p.activity = { media: [Object.assign(hp(), { title: "Blue in Green" })] }       // same cover
            verify(find(p, "mediaHero") === h)
            compare(find(h, "heroTitle").text, "Blue in Green")
            p.activity = { media: [hp("another")] }                                         // new cover
            verify(find(p, "mediaHero") === h)
            // never blank: the new cover, or the old one up until it is ready
            verify(find(h, "heroCover").visible || find(h, "heroPrevious").visible)
            tryCompare(find(h, "heroCover"), "visible", true)
            compare(find(h, "heroPrevious").visible, false)
        }

        function test_a_track_without_a_cover_is_a_row_and_back() {
            const policy = createTemporaryObject(policyC, root)
            const p = mk(null, [], [hp()], { policy: policy })
            dueSpy.target = policy; dueSpy.clear()
            p.activity = { media: [player("a", "A")] }
            compare(p.layout[0].kind, "media")
            compare(count(p, "mediaHero"), 0)
            compare(count(p, "mediaRow"), 1)
            dueSpy.wait(2600)
            compare(dueSpy.count, 1)
            p.activity = { media: [hp()] }
            compare(p.layout[0].kind, "hero")
            compare(count(p, "mediaHero"), 1)
            compare(count(p, "mediaRow"), 0)
        }

        function test_timer_turns_the_hero_into_a_row_and_back() {
            const p = mk(null, [], [hp()])
            compare(count(p, "mediaHero"), 1)
            p.activity = { timers: [active("A", 5)], media: [hp()] }
            compare(count(p, "mediaHero"), 0)
            const r = [].concat(rows(p, "timerRow"), rows(p, "mediaRow"))
            compare(r.length, 2)
            verify(rows(p, "timerRow")[0].mapToItem(p, 0, 0).y < rows(p, "mediaRow")[0].mapToItem(p, 0, 0).y)
            p.activity = { timers: [], media: [hp()] }
            compare(count(p, "mediaHero"), 1)
            compare(count(p, "mediaRow"), 0)
        }

        function test_refresh_when_the_hero_goes() {
            const policy = createTemporaryObject(policyC, root)
            const p = mk(null, [], [hp()], { policy: policy })
            dueSpy.target = policy; dueSpy.clear()
            p.activity = { media: [hp(), player("b", "B")] }          // to rows
            dueSpy.wait(2600)
            compare(dueSpy.count, 1)
            p.activity = { media: [hp()] }                             // rows to hero: nothing
            dueSpy.clear(); wait(2600)
            compare(dueSpy.count, 0)
            p.activity = { media: [] }                                 // hero to nothing
            dueSpy.wait(2600)
            compare(dueSpy.count, 1)
        }

        function test_volume_taps_send_each_time_and_report_failure() {
            const fake = createTemporaryObject(fakeC, root)
            const p = mk(fake, [], [hp()])
            tapOn(find(p, "volumeUpButton"))
            tapOn(find(p, "volumeUpButton"))
            tapOn(find(p, "volumeDownButton"))
            compare(fake.sent.length, 3)
            compare(fake.sent[0].a, { action: "media.volume_up", entity: "media_player.a" })
            compare(fake.sent[1].a, { action: "media.volume_up", entity: "media_player.a" })
            compare(fake.sent[2].a, { action: "media.volume_down", entity: "media_player.a" })
            verify(p.shownMedia[0].playing)
            failedSpy.target = p; failedSpy.clear()
            fake.actionResult(fake.sent[2].id, false, "x")
            compare(failedSpy.count, 1)
            compare(failedSpy.signalArguments[0][0], "Couldn't reach A")
            fake.actionResult(fake.sent[0].id, true, "")
            compare(failedSpy.count, 1)
            fake.refuse = true
            tapOn(find(p, "volumeUpButton"))
            compare(failedSpy.count, 2)
        }

        function test_hero_play_pause_and_skips_work_in_the_panel() {
            const fake = createTemporaryObject(fakeC, root)
            const p = mk(fake, [], [hp()])
            tapOn(find(p, "playPauseButton"))
            compare(fake.sent[0].a.action, "media.play_pause")
            verify(!p.shownMedia[0].playing)
            compare(find(p, "playPauseButton").iconName, "play-grey")
            tapOn(find(p, "nextButton"))
            compare(fake.sent[1].a.action, "media.next")
        }

        // The artwork's caption: the title's capitals start 12 px under the image.
        function checkCaptionGap(title, lines) {
            const a = createTemporaryObject(artC, root, { art: { id: "a", title: title, artist: "Vincent van Gogh", date: "1889" } })
            const box = find(a, "artBox"), t = find(a, "artTitle")
            compare(t.lineCount, lines)
            const cap = Theme.capTop(Theme.text[0], Theme.text[1], Theme.serifCap)
            compare(box.height, a.titleTop + cap - Theme.px(12))
            const capY = t.mapToItem(a, 0, t.baselineOffset).y - Theme.serifCap * t.font.pixelSize
            verify(Math.abs(capY - (box.y + box.height + Theme.px(12))) < 1.5)
            verify(t.y >= box.y + box.height - 0.5)
        }

        function test_artwork_caption_gap() {
            checkCaptionGap("Wheat Field", 1)
        }

        function test_artwork_caption_gap_two_lines() {
            checkCaptionGap("Wheat Field with Cypresses and a Very Long Subtitle Here", 2)
        }

        function test_refresh_soon_after_the_inverted_block_clears() {
            const policy = createTemporaryObject(policyC, root)
            const fake = createTemporaryObject(fakeC, root)
            const p = mk(fake, [timer("a", "finished", "Pasta", root.t0 - 60000)], [], { policy: policy })
            dueSpy.target = policy; dueSpy.clear()
            tapOn(find(p, "timerRow"))
            compare(dueSpy.count, 0)
            p.activity = { timers: [] }                  // the add-on confirms
            dueSpy.wait(2600)
            compare(dueSpy.count, 1)
        }
    }

    // The rows on their own (TimerRow, MediaRow), as the panel stacks them.
    TestCase {
        name: "Rows"
        when: windowShown

        readonly property real inset: Theme.px(4)

        function tapOn(item) { mouseClick(item, item.width / 2, item.height / 2); }
        function timerRow(over, props) {
            const t = Object.assign({ key: "timer_list.k|a", name: "Pasta", status: "active", minutes: 40, removing: false }, over || {});
            const r = createTemporaryObject(timerRowC, root, Object.assign({ t: t }, props || {}));
            verify(r);
            actionSpy.target = r; actionSpy.clear();
            return r;
        }
        function mediaRow(over) {
            const m = Object.assign({ entity: "media_player.a", player: "Kitchen speaker", title: "Kind of Blue", artist: "Miles Davis",
                                      playing: true, canPrevious: true, canNext: true, cover: "" }, over || {});
            const r = createTemporaryObject(mediaRowC, root, { m: m });
            verify(r);
            actionSpy.target = r; actionSpy.clear();
            return r;
        }
        function actions() { return actionSpy.signalArguments.map(a => a[0]); }
        // The row's y of an item's baseline, and of the tops of its capitals or digits.
        function baselineOf(r, it) { return it.mapToItem(r, 0, it.baselineOffset).y; }
        function capTopOf(r, it, cap) { return baselineOf(r, it) - cap * it.font.pixelSize; }

        function test_countdown_words() {
            compare(Fmt.countdown(40), { big: "40" });
            compare(Fmt.countdown(90), { big: "90" });
            compare(Fmt.countdown(1), { big: "1" });
            compare(Fmt.countdown(0), { big: "0" });
            compare(Fmt.countdown(91).parts, ["1", "hr", "31", "min"]);
            compare(Fmt.countdown(91).big, undefined);
            compare(Fmt.countdown(120).parts, ["2", "hr"]);
            compare(Fmt.countdown(599).parts, ["9", "hr", "59", "min"]);
            compare(Fmt.countdown(600).parts, ["10", "hr"]);
            compare(Fmt.countdown(601).parts, ["11", "hr"]);
            compare(Fmt.countdown(645).parts, ["11", "hr"]);
            compare(Fmt.countdown(null), {});
            compare(Fmt.countdown(undefined), {});
        }

        function test_title_base() {
            compare(Fmt.timerTitleBase("Pasta"), "PASTA");
            compare(Fmt.timerTitleBase("Pasta timer"), "PASTA");
            compare(Fmt.timerTitleBase("Pasta Timer "), "PASTA");
            compare(Fmt.timerTitleBase("Timer"), "");
            compare(Fmt.timerTitleBase("timer"), "");
            compare(Fmt.timerTitleBase("10 min"), "10 MIN");
            compare(Fmt.timerTitleBase("Timer for eggs"), "TIMER FOR EGGS");
            compare(Fmt.timerTitleBase(undefined), "");
        }

        function test_timer_title() {
            compare(find(timerRow({ name: "Pasta" }), "timerTitle").text, "PASTA TIMER");
            compare(find(timerRow({ name: "Pasta timer" }), "timerTitle").text, "PASTA TIMER");
            compare(find(timerRow({ name: "Timer" }), "timerTitle").text, "TIMER");
            compare(find(timerRow({ name: "timer" }), "timerTitle").text, "TIMER");
            compare(find(timerRow({ name: "10 min" }), "timerTitle").text, "10 MIN TIMER");

            const r = timerRow({ name: "Bread dough proofing for the long weekend" });
            const title = find(r, "timerTitle");
            verify(title.text.endsWith(" TIMER"), title.text);
            verify(title.text.startsWith("BREAD DOUGH"), title.text);
            verify(title.text.indexOf("…") >= 0, title.text);
            compare(title.x, inset);
            verify(title.x + title.width <= r.width - inset, title.text + " is " + title.width + " wide");
            compare(title.color, Theme.grey);
        }

        function test_big_and_small_forms_keep_the_icons_still() {
            const r = timerRow({ minutes: 91 });
            const pause = find(r, "pauseButton"), cancel = find(r, "cancelButton");
            const hours = find(r, "timerHours"), num = find(r, "timerNumber"), unit = find(r, "timerUnit");
            verify(hours.visible);
            verify(!num.visible);
            verify(!unit.visible);
            compare(texts(r), ["PASTA TIMER", "1", "hr", "31", "min"]);
            const py = pause.y, cy = cancel.y;
            compare(r.height, Theme.px(92));

            r.t = Object.assign({}, r.t, { minutes: 90 });      // the minute tick over the boundary
            verify(!hours.visible);
            verify(num.visible);
            verify(unit.visible);
            compare(texts(r), ["PASTA TIMER", "90", "min"]);
            compare(pause.y, py);
            compare(cancel.y, cy);
            compare(cancel.y, pause.y);
            compare(r.height, Theme.px(92));
        }

        function test_hours_forms() {
            compare(texts(timerRow({ minutes: 120 })), ["PASTA TIMER", "2", "hr"]);
            compare(texts(timerRow({ minutes: 599 })), ["PASTA TIMER", "9", "hr", "59", "min"]);
            compare(texts(timerRow({ minutes: 645 })), ["PASTA TIMER", "11", "hr"]);
        }

        function test_timer_geometry() {
            const r = timerRow({ minutes: 40 });
            const title = find(r, "timerTitle"), num = find(r, "timerNumber"), unit = find(r, "timerUnit");
            const pause = find(r, "pauseButton"), cancel = find(r, "cancelButton");
            compare(num.x, inset);
            compare(num.font.pixelSize, Theme.h1[0]);
            compare(unit.font.pixelSize, Theme.h2[0]);
            // the number's line box starts where the title's ends
            const base = inset + Theme.label[1] + Theme.baselineIn(Theme.h1[0], Theme.h1[1]);
            fuzzyCompare(baselineOf(r, num), base, 0.01);
            // "min" about 10 px after the number, its capitals level with the digits' tops
            compare(unit.x, num.x + num.width + Theme.px(10));
            fuzzyCompare(capTopOf(r, unit, Theme.serifCap), capTopOf(r, num, Theme.timeCap), 0.01);

            // two 54 x 44 tap areas flush right, 24 px icons, the pause glyph's bottom on the baseline
            for (const b of [pause, cancel]) {
                compare(b.width, Theme.px(54));
                compare(b.height, Theme.px(44));
                compare(find(b, "icon").width, Theme.px(24));
                compare(find(b, "icon").height, Theme.px(24));
            }
            compare(pause.x, r.width - Theme.px(108));
            compare(cancel.x + cancel.width, r.width);
            compare(pause.y, Math.round(base - Theme.px(31)));
            compare(pause.iconName, "pause-grey");
            compare(cancel.iconName, "close-grey");

            // the small line: from the inset, its digit tops where the big digits' are
            const top = capTopOf(r, num, Theme.timeCap);
            r.t = Object.assign({}, r.t, { minutes: 91 });
            const hours = find(r, "timerHours");
            compare(hours.x, inset);
            const parts = hours.children.filter(c => c.text !== undefined);
            compare(parts.length, 4);
            for (const p of parts)
                compare(p.font.pixelSize, Theme.h2[0]);
            fuzzyCompare(capTopOf(r, parts[0], Theme.timeCap), top, 0.01);
            fuzzyCompare(baselineOf(r, parts[1]), baselineOf(r, parts[0]), 0.01);
            verify(hours.x + hours.width <= r.width - inset, "hours line is " + hours.width + " wide");
        }

        function test_null_minutes_shows_title_and_icons() {
            const r = timerRow({ minutes: null });
            compare(texts(r), ["PASTA TIMER"]);
            verify(texts(r).join("|").indexOf("NaN") < 0);
            verify(texts(r).join("|").indexOf("undefined") < 0);
            verify(find(r, "pauseButton").visible);
            verify(find(r, "cancelButton").visible);
            compare(r.height, Theme.px(92));
            tapOn(find(r, "cancelButton"));
            compare(actions(), ["timer.cancel"]);
        }

        function test_running_taps() {
            const r = timerRow();
            compare(find(r, "pauseButton").iconName, "pause-grey");
            verify(!find(r, "finishedFill").visible);
            tapOn(find(r, "pauseButton"));
            compare(actions(), ["timer.pause"]);
            tapOn(find(r, "cancelButton"));
            compare(actions(), ["timer.pause", "timer.cancel"]);
            mouseClick(r, Theme.px(20), Theme.px(60));       // on the number
            compare(actions(), ["timer.pause", "timer.cancel", "timer.pause"]);
            mouseClick(r, Theme.px(20), Theme.px(8));        // on the title
            compare(actionSpy.count, 4);
            compare(actions()[3], "timer.pause");
        }

        function test_paused_shows_play_and_taps_resume() {
            const r = timerRow({ status: "paused", minutes: 12 });
            compare(find(r, "pauseButton").iconName, "play-grey");
            compare(texts(r), ["PASTA TIMER", "12", "min"]);     // no "paused" line
            tapOn(find(r, "pauseButton"));
            compare(actions(), ["timer.resume"]);
            mouseClick(r, Theme.px(20), Theme.px(60));
            compare(actions(), ["timer.resume", "timer.resume"]);
            tapOn(find(r, "cancelButton"));
            compare(actions(), ["timer.resume", "timer.resume", "timer.cancel"]);
        }

        function test_finished_row() {
            const r = timerRow({ status: "finished", minutes: 0 }, { extTop: Theme.px(8), extBottom: Theme.px(8) });
            const fill = find(r, "finishedFill");
            verify(fill.visible);
            compare(fill.color, Theme.ink);
            compare(fill.x, 0);
            compare(fill.width, r.width);
            compare(fill.y, -Theme.px(8));
            compare(fill.height, r.height + 2 * Theme.px(8));
            compare(r.height, Theme.px(92));
            compare(texts(r), ["PASTA TIMER", "0", "min"]);
            compare(find(r, "timerTitle").color, Theme.paper);
            compare(find(r, "timerNumber").color, Theme.paper);
            compare(find(r, "timerUnit").color, Theme.paper);
            verify(!find(r, "pauseButton").visible);
            compare(find(r, "cancelButton").iconName, "x-white");

            mouseClick(r, Theme.px(20), Theme.px(60));
            compare(actions(), ["timer.dismiss"]);
            tapOn(find(r, "cancelButton"));
            compare(actions(), ["timer.dismiss", "timer.dismiss"]);
            const pause = find(r, "pauseButton");                // the empty slot
            mouseClick(r, pause.x + pause.width / 2, pause.y + pause.height / 2);
            compare(actions(), ["timer.dismiss", "timer.dismiss", "timer.dismiss"]);
            mouseClick(r, r.width / 2, -Theme.px(4));            // the black half-gap above
            compare(actionSpy.count, 4);
            compare(actions()[3], "timer.dismiss");
        }

        function test_finished_fill_without_neighbours() {
            const r = timerRow({ status: "finished", minutes: 0 });
            const fill = find(r, "finishedFill");
            compare(fill.y, 0);
            compare(fill.height, r.height);
            r.extBottom = Theme.px(8);
            compare(fill.y, 0);
            compare(fill.height, r.height + Theme.px(8));
        }

        function test_removing_ignores_taps() {
            for (const status of ["active", "paused", "finished"]) {
                const r = timerRow({ status: status, removing: true }, { extTop: Theme.px(8) });
                tapOn(find(r, "cancelButton"));
                const pause = find(r, "pauseButton");
                mouseClick(r, pause.x + pause.width / 2, pause.y + pause.height / 2);
                mouseClick(r, Theme.px(20), Theme.px(60));
                mouseClick(r, r.width / 2, -Theme.px(4));
                compare(actionSpy.count, 0, status);
            }
        }

        function test_player_row() {
            const r = mediaRow();
            compare(r.height, Theme.px(108));
            compare(texts(r), ["Kitchen speaker", "Kind of Blue", "Miles Davis"]);
            const title = find(r, "mediaTitle"), artist = find(r, "mediaArtist"), cover = find(r, "cover");
            const prev = find(r, "previousButton"), play = find(r, "playPauseButton"), next = find(r, "nextButton");
            compare(title.font.family, Theme.serif);
            compare(title.font.weight, Font.Medium);
            compare(artist.color, Theme.grey);
            compare(play.iconName, "pause-grey");
            verify(prev.visible && play.visible && next.visible);
            verify(!cover.visible);                          // no cover: nothing there

            // three 54 x 44 areas on a 54 px step from 9 px left of the inset, 41.6 px under the title's line top
            const titleTop = inset + Theme.label[1];
            fuzzyCompare(baselineOf(r, title), titleTop + Theme.baselineIn(Theme.text[0], Theme.text[1]), 0.01);
            fuzzyCompare(baselineOf(r, artist), titleTop + Theme.text[1] + Theme.baselineIn(Theme.text[0], Theme.text[1]), 0.01);
            [prev, play, next].forEach((b, i) => {
                compare(b.x, inset - Theme.px(9) + i * Theme.px(54));
                compare(b.y, titleTop + Theme.px(41.6));
                compare(b.width, Theme.px(54));
                compare(b.height, Theme.px(44));
                compare(find(b, "icon").width, Theme.px(24));
            });
            verify(play.y + play.height <= r.height);
            compare(prev.iconName, "skip-back-grey");
            compare(next.iconName, "skip-forward-grey");

            // the cover's place: 67 px square at the right inset, its top at the title's capitals
            compare(cover.width, Theme.px(67));
            compare(cover.height, Theme.px(67));
            compare(cover.x + cover.width, r.width - inset);
            fuzzyCompare(cover.y, capTopOf(r, title, Theme.serifCap), 0.51);
            verify(next.x + next.width < cover.x);

            // without a cover the text runs to the right inset
            compare(title.x, inset);
            compare(title.width, r.width - 2 * inset);
            compare(artist.width, title.width);
            const px = play.x;

            r.m = Object.assign({}, r.m, { canPrevious: false, playing: false });
            verify(!prev.visible);
            verify(next.visible);
            compare(play.x, px);                             // the slot stays empty
            compare(play.iconName, "play-grey");
            r.m = Object.assign({}, r.m, { canPrevious: true, canNext: false });
            verify(prev.visible);
            verify(!next.visible);
            compare(play.x, px);
        }

        function test_player_text_elides_before_the_cover() {
            const r = mediaRow({ player: "Living room Sonos Arc Ultra in the corner by the window",
                                 title: "So What (Live at the Plugged Nickel, 1965)",
                                 artist: "Miles Davis Quintet featuring John Coltrane",
                                 cover: "http://stub/media/ka-row.png?v=3" });
            const title = find(r, "mediaTitle"), artist = find(r, "mediaArtist"), cover = find(r, "cover"), name = find(r, "mediaPlayer");
            compare(cover.source.toString(), Theme.artSource("http://stub/media/ka-row.png?v=3", "crop"));
            compare(title.x + title.width, cover.x - Theme.px(8));
            compare(artist.x + artist.width, cover.x - Theme.px(8));
            verify(title.truncated);
            verify(artist.truncated);
            compare(title.lineCount, 1);
            compare(artist.lineCount, 1);
            compare(name.x + name.width, r.width - inset);   // the name is above the cover: the full width
            verify(name.truncated);
            compare(name.lineCount, 1);
            compare(r.height, Theme.px(108));
        }

        function test_player_taps() {
            const r = mediaRow();
            tapOn(find(r, "previousButton"));
            tapOn(find(r, "playPauseButton"));
            tapOn(find(r, "nextButton"));
            compare(actions(), ["media.previous", "media.play_pause", "media.next"]);
            mouseClick(r, r.width - Theme.px(20), Theme.px(30));     // the text and cover do nothing
            mouseClick(r, Theme.px(20), Theme.px(30));
            compare(actionSpy.count, 3);

            r.m = Object.assign({}, r.m, { canPrevious: false, canNext: false });
            const prev = find(r, "previousButton"), next = find(r, "nextButton");
            mouseClick(r, prev.x + prev.width / 2, prev.y + prev.height / 2);   // empty slots take no taps
            mouseClick(r, next.x + next.width / 2, next.y + next.height / 2);
            compare(actionSpy.count, 3);
        }

        function test_player_without_title_or_artist() {
            const r = mediaRow({ title: "", artist: "" });
            compare(r.height, Theme.px(108));
            compare(texts(r), ["Kitchen speaker"]);
            verify(find(r, "playPauseButton").visible);
            const y = find(r, "playPauseButton").y;
            r.m = Object.assign({}, r.m, { title: "Kind of Blue", artist: "Miles Davis" });
            compare(find(r, "playPauseButton").y, y);        // nothing moves
        }

        function test_cover_load_error_hides_it() {
            ignoreWarning(/Failed to get image from provider/);
            const r = mediaRow({ cover: "file:///nonexistent.png" });
            const cover = find(r, "cover");
            tryCompare(cover, "status", Image.Error);
            verify(!cover.visible);
            compare(find(r, "mediaTitle").x + find(r, "mediaTitle").width, cover.x - Theme.px(8));   // nothing moves
        }
    }

    // The hero player on its own (MediaHero), at the panel's size.
    TestCase {
        name: "Hero"
        when: windowShown

        readonly property var buttonNames: ["volumeDownButton", "previousButton", "playPauseButton", "nextButton", "volumeUpButton"]

        function tapOn(item) { mouseClick(item, item.width / 2, item.height / 2); }
        function hero(over) {
            const m = Object.assign({ entity: "media_player.spotify", player: "Spotify", title: "Kind of Blue", artist: "Miles Davis",
                                      playing: true, canPrevious: true, canNext: true, canVolume: true, coverHero: "" }, over || {});
            const h = createTemporaryObject(heroC, root, { m: m });
            verify(h);
            actionSpy.target = h; actionSpy.clear();
            return h;
        }
        function actions() { return actionSpy.signalArguments.map(a => a[0]); }
        function baselineOf(h, it) { return it.mapToItem(h, 0, it.baselineOffset).y; }
        function capTopOf(h, it, cap) { return baselineOf(h, it) - cap * it.font.pixelSize; }
        // A CircleButton's drawn circle; null for a bare icon button.
        function circleOf(btn) {
            for (const c of btn.children)
                if (c.radius !== undefined && c.border !== undefined) return c;
            return null;
        }

        // The dashboard's own column 3 is the panel the fixtures use.
        function test_fixture_is_the_dashboards_panel() {
            const dash = createTemporaryObject(dashC, root);
            verify(dash);
            compare(find(dash, "activity").height, root.panelHeight);
            compare(root.panelHeight, 801);
            fuzzyCompare(root.panelHeight / Theme.dp, 342.3, 0.05);
        }

        function test_hero_controls_are_grey() {
            const h = hero();
            for (const n of buttonNames)
                verify(find(h, n).iconName.endsWith("-grey"), n + " is " + find(h, n).iconName);
        }

        // Pressing inverts the circle and swaps to the white icon, which has no grey variant.
        function test_hero_press_loads_the_white_icon() {
            for (const playing of [true, false]) {
                const h = hero({ playing: playing });
                const btn = find(h, "playPauseButton");
                const icon = btn.children.find(c => c.name !== undefined);
                const want = playing ? "pause" : "play";
                compare(icon.name, want + "-grey");
                mousePress(btn, btn.width / 2, btn.height / 2);
                compare(icon.name, want + "-white");
                tryVerify(() => icon.status !== Image.Loading);
                verify(icon.status !== Image.Error, "white icon loads");
                mouseRelease(btn, btn.width / 2, btn.height / 2);
                compare(icon.name, want + "-grey");
            }
        }

        function test_hero_geometry() {
            const h = hero();
            compare(h.width, 549);
            compare(h.height, 801);
            const label = find(h, "heroLabel"), cover = find(h, "heroCover"), title = find(h, "heroTitle"),
                  artist = find(h, "heroArtist"), play = find(h, "playPauseButton");
            verify(label && cover && title && artist && play);

            // the player's name at the column's left edge, its capitals level with the summary's
            // first line (the panel's top is the summary's line box top)
            compare(label.text, "Spotify");
            compare(label.x, 0);
            compare(label.font.capitalization, Font.AllUppercase);
            fuzzyCompare(capTopOf(h, label, Theme.sansCap), Theme.capTop(Theme.para[0], Theme.para[1], Theme.serifCap), 0.01);
            const labelBase = baselineOf(h, label);

            // the cover: 232 px square at x = 0, 12 px under the label's baseline
            compare(cover.x, 0);
            compare(cover.width, Theme.px(232));
            compare(cover.height, Theme.px(232));
            fuzzyCompare(cover.y, labelBase + Theme.px(12), 0.51);
            compare(cover.y, Math.round(cover.y));
            compare(cover.fillMode, Image.PreserveAspectCrop);
            compare(cover.source.toString(), "");            // no cover given
            compare(h.coverFailures, 0);

            // the title's capitals 12 px under the cover, the artist's line directly under the title's
            compare(title.text, "Kind of Blue");
            compare(title.x, 0);
            compare(title.font.family, Theme.serif);
            compare(title.font.weight, Font.Medium);
            compare(title.font.pixelSize, Theme.text[0]);
            fuzzyCompare(capTopOf(h, title, Theme.serifCap), cover.y + cover.height + Theme.px(12), 0.51);
            const titleBox = baselineOf(h, title) - Theme.baselineIn(Theme.text[0], Theme.text[1]);
            fuzzyCompare(titleBox, Math.round(titleBox), 0.01);          // its line box on a whole pixel
            compare(artist.text, "Miles Davis");
            compare(artist.x, 0);
            compare(artist.font.family, Theme.sans);
            compare(artist.font.pixelSize, Theme.text[0]);
            verify(Qt.colorEqual(artist.color, Theme.grey));
            fuzzyCompare(baselineOf(h, artist), baselineOf(h, title) + Theme.text[1], 0.01);

            // the play circle: 12 px under the artist's baseline, ending ≈ 11.5 into the cards' gutter
            const circle = circleOf(play);
            verify(circle);
            compare(circle.height, Theme.px(36));
            const top = circle.mapToItem(h, 0, 0).y;
            fuzzyCompare(top, baselineOf(h, artist) + Theme.px(12), 0.51);
            compare(top, Math.round(top));
            fuzzyCompare((top + circle.height - h.height) / Theme.dp, 11.5, 0.1);
            // the tap area ends ≈ 15.4 below the panel, within half the cards' gutter (16)
            const tapBelow = play.y + play.height - h.height;
            verify(tapBelow <= Theme.cardsGap / 2, "tap bottom " + (play.y + play.height));
            fuzzyCompare(tapBelow / Theme.dp, 15.4, 0.1);
        }

        // On the dashboard: the label sits level with the summary's first line, whatever the
        // summary says, under the weather, and nothing between it and the dashboard clips it.
        function test_hero_label_level_with_the_summary_on_the_dashboard() {
            const media = [{ entity: "media_player.spotify", player: "Spotify Dan", title: "Kind of Blue", artist: "Miles Davis",
                             state: "playing", cover: { key: "spotify_dan", rev: "r1" }, canPrevious: true, canNext: true, canVolume: true }];
            const dash = createTemporaryObject(dashC, root, { d: { cards: [], summary: "A slow, wet Thanksgiving.",
                                                                   activity: { timers: [], media: media } } });
            verify(dash);
            const panel = find(dash, "activity"), summary = find(dash, "summary"), weather = find(dash, "weather");
            const h = find(panel, "mediaHero");
            verify(h && h.visible && panel.visible);
            const label = find(h, "heroLabel");
            function capsOf(it, cap) { return it.mapToItem(dash, 0, it.baselineOffset).y - cap * it.font.pixelSize; }
            for (const text of ["A slow, wet Thanksgiving.",
                                "A slow, wet Thanksgiving. Showers ease by mid-afternoon; dinner at four, then pie and a walk if it stays dry.",
                                ""]) {
                dash.d = { cards: [], summary: text, activity: { timers: [], media: media } };
                verify(find(panel, "mediaHero") === h, text);
                const summaryCaps = text === "" ? panel.y + Theme.capTop(Theme.para[0], Theme.para[1], Theme.serifCap)
                                                : capsOf(summary, Theme.serifCap);
                fuzzyCompare(capsOf(label, Theme.sansCap), summaryCaps, 0.01);
            }
            // under the weather, and drawn: nothing on the way up clips
            verify(label.mapToItem(dash, 0, 0).y >= weather.y + weather.height, "label top " + label.mapToItem(dash, 0, 0).y);
            for (let it = label; it && it !== dash; it = it.parent)
                verify(!it.clip, "clipped by " + it);
            verify(label.visible && label.width > 0);
        }

        function test_hero_buttons_and_slots() {
            const h = hero();
            const cover = find(h, "heroCover");
            const slot = cover.width / 5;                    // the cover's width, from x = 0: centred under it
            const icons = ["volume-down-grey", "skip-back-grey", "pause-grey", "skip-forward-grey", "volume-up-grey"];
            const b = buttonNames.map(n => find(h, n));
            for (let i = 0; i < 5; i++) {
                verify(b[i], buttonNames[i]);
                verify(b[i].visible, buttonNames[i]);
                // both edges on the screen pixel nearest the slot's
                fuzzyCompare(b[i].x, i * slot, 0.51, buttonNames[i]);
                fuzzyCompare(b[i].x + b[i].width, (i + 1) * slot, 0.51, buttonNames[i]);
                compare(b[i].x, Math.round(b[i].x), buttonNames[i]);
                compare(b[i].height, Theme.px(44), buttonNames[i]);
                compare(b[i].y, b[0].y, buttonNames[i]);
                compare(b[i].iconName, icons[i]);
                if (i > 0) compare(b[i].x, b[i - 1].x + b[i - 1].width);   // the slots tile
            }
            compare(b[0].x, cover.x);
            compare(b[4].x + b[4].width, cover.x + cover.width);

            // play/pause: the action cards' circle button in the middle slot
            const play = b[2], circle = circleOf(play);
            verify(circle);
            compare(circle.width, Theme.px(36));
            compare(circle.height, Theme.px(36));
            compare(circle.radius, Theme.px(36) / 2);
            compare(circle.border.width, Theme.stroke);
            compare(play.iconSize, Theme.px(18));
            verify(!play.on);
            const cx = circle.mapToItem(h, circle.width / 2, 0).x;
            fuzzyCompare(cx, play.x + play.width / 2, 0.51);
            fuzzyCompare(cx, cover.x + cover.width / 2, 0.51);

            // the others: bare 24 px icons centred in their slots, level with the circle
            const cy = circle.mapToItem(h, 0, circle.height / 2).y;
            for (const i of [0, 1, 3, 4]) {
                verify(!circleOf(b[i]), buttonNames[i]);
                const icon = find(b[i], "icon");
                verify(icon, buttonNames[i]);
                compare(icon.size, Theme.px(24), buttonNames[i]);
                compare(icon.width, Theme.px(24), buttonNames[i]);
                const p = icon.mapToItem(h, icon.width / 2, icon.height / 2);
                fuzzyCompare(p.x, b[i].x + b[i].width / 2, 0.51, buttonNames[i]);
                fuzzyCompare(p.y, cy, 0.51, buttonNames[i]);
            }

            h.m = Object.assign({}, h.m, { playing: false });
            compare(play.iconName, "play-grey");
            h.m = Object.assign({}, h.m, { playing: true });
            compare(play.iconName, "pause-grey");
        }

        function test_hero_without_volume_or_skips() {
            const h = hero();
            const b = buttonNames.map(n => find(h, n));
            const xs = b.map(it => it.x), ys = b.map(it => it.y);
            const titleY = find(h, "heroTitle").y, coverY = find(h, "heroCover").y;

            h.m = Object.assign({}, h.m, { canVolume: false, canPrevious: false, canNext: false });
            verify(!b[0].visible);
            verify(!b[1].visible);
            verify(b[2].visible);
            verify(!b[3].visible);
            verify(!b[4].visible);
            compare(b.map(it => it.x), xs);                  // the slots stay empty: nothing moves
            compare(b.map(it => it.y), ys);
            compare(find(h, "heroTitle").y, titleY);
            compare(find(h, "heroCover").y, coverY);

            for (const it of b) mouseClick(h, it.x + it.width / 2, it.y + it.height / 2);
            compare(actions(), ["media.play_pause"]);        // empty slots take no taps

            // each on its own
            h.m = Object.assign({}, h.m, { canVolume: true });
            verify(b[0].visible && b[4].visible);
            verify(!b[1].visible && !b[3].visible);
            h.m = Object.assign({}, h.m, { canVolume: false, canPrevious: true });
            verify(b[1].visible);
            verify(!b[0].visible && !b[3].visible && !b[4].visible);
            h.m = Object.assign({}, h.m, { canPrevious: false, canNext: true });
            verify(b[3].visible);
            verify(!b[0].visible && !b[1].visible && !b[4].visible);
            compare(b[2].x, xs[2]);

            // created without them
            const bare = hero({ canVolume: false, canPrevious: false, canNext: false });
            compare(find(bare, "playPauseButton").x, xs[2]);
            compare(find(bare, "playPauseButton").y, ys[2]);
            verify(!find(bare, "volumeDownButton").visible);
            verify(!find(bare, "volumeUpButton").visible);
        }

        function test_hero_taps() {
            const h = hero();
            for (const n of buttonNames) tapOn(find(h, n));
            compare(actions(), ["media.volume_down", "media.previous", "media.play_pause", "media.next", "media.volume_up"]);

            // the label, cover and text do nothing
            const cover = find(h, "heroCover"), title = find(h, "heroTitle");
            mouseClick(h, Theme.px(20), Theme.px(10));
            mouseClick(h, cover.x + cover.width / 2, cover.y + cover.height / 2);
            mouseClick(h, h.width - Theme.px(6), cover.y + cover.height / 2);
            mouseClick(h, Theme.px(20), title.y + title.height / 2);
            compare(actionSpy.count, 5);
        }

        function test_hero_elides_long_text() {
            const h = hero({ player: "Living room Sonos Arc Ultra in the corner by the window",
                             title: "So What (Live at the Plugged Nickel, 1965)",
                             artist: "Miles Davis Quintet featuring John Coltrane" });
            for (const n of ["heroLabel", "heroTitle", "heroArtist"]) {
                const it = find(h, n);
                compare(it.x, 0, n);
                compare(it.x + it.width, h.width, n);            // elided at the column's right edge
                verify(it.truncated, n);
                compare(it.lineCount, 1, n);
            }
            // the ink stops at the column's edge (the label's advance also counts the letter
            // spacing after its ellipsis, so it is measured on the drawn pixels, in a wider box)
            const box = createTemporaryObject(boxC, root, { width: h.width + 40, height: h.height });
            const wide = createTemporaryObject(heroC, box, { m: h.m });
            const img = grabImage(box);
            for (const n of ["heroLabel", "heroTitle", "heroArtist"]) {
                const it = find(wide, n);
                let right = -1;
                for (let y = Math.max(0, Math.floor(it.y)); y < it.y + it.height; y++)
                    for (let x = img.width - 1; x > right; x--)
                        if (img.red(x, y) < 160) { right = x; break; }
                verify(right > wide.width * 0.8, n + " ink ends at " + right);
                verify(right < wide.width, n + " ink ends at " + right);
            }
            // the long text moves nothing
            const short_ = hero();
            for (const n of ["heroCover", "heroTitle", "heroArtist", "playPauseButton"])
                compare(find(h, n).y, find(short_, n).y, n);

            // short text isn't elided
            verify(!find(short_, "heroTitle").truncated);
            verify(!find(short_, "heroArtist").truncated);
            verify(!find(short_, "heroLabel").truncated);
        }

        function test_hero_without_title_or_artist() {
            const h = hero({ title: "", artist: "" });
            compare(texts(h), ["Spotify"]);
            const full = hero();
            compare(find(h, "playPauseButton").y, find(full, "playPauseButton").y);   // nothing moves
            compare(find(h, "heroCover").y, find(full, "heroCover").y);
        }

        function test_hero_cover_error_signals() {
            ignoreWarning(/Failed to get image from provider/);
            const h = hero({ coverHero: "file:///nonexistent-hero.png" });
            const cover = find(h, "heroCover");
            compare(cover.source.toString(), Theme.artSource("file:///nonexistent-hero.png", "crop"));
            tryCompare(cover, "status", Image.Error);
            tryCompare(h, "coverFailures", 1);
            verify(!cover.visible);
            const y = find(h, "playPauseButton").y;

            // a change that isn't the cover doesn't report it again
            h.m = Object.assign({}, h.m, { playing: false, title: "Blue in Green" });
            wait(50);
            compare(h.coverFailures, 1);
            compare(find(h, "playPauseButton").y, y);
        }
    }
}
