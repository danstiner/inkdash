import QtQuick
import "Fmt.js" as Fmt

// Column 3 while something is active: voice timers, then playing media, as
// fixed-height rows (TimerRow, MediaRow) in the add-on's order. A row shows only
// whole; what doesn't fit is counted in a last "+k more". A lone player with a
// cover and no timers is the hero instead (MediaHero, in the panel's place; its
// controls reach into the cards' gutter, so nothing here clips); if its cover
// fails to load, the player's row shows.
//
// Taps settle when the add-on confirms (light.set pattern): pause/resume flips
// the icon and countdown at once, and play/pause the player's icon; a dismissed
// or cancelled timer keeps its slot, inert, until the add-on stops listing it
// (nothing reflows under the finger, as in TodoList). Failure or no confirmation
// within confirmTimeoutMs puts it back.
Item {
    id: panel
    property var activity: null            // dashboard data's `activity`, or null
    property var now: new Date()           // house time; changes once a minute
    property var houseTime: ms => new Date(ms)
    property var actions: null             // DataSource-like; see LightsCard
    property var policy: null              // RefreshPolicy: refreshSoon() after the black goes
    property int confirmTimeoutMs: 15000
    property var clock: () => Date.now()   // the real instant; `now` only moves on the minute
    signal failed(string text)

    readonly property bool active: shownTimers.length > 0 || shownMedia.length > 0

    function key(t) { return t.entity + "|" + t.id; }
    // "Pasta timer", "10 min timer": the name in a sentence, "timer" not doubled.
    function label(name) {
        const base = String(name || "").replace(/\s*timer\s*$/i, "").trim();
        return base === "" ? "Timer" : Fmt.capitalize(base) + " timer";
    }

    // Local, not yet confirmed: timers being removed (inert, still in their slot), the status a tap
    // moved a timer to, and the sent action per timer or player ({id, name}).
    property var removing: ({})
    property var tstate: ({})              // timer key -> {status, from, ms} (paused: time left) or {status, from, end, at} (running: finish)
    property var seen: ({})                // timer key -> {fin, at}: when this finish time first arrived (the tick may be older)
    property var black: ({})               // finished row key -> [top, bottom] of its black, as last drawn
    property var pending: ({})
    property var mstate: ({})              // entity -> "playing" | "paused" until the add-on says so
    property var skipIds: ({})             // action id -> player name, for a failed previous/next or volume tap
    property var heroFailed: ({})          // hero cover URL -> true once it won't load: the rows show instead
    property var heroRetried: ({})         // hero cover URL -> true once a row load has cleared its failure (once only)
    property bool _heroShown: false        // internal: the last layout was the hero

    function mkey(entity) { return "media|" + entity; }

    function coverUrl(m, kind) {
        const c = m.cover;
        if (!c) return "";
        const path = "media/" + c.key + "-" + kind + ".png?v=" + c.rev;
        return String(actions && actions.resolve ? actions.resolve(path) : path);
    }

    // Players as MediaRow (and MediaHero, via coverHero) draw them (the add-on orders them, newest first).
    readonly property var shownMedia: {
        const list = (activity && activity.media) || [];
        return list.map(m => {
            return {
                entity: m.entity, player: m.player, title: m.title || "", artist: m.artist || "",
                playing: (mstate[m.entity] || m.state) === "playing",
                canPrevious: !!m.canPrevious, canNext: !!m.canNext, canVolume: !!m.canVolume,
                cover: coverUrl(m, "row"), coverHero: coverUrl(m, "hero")
            };
        });
    }

    // `now` reads the house's clock from its local fields; countdowns need the
    // real instant, which differs by the house's offset (an hour off across a DST change).
    readonly property real realNow: {
        const shifted = now.getTime();
        let ms = shifted;
        for (let i = 0; i < 3; i++) ms = shifted - (houseTime(ms).getTime() - ms);
        return ms;
    }

    // Timers as TimerRow draws them, in the add-on's order (by completion time).
    readonly property var shownTimers: {
        const list = (activity && activity.timers) || [];
        const nowMs = realNow;
        return list.map(t => {
            const k = key(t), local = tstate[k];
            const status = local ? local.status : t.status;
            const endMs = t.finishesAt ? Date.parse(t.finishesAt) : NaN;
            let left = null;                                   // ms; null: no finish time to count to
            if (status === "finished") left = 0;
            else if (local && local.ms !== undefined) left = local.ms;
            else if (local && local.end !== undefined) left = local.end - Math.max(nowMs, local.at);
            else if (status === "paused") left = (t.remaining || 0) * 1000;
            else if (!isNaN(endMs)) {
                // Counted from the tick, or from when this finish time arrived if that was later.
                const s = seen[k];
                left = endMs - (s && s.fin === t.finishesAt ? Math.max(nowMs, s.at) : nowMs);
            }
            return {
                key: k, entity: t.entity, id: t.id, name: Fmt.capitalize(t.name), label: label(t.name), status: status,
                removing: !!removing[k],
                minutes: left === null ? null : (status === "finished" ? 0 : Fmt.minutesLeft(left))
            };
        });
    }

    // Drop local state the add-on has caught up with.
    onActivityChanged: {
        const byKey = {};
        ((activity && activity.timers) || []).forEach(t => byKey[key(t)] = t);
        const h = Object.assign({}, removing), ts = Object.assign({}, tstate), p = Object.assign({}, pending);
        const sn = {};
        for (const k in byKey) {
            const fin = byKey[k].finishesAt;
            sn[k] = seen[k] && seen[k].fin === fin ? seen[k] : { fin: fin, at: clock() };
        }
        seen = sn;
        for (const k in h)
            if (!byKey[k]) { delete h[k]; delete p[k]; }
        for (const k in ts)          // settled, or the add-on moved on from where the tap started (e.g. it finished)
            if (!byKey[k] || byKey[k].status !== ts[k].from) { delete ts[k]; delete p[k]; }
        const byMedia = {};
        ((activity && activity.media) || []).forEach(m => byMedia[m.entity] = m);
        const ms = Object.assign({}, mstate);
        for (const e in ms)
            if (!byMedia[e] || byMedia[e].state === ms[e]) { delete ms[e]; delete p[mkey(e)]; }
        removing = h; tstate = ts; pending = p; mstate = ms;
        if (Object.keys(p).length === 0) confirmTimer.stop();
        // Hero failures only matter for covers still listed.
        const urls = {};
        ((activity && activity.media) || []).forEach(m => urls[coverUrl(m, "hero")] = true);
        const hf = {}, hr = {};
        for (const u in heroFailed) if (urls[u]) hf[u] = true;
        for (const u in heroRetried) if (urls[u]) hr[u] = true;
        heroFailed = hf; heroRetried = hr;
    }

    function rawTimer(k) {
        const list = (activity && activity.timers) || [];
        return list.find(t => key(t) === k);
    }
    function revert(k) {
        const h = Object.assign({}, removing), ts = Object.assign({}, tstate), p = Object.assign({}, pending);
        const ms = Object.assign({}, mstate);
        delete h[k]; delete ts[k]; delete p[k];
        if (k.startsWith("media|")) delete ms[k.slice(6)];
        removing = h; tstate = ts; pending = p; mstate = ms;
    }
    function rawMedia(entity) {
        return ((activity && activity.media) || []).find(m => m.entity === entity);
    }
    function actMedia(m, action) {
        const raw = rawMedia(m.entity);
        if (!raw || !(actions && actions.live)) return;
        if (action === "media.play_pause") {
            const k = mkey(m.entity);
            if (pending[k]) return;                            // one at a time until the add-on confirms
            mstate = Object.assign({}, mstate, { [m.entity]: m.playing ? "paused" : "playing" });
            const id = actions.send({ action: action, entity: m.entity });
            if (id < 0) { revert(k); failed("Couldn't reach " + m.player); return; }
            pending = Object.assign({}, pending, { [k]: { id: id, name: m.player } });
            confirmTimer.restart();
        } else {
            const id = actions.send({ action: action, entity: m.entity });
            if (id < 0) { failed("Couldn't reach " + m.player); return; }
            skipIds = Object.assign({}, skipIds, { [id]: m.player });
        }
    }
    function act(t, action) {
        const k = t.key, raw = rawTimer(k);
        if (!raw || t.removing || pending[k] || !(actions && actions.live)) return;   // gone, pending, or nothing can reach Home Assistant: ignore
        const at = clock();
        if (action === "timer.pause") {
            const end = Date.parse(raw.finishesAt);
            tstate = Object.assign({}, tstate, { [k]: { status: "paused", from: raw.status,
                ms: isNaN(end) ? null : Math.max(0, end - at) } });       // no finish time: stays blank
        }
        else if (action === "timer.resume")
            tstate = Object.assign({}, tstate, { [k]: { status: "active", from: raw.status,
                end: at + (raw.remaining || 0) * 1000, at: at } });
        else
            removing = Object.assign({}, removing, { [k]: true });
        const id = actions.send({ action: action, entity: t.entity, timer: t.id });
        if (id < 0) {
            revert(k);
            failed("Couldn't reach " + t.label);
            return;
        }
        pending = Object.assign({}, pending, { [k]: { id: id, name: t.label } });
        confirmTimer.restart();
    }
    Timer {
        id: confirmTimer
        interval: panel.confirmTimeoutMs
        onTriggered: {
            for (const k in panel.pending) {
                const name = panel.pending[k].name;
                panel.revert(k);
                panel.failed("Couldn't reach " + name);
            }
        }
    }
    Connections {
        target: panel.actions
        ignoreUnknownSignals: true
        function onActionResult(id, ok, error) {
            if (panel.skipIds[id] !== undefined) {
                const name = panel.skipIds[id];
                const sk = Object.assign({}, panel.skipIds);
                delete sk[id];
                panel.skipIds = sk;
                if (!ok) panel.failed("Couldn't reach " + name);
                return;
            }
            if (ok) return;
            for (const k in panel.pending) {
                if (panel.pending[k].id === id) {
                    const name = panel.pending[k].name;
                    panel.revert(k);
                    panel.failed("Couldn't reach " + name);
                    return;
                }
            }
        }
    }

    // ---- what fits
    readonly property real gap: Theme.px(16)
    readonly property real moreGap: Theme.px(12)
    readonly property real moreHeight: Theme.text[1]
    readonly property real timerHeight: Theme.px(92)
    readonly property real mediaHeight: Theme.px(108)

    // The lone player's hero: no timers, one player, its cover loads.
    property bool allowHero: true
    readonly property bool heroCase: allowHero && shownTimers.length === 0 && shownMedia.length === 1
        && shownMedia[0].coverHero !== "" && !heroFailed[shownMedia[0].coverHero]

    // [{kind: hero|timer|media|more, item, n, y, h, extTop, extBottom}]
    readonly property var layout: {
        if (heroCase)
            return [{ kind: "hero", item: shownMedia[0], y: 0, h: height, extTop: 0, extBottom: 0 }];
        const cands = shownTimers.map(t => ({ kind: "timer", item: t, h: timerHeight }))
            .concat(shownMedia.map(m => ({ kind: "media", item: m, h: mediaHeight })));
        const out = [];
        let y = 0, n = 0;
        for (n = 0; n < cands.length; n++) {
            const c = cands[n];
            const top = out.length ? y + gap : 0;
            const reserve = n === cands.length - 1 ? 0 : moreGap + moreHeight;
            if (top + c.h + reserve > height) break;
            out.push({ kind: c.kind, item: c.item, y: top, h: c.h, extTop: 0, extBottom: 0 });
            y = top + c.h;
        }
        const left = cands.length - n;
        // A finished row's black reaches half the gap towards a neighbour (a row or the "+k more" line).
        out.forEach((r, i) => {
            if (r.kind !== "timer" || r.item.status !== "finished") return;
            r.extTop = i > 0 ? Theme.px(8) : 0;
            r.extBottom = (i < out.length - 1 || left > 0) ? Theme.px(8) : 0;
        });
        if (left > 0)
            out.push({ kind: "more", n: left, y: y + moreGap, h: moreHeight, extTop: 0, extBottom: 0 });
        return out;
    }

    // Cover loads report while the layout is being built; their effects run a moment later
    // (and not at all once the panel is gone).
    property var _later: []
    function later(what, url) { _later = _later.concat([[what, url]]); laterTimer.restart(); }
    Timer {
        id: laterTimer
        interval: 0
        onTriggered: { const fns = panel._later; panel._later = []; fns.forEach(f => f[0] === "fail" ? panel.heroFail(f[1]) : panel.heroRetry(f[1])); }
    }

    function heroFail(url) { heroFailed = Object.assign({}, heroFailed, { [url]: true }); }

    // The row's cover loaded, so the add-on is reachable: a failed hero cover for it gets one more try.
    function heroRetry(url) {
        if (!heroFailed[url] || heroRetried[url]) return;
        const hf = Object.assign({}, heroFailed);
        delete hf[url];
        heroRetried = Object.assign({}, heroRetried, { [url]: true });
        heroFailed = hf;
    }

    // Black that shrank or moved leaves a ghost on e-ink: ask for a full refresh.
    onLayoutChanged: {
        const now = {};
        let ghost = false;
        layout.forEach(r => {
            if (r.kind === "timer" && r.item.status === "finished")
                now[r.item.key] = [r.y - r.extTop, r.y + r.h + r.extBottom];
        });
        for (const k in black) {
            const o = black[k], n = now[k];
            if (!n || n[0] > o[0] + 0.5 || n[1] < o[1] - 0.5) ghost = true;
        }
        black = now;
        const hero = layout.length > 0 && layout[0].kind === "hero";
        if (_heroShown && !hero) ghost = true;               // the hero's cover leaves a ghost
        _heroShown = hero;
        if (ghost && policy) policy.refreshSoon();
    }

    // The hero is one instance, bound to the player, so a push (a new track, a new cover)
    // doesn't recreate it and blank the cover.
    Loader {
        active: panel.heroCase
        width: panel.width
        height: panel.height
        sourceComponent: MediaHero {
            objectName: "mediaHero"
            m: panel.shownMedia[0] || ({})
            onAction: name => panel.actMedia(panel.shownMedia[0], name)
            // May fire while being created, so it is connected here, not afterwards.
            // Marked a moment later: the layout is still being built when it does.
            onCoverFailed: {
                const url = panel.shownMedia[0].coverHero;
                panel.later("fail", url);
            }
        }
    }

    Repeater {
        model: panel.layout
        delegate: Item {
            id: slot
            required property var modelData
            y: modelData.y
            width: panel.width
            height: modelData.h

            Loader {
                active: slot.modelData.kind === "more"
                sourceComponent: Txt {
                    objectName: "moreLine"
                    x: Theme.px(4)
                    width: slot.width - Theme.px(8)
                    text: "+" + slot.modelData.n + " more"
                    color: Theme.grey
                }
            }
            Loader {
                active: slot.modelData.kind !== "more" && slot.modelData.kind !== "hero"
                width: parent.width
                height: parent.height
                sourceComponent: slot.modelData.kind === "media" ? mediaC : timerC
            }
            Component {
                id: mediaC
                MediaRow {
                    objectName: "mediaRow"
                    width: slot.width
                    m: slot.modelData.item
                    onAction: name => panel.actMedia(slot.modelData.item, name)
                    // A moment later: the row may be created while the layout is being built.
                    onCoverLoaded: { const url = slot.modelData.item.coverHero; panel.later("retry", url); }
                }
            }
            Component {
                id: timerC
                TimerRow {
                    objectName: "timerRow"
                    width: slot.width
                    t: slot.modelData.item
                    extTop: slot.modelData.extTop
                    extBottom: slot.modelData.extBottom
                    onAction: name => panel.act(slot.modelData.item, name)
                }
            }
        }
    }
}
