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
            verify(find(p, "finished0"))                 // keeps its slot until the add-on confirms
            verify(p.active)
            tapOn(find(p, "finished0"))                  // inert meanwhile
            compare(fake.sent.length, 1)
            p.activity = { timers: [] }                  // confirmed
            verify(!find(p, "finished0"))
            verify(!p.active)
        }

        function test_dismiss_failure_restores_it() {
            const fake = createTemporaryObject(fakeC, root)
            const p = createTemporaryObject(panelC, root, { actions: fake,
                activity: { timers: [timer("a", "finished", "Pasta", root.t0 - 60000)] } })
            failedSpy.target = p; failedSpy.clear()
            tapOn(find(p, "finished0"))
            fake.actionResult(fake.sent[0].id, false, "nope")
            verify(find(p, "finished0"))
            tapOn(find(p, "finished0"))                  // live again after the failure
            compare(fake.sent.length, 2)
            compare(failedSpy.count, 1)
            compare(failedSpy.signalArguments[0][0], "Couldn't reach Pasta")
        }

        function test_dismiss_restored_when_unconfirmed() {
            const fake = createTemporaryObject(fakeC, root)
            const p = createTemporaryObject(panelC, root, { actions: fake,
                activity: { timers: [timer("a", "finished", "Pasta", root.t0 - 60000)] } })
            failedSpy.target = p; failedSpy.clear()
            tapOn(find(p, "finished0"))
            tryVerify(() => failedSpy.count === 1, 1000)
            verify(find(p, "finished0"))
            tapOn(find(p, "finished0"))
            compare(fake.sent.length, 2)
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
            verify(p.active)                              // still there, "Cancelling…", until confirmed
            p.activity = { timers: [] }
            verify(!p.active)
        }

        function two(fake) {
            return createTemporaryObject(panelC, root, { actions: fake,
                activity: { timers: [timer("a", "active", "Pasta", root.t0 + 5 * 60000),
                                     timer("b", "active", "Rice", root.t0 + 9 * 60000)] } })
        }

        function test_double_tap_on_cancel_cancels_one_timer() {
            const fake = createTemporaryObject(fakeC, root)
            const p = two(fake)
            const at = find(p, "cancel").mapToItem(p, 20, 10)
            mouseClick(p, at.x, at.y)
            mouseClick(p, at.x, at.y)                     // the same spot again
            mouseClick(p, at.x, at.y)
            compare(fake.sent.length, 1)
            compare(fake.sent[0].a.timer, "a")
        }

        function test_pending_cancel_is_inert_and_says_cancelling() {
            const fake = createTemporaryObject(fakeC, root)
            const p = two(fake)
            tapOn(find(p, "cancel"))
            compare(count(p, "cancel"), 0)
            compare(count(p, "add"), 0)
            verify(texts(p).indexOf("Cancelling…") >= 0, texts(p).join("|"))
            verify(texts(p).indexOf("Rice") >= 0)
            compare(count(p, "row"), 1)                   // Rice has not moved up
            compare(count(p, "large"), 1)
        }

        function test_confirmed_cancel_moves_the_next_timer_up() {
            const fake = createTemporaryObject(fakeC, root)
            const p = two(fake)
            tapOn(find(p, "cancel"))
            p.activity = { timers: [timer("b", "active", "Rice", root.t0 + 9 * 60000)] }
            compare(count(p, "row"), 0)
            compare(count(p, "large"), 1)
            compare(count(p, "cancel"), 1)
            tapOn(find(p, "cancel"))
            compare(fake.sent.length, 2)
            compare(fake.sent[1].a.timer, "b")
        }

        function test_failed_cancel_restores_the_buttons() {
            const fake = createTemporaryObject(fakeC, root)
            const p = two(fake)
            failedSpy.target = p; failedSpy.clear()
            tapOn(find(p, "cancel"))
            fake.actionResult(fake.sent[0].id, false, "nope")
            compare(count(p, "cancel"), 1)
            compare(failedSpy.count, 1)
            compare(texts(p).indexOf("Cancelling…"), -1)
        }

        function test_second_finished_line_is_not_dismissed_by_a_double_tap() {
            const fake = createTemporaryObject(fakeC, root)
            const p = createTemporaryObject(panelC, root, { actions: fake,
                activity: { timers: [timer("a", "finished", "Pasta", root.t0 - 60000),
                                     timer("b", "finished", "Rice", root.t0 - 120000)] } })
            const at = find(p, "line").mapToItem(p, 20, 10)
            mouseClick(p, at.x, at.y)
            mouseClick(p, at.x, at.y)
            compare(fake.sent.length, 1)
        }

        function test_null_finish_time_shows_just_the_name() {
            const p = createTemporaryObject(panelC, root, {
                activity: { timers: [timer("a", "active", "Pasta", null),
                                     timer("b", "finished", "Rice", null)] } })
            const all = texts(p).join("|")
            verify(all.indexOf("NaN") < 0, all)
            verify(texts(p).indexOf("Pasta") >= 0, all)
            verify(texts(p).indexOf("Rice") >= 0, all)
        }

        function test_countdown_is_real_time_across_a_dst_change() {
            // 01:45 PDT, a half hour before 01:15 PST: the clocks go back in between.
            const t = Date.UTC(2026, 10, 1, 8, 45, 0)
            const p = createTemporaryObject(panelC, root, {
                now: root.la(t),
                activity: { timers: [timer("a", "active", "Pasta", t + 30 * 60000)] } })
            compare(p.shownTimers[0].minutes, 30)
        }

        function test_names_are_capitalised() {
            const p = createTemporaryObject(panelC, root, {
                activity: { timers: [timer("a", "active", "pasta", root.t0 + 5 * 60000)] } })
            compare(p.shownTimers[0].name, "Pasta")
        }

        function test_long_name_keeps_the_done_time_on_finished_lines() {
            const p = createTemporaryObject(panelC, root, {
                activity: { timers: [timer("a", "finished", "A really quite extraordinarily long timer name indeed", root.t0 - 60000),
                                     timer("b", "finished", "Rice", root.t0 - 120000)] } })
            const line = find(p, "line")
            const done = find(line, "lineDone")
            verify(done && done.visible)
            verify(done.x + done.width <= line.width + 0.5)
            verify(done.x > line.width / 2, "right-aligned: " + done.x)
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

        function player(n, title, extra) {
            return Object.assign({ entity: "media_player." + n, player: n.toUpperCase(), title: title, artist: "Artist " + n,
                state: "playing", cover: { key: "k" + n, rev: "3" }, canPrevious: true, canNext: true }, extra || {})
        }

        function test_one_player_is_the_full_panel() {
            const p = createTemporaryObject(panelC, root, { activity: { timers: [], media: [player("a", "Kind of Blue")] } })
            verify(p.active)
            verify(find(p, "player").visible)
            compare(count(p, "strip"), 0)
            const t = texts(p)
            verify(t.indexOf("A") >= 0 && t.indexOf("Kind of Blue") >= 0 && t.indexOf("Artist a") >= 0, t.join("|"))
            compare(p.layout[0].kind, "player")
        }

        function test_skip_buttons_follow_capabilities() {
            const p = createTemporaryObject(panelC, root, { activity: { media: [player("a", "T", { canPrevious: false })] } })
            compare(count(p, "previous"), 0)
            compare(count(p, "next"), 1)
            compare(count(p, "playpause"), 1)
            p.activity = { media: [player("a", "T", { canNext: false })] }
            compare(count(p, "previous"), 1)
            compare(count(p, "next"), 0)
        }

        function test_two_players_are_strips_newest_first() {
            const p = createTemporaryObject(panelC, root, { activity: { media: [player("b", "Second"), player("a", "First")] } })
            compare(count(p, "strip"), 2)
            compare(count(p, "player"), 0)
            const t = texts(p)
            verify(t.indexOf("Second") < t.indexOf("First"), t.join("|"))
        }

        function test_strips_under_a_timer_and_more_line() {
            const p = createTemporaryObject(panelC, root, { height: 700, activity: {
                timers: [timer("r", "active", "Laundry", root.t0 + 40 * 60000)],
                media: [player("a", "A"), player("b", "B"), player("c", "C")] } })
            compare(count(p, "large"), 1)
            const strips = count(p, "strip")
            verify(strips >= 1 && strips < 3, "strips " + strips)
            verify(texts(p).indexOf("+" + (3 - strips) + " more") >= 0, texts(p).join("|"))
            const l = p.layout
            verify(l[1].y > l[0].y)
        }

        function test_one_player_with_a_timer_is_a_strip() {
            const p = createTemporaryObject(panelC, root, { activity: {
                timers: [timer("r", "active", "Laundry", root.t0 + 40 * 60000)], media: [player("a", "A")] } })
            compare(count(p, "strip"), 1)
            compare(count(p, "player"), 0)
        }

        function test_missing_cover_shows_the_music_icon() {
            const p = createTemporaryObject(panelC, root, { activity: { media: [player("a", "A", { cover: null }), player("b", "B")] } })
            // "b" has a cover address that cannot load: the icon shows for it too
            compare(count(p, "music"), 2)
        }

        function test_play_pause_is_optimistic_and_reverts() {
            const fake = createTemporaryObject(fakeC, root)
            const p = createTemporaryObject(panelC, root, { actions: fake, activity: { media: [player("a", "A")] } })
            verify(p.shownMedia[0].playing)
            tapOn(find(p, "playpause"))
            compare(fake.sent[0].a.action, "media.play_pause")
            compare(fake.sent[0].a.entity, "media_player.a")
            verify(!p.shownMedia[0].playing)
            failedSpy.target = p; failedSpy.clear()
            fake.actionResult(fake.sent[0].id, false, "x")
            verify(p.shownMedia[0].playing)
            compare(failedSpy.count, 1)
            compare(failedSpy.signalArguments[0][0], "Couldn't reach A")
            // unconfirmed: reverts after the timeout
            tapOn(find(p, "playpause"))
            verify(!p.shownMedia[0].playing)
            failedSpy.clear(); failedSpy.wait(1000)
            verify(p.shownMedia[0].playing)
            // confirmed by the add-on: stays
            tapOn(find(p, "playpause"))
            p.activity = { media: [player("a", "A", { state: "paused" })] }
            verify(!p.shownMedia[0].playing)
            wait(450)
            verify(!p.shownMedia[0].playing)
        }

        function test_strip_play_pause_is_optimistic_and_reverts() {
            const fake = createTemporaryObject(fakeC, root)
            const p = createTemporaryObject(panelC, root, { actions: fake,
                activity: { media: [player("a", "First"), player("b", "Second", { state: "paused" })] } })
            compare(count(p, "playpause"), 2)
            compare(count(p, "previous"), 0)
            const btns = []
            ;(function walk(it) {
                if (it.objectName === "playpause") btns.push(it)
                for (const c of it.children) walk(c)
            })(p)
            btns.sort((x, y) => x.mapToItem(p, 0, 0).y - y.mapToItem(p, 0, 0).y)
            tapOn(btns[1])
            compare(fake.sent.length, 1)
            compare(fake.sent[0].a.action, "media.play_pause")
            compare(fake.sent[0].a.entity, "media_player.b")
            verify(p.shownMedia[1].playing)             // paused -> playing at once
            verify(p.shownMedia[0].playing)
            failedSpy.target = p; failedSpy.clear()
            fake.actionResult(fake.sent[0].id, false, "x")
            verify(!p.shownMedia[1].playing)
            compare(failedSpy.signalArguments[0][0], "Couldn't reach B")
        }

        function test_artist_follows_the_title_lines() {
            const p = createTemporaryObject(panelC, root, { activity: { media: [player("a", "Short")] } })
            function ys() {
                let title = null, artist = null
                ;(function walk(it) {
                    if (it.text === "Short" || (it.text || "").startsWith("A very long")) title = it
                    if (it.text === "Artist a") artist = it
                    for (const c of it.children) walk(c)
                })(find(p, "player"))
                return { title: title, artist: artist }
            }
            let r = ys()
            const one = r.artist.y - r.title.y
            p.activity = { media: [player("a", "A very long title that has to wrap onto a second line at least, surely")] }
            r = ys()
            const two = r.artist.y - r.title.y
            verify(two > one + Theme.h3[1] * 0.9, one + " vs " + two)
            verify(one < Theme.h3[1] + Theme.px(8), "one-line gap " + one)
        }

        function test_skip_sends_and_reports_failure() {
            const fake = createTemporaryObject(fakeC, root)
            const p = createTemporaryObject(panelC, root, { actions: fake, activity: { media: [player("a", "A")] } })
            tapOn(find(p, "next"))
            compare(fake.sent[0].a.action, "media.next")
            tapOn(find(p, "previous"))
            compare(fake.sent[1].a.action, "media.previous")
            failedSpy.target = p; failedSpy.clear()
            fake.actionResult(fake.sent[1].id, false, "x")
            compare(failedSpy.count, 1)
            verify(p.shownMedia[0].playing)
            fake.live = false
            tapOn(find(p, "playpause"))
            compare(fake.sent.length, 2)
        }

        function test_cover_address_resolves_against_the_data_source() {
            const fake = createTemporaryObject(fakeC, root)
            const p = createTemporaryObject(panelC, root, { actions: fake, activity: { media: [player("a", "A")] } })
            compare(p.shownMedia[0].coverFull, "http://stub/media/ka-full.png?v=3")
            compare(p.shownMedia[0].coverStrip, "http://stub/media/ka-strip.png?v=3")
        }

        function test_refresh_soon_after_the_inverted_block_clears() {
            const policy = createTemporaryObject(policyC, root)
            const fake = createTemporaryObject(fakeC, root)
            const p = createTemporaryObject(panelC, root, { actions: fake, policy: policy,
                activity: { timers: [timer("a", "finished", "Pasta", root.t0 - 60000)] } })
            dueSpy.target = policy; dueSpy.clear()
            tapOn(find(p, "finished0"))
            compare(dueSpy.count, 0)
            p.activity = { timers: [] }                  // the add-on confirms
            dueSpy.wait(2600)
            compare(dueSpy.count, 1)
        }
    }
}
