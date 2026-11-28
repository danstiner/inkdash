import QtQuick
import "Fmt.js" as Fmt

// Column 3 while something is active: voice timers and playing media.
// Finished timers come first as inverted blocks; the soonest running timer is
// large with its buttons unless a finished one shows; the rest are one-line
// rows; what doesn't fit is counted in a last "+N more".
//
// Taps settle when the add-on confirms (light.set pattern): play/pause flips
// its icon and "+1 min" moves the finish time at once; a dismissed or cancelled
// timer keeps its slot, inert, until the add-on stops listing it (nothing
// reflows under the finger, as in TodoList). Failure or no confirmation within
// confirmTimeoutMs puts it back.
Item {
    id: panel
    property var activity: null            // dashboard data's `activity`, or null
    property var now: new Date()           // house time; changes once a minute
    property var houseTime: ms => new Date(ms)
    property var actions: null             // DataSource-like; see LightsCard
    property var policy: null              // RefreshPolicy: refreshSoon() after the black goes
    property string finishedStyle: "inverted"     // "inverted" | "outline"
    property int confirmTimeoutMs: 15000
    signal failed(string text)

    readonly property bool active: shownTimers.length > 0 || shownMedia.length > 0

    function key(t) { return t.entity + "|" + t.id; }
    function sig(t) { return t.finishesAt + "/" + t.remaining; }

    // Local, not yet confirmed: timers being removed (inert, still in their slot), extra seconds added, and the
    // sent action per timer ({id, name}).
    property var removing: ({})
    property var added: ({})
    property var seen: ({})
    property var pending: ({})
    property var mstate: ({})              // entity -> "playing" | "paused" until the add-on says so
    property var skipIds: ({})             // action id -> player name, for a failed previous/next

    function mkey(entity) { return "media|" + entity; }

    // Players as the views draw them, newest first (the add-on orders them).
    readonly property var shownMedia: {
        const list = (activity && activity.media) || [];
        return list.map(m => {
            const c = m.cover;
            const url = kind => c ? (actions && actions.resolve
                ? actions.resolve("media/" + c.key + "-" + kind + ".png?v=" + c.rev)
                : "media/" + c.key + "-" + kind + ".png?v=" + c.rev) : "";
            return {
                entity: m.entity, player: m.player, title: m.title || "", artist: m.artist || "",
                playing: (mstate[m.entity] || m.state) === "playing",
                canPrevious: !!m.canPrevious, canNext: !!m.canNext,
                coverFull: String(url("full")), coverStrip: String(url("strip"))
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

    readonly property var shownTimers: {
        const list = (activity && activity.timers) || [];
        const nowMs = realNow;
        return list.map(t => {
            const extra = (added[key(t)] || 0) * 1000;
            const paused = t.status === "paused";
            const endMs = t.finishesAt ? Date.parse(t.finishesAt) : NaN;
            const hasEnd = !paused && !isNaN(endMs);
            const finish = hasEnd ? houseTime(endMs + extra) : null;
            let left = 0;
            if (paused) left = (t.remaining || 0) * 1000 + extra;
            else if (hasEnd && t.status !== "finished") left = endMs + extra - nowMs;
            return {
                key: key(t), entity: t.entity, id: t.id, name: Fmt.capitalize(t.name), status: t.status,
                removing: !!removing[key(t)],
                hasTime: paused || (hasEnd && t.status !== "finished"),
                minutes: Fmt.minutesLeft(left),
                doneText: finish ? Fmt.doneAt(finish) : ""
            };
        });
    }

    // Drop local state the add-on has caught up with.
    onActivityChanged: {
        const byKey = {};
        ((activity && activity.timers) || []).forEach(t => byKey[key(t)] = t);
        const h = Object.assign({}, removing), a = Object.assign({}, added),
              s = Object.assign({}, seen), p = Object.assign({}, pending);
        for (const k in h)
            if (!byKey[k]) { delete h[k]; delete p[k]; }
        for (const k in a)
            if (!byKey[k] || sig(byKey[k]) !== s[k]) { delete a[k]; delete s[k]; delete p[k]; }
        const byMedia = {};
        ((activity && activity.media) || []).forEach(m => byMedia[m.entity] = m);
        const ms = Object.assign({}, mstate);
        for (const e in ms)
            if (!byMedia[e] || byMedia[e].state === ms[e]) { delete ms[e]; delete p[mkey(e)]; }
        removing = h; added = a; seen = s; pending = p; mstate = ms;
        if (Object.keys(p).length === 0) confirmTimer.stop();
    }

    // The black went away: clear it from the panel with a full refresh.
    readonly property bool hasFinished: shownTimers.some(t => t.status === "finished")
    onHasFinishedChanged: if (!hasFinished && policy) policy.refreshSoon()

    function rawTimer(k) {
        const list = (activity && activity.timers) || [];
        return list.find(t => key(t) === k);
    }
    function revert(k) {
        const h = Object.assign({}, removing), a = Object.assign({}, added),
              s = Object.assign({}, seen), p = Object.assign({}, pending);
        const ms = Object.assign({}, mstate);
        delete h[k]; delete a[k]; delete s[k]; delete p[k];
        if (k.startsWith("media|")) delete ms[k.slice(6)];
        removing = h; added = a; seen = s; pending = p; mstate = ms;
    }
    function rawMedia(entity) {
        return ((activity && activity.media) || []).find(m => m.entity === entity);
    }
    function actMedia(m, action) {
        const raw = rawMedia(m.entity);
        if (!raw || !(actions && actions.live)) return;
        if (action === "media.play_pause") {
            const k = mkey(m.entity);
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
        if (!raw || t.removing || !(actions && actions.live)) return;   // gone, pending, or nothing can reach Home Assistant: ignore
        if (action === "timer.add") {
            added = Object.assign({}, added, { [k]: (added[k] || 0) + 60 });
            seen = Object.assign({}, seen, { [k]: sig(raw) });
        } else {
            removing = Object.assign({}, removing, { [k]: true });
        }
        const id = actions.send({ action: action, entity: t.entity, timer: t.id });
        if (id < 0) {
            revert(k);
            failed("Couldn't reach " + t.name);
            return;
        }
        pending = Object.assign({}, pending, { [k]: { id: id, name: t.name } });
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
    readonly property real gap: Theme.px(12)
    // The finished block: the ink (top of the name's capitals to the baseline
    // of "done") sits this far from every edge, 4 px clear of the outline.
    readonly property real blockInset: Theme.pad + Theme.px(4)
    readonly property var heights: ({
        block: 2 * blockInset + Theme.h3[1] + Theme.px(4) + Theme.baselineIn(Theme.text[0], Theme.text[1])
                - Theme.capTop(Theme.h3[0], Theme.h3[1], Theme.sansCap),
        line: Theme.px(44),
        large: Theme.label[1] + Theme.px(8) + Theme.h1[1] + Theme.text[1] + Theme.px(20) + Theme.px(44),
        row: Theme.text[1] + Theme.px(8),
        more: Theme.text[1],
        player: Theme.label[1] + Theme.px(6) + Theme.px(160) + Theme.px(8) + 2 * Theme.h3[1] + Theme.px(2)
                + Theme.text[1] + Theme.px(4) + Theme.px(44),
        strip: Theme.px(44)
    })

    // [{kind: block|line|large|row|more|moredone, t, n, y, h}]
    readonly property var layout: {
        const fin = shownTimers.filter(t => t.status === "finished");
        const run = shownTimers.filter(t => t.status !== "finished");
        const cands = [];
        if (fin.length === 1)
            cands.push({ kind: "block", t: fin[0] });
        else
            fin.slice(0, 2).forEach(t => cands.push({ kind: "line", t: t }));
        if (fin.length > 2)
            cands.push({ kind: "moredone", n: fin.length - 2 });
        run.forEach((t, i) => cands.push({ kind: i === 0 && fin.length === 0 ? "large" : "row", t: t }));
        if (shownMedia.length === 1 && shownTimers.length === 0)
            cands.push({ kind: "player", m: shownMedia[0] });
        else
            shownMedia.forEach(m => cands.push({ kind: "strip", m: m }));

        const out = [];
        let y = 0, left = 0;
        for (let i = 0; i < cands.length; i++) {
            const c = cands[i];
            const last = i === cands.length - 1;
            const reserve = last ? 0 : gap + heights.more;
            let kind = c.kind;
            let h = heights[kind === "moredone" ? "more" : kind];
            const top = out.length ? y + gap : y;
            if (top + h + reserve > height && (kind === "large" || kind === "player")) {    // too tall: a line instead
                kind = kind === "large" ? "row" : "strip"; h = heights[kind];
            }
            if (top + h + reserve > height) {
                left = cands.slice(i).filter(x => x.t ? x.t.status !== "finished" : x.kind === "strip").length;
                break;
            }
            out.push({ kind: kind, t: c.t, m: c.m, n: c.n, y: top, h: h });
            y = top + h;
        }
        if (left > 0)
            out.push({ kind: "more", n: left, y: y + gap, h: heights.more });
        return out;
    }

    Repeater {
        model: panel.layout
        delegate: Item {
            id: slot
            required property var modelData
            readonly property bool isText: modelData.kind === "more" || modelData.kind === "moredone"
            y: modelData.y
            width: panel.width
            height: modelData.h

            Txt {
                visible: slot.isText
                width: parent.width
                text: slot.modelData.n ? "+" + slot.modelData.n + (slot.modelData.kind === "more" ? " more" : " more done") : ""
                color: Theme.grey
            }
            Loader {
                active: !slot.isText
                width: parent.width
                height: parent.height
                sourceComponent: slot.modelData.m ? mediaC : timerC
            }
            Component {
                id: mediaC
                MediaView {
                    m: slot.modelData.m
                    mode: slot.modelData.kind
                    onAction: name => panel.actMedia(slot.modelData.m, name)
                }
            }
            Component {
                id: timerC
                TimerView {
                    t: slot.modelData.t
                    mode: slot.modelData.kind
                    finishedStyle: panel.finishedStyle
                    inset: panel.blockInset
                    onAction: name => panel.act(slot.modelData.t, name)
                }
            }
        }
    }
}
