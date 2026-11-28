import QtQuick
import "Fmt.js" as Fmt

// Column 3 while something is active: voice timers (media joins them later).
// Finished timers come first as inverted blocks; the soonest running timer is
// large with its buttons unless a finished one shows; the rest are one-line
// rows; what doesn't fit is counted in a last "+N more".
//
// Taps show at once and settle when the add-on confirms (light.set pattern):
// a dismissed or cancelled timer is hidden, "+1 min" moves the finish time;
// failure or no confirmation within confirmTimeoutMs puts it back.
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

    readonly property bool active: shownTimers.length > 0

    function key(t) { return t.entity + "|" + t.id; }
    function sig(t) { return t.finishesAt + "/" + t.remaining; }

    // Local, not yet confirmed: hidden timers, extra seconds added, and the
    // sent action per timer ({id, name}).
    property var hidden: ({})
    property var added: ({})
    property var seen: ({})
    property var pending: ({})

    readonly property var shownTimers: {
        const list = (activity && activity.timers) || [];
        const nowMs = now.getTime();
        return list.filter(t => !hidden[key(t)]).map(t => {
            const extra = (added[key(t)] || 0) * 1000;
            const paused = t.status === "paused";
            const finish = paused ? null : houseTime(Date.parse(t.finishesAt) + extra);
            let left = 0;
            if (paused) left = (t.remaining || 0) * 1000 + extra;
            else if (t.status !== "finished") left = finish.getTime() - nowMs;
            return {
                key: key(t), entity: t.entity, id: t.id, name: t.name, status: t.status,
                minutes: Fmt.minutesLeft(left),
                doneText: finish ? Fmt.doneAt(finish) : ""
            };
        });
    }

    // Drop local state the add-on has caught up with.
    onActivityChanged: {
        const byKey = {};
        ((activity && activity.timers) || []).forEach(t => byKey[key(t)] = t);
        const h = Object.assign({}, hidden), a = Object.assign({}, added),
              s = Object.assign({}, seen), p = Object.assign({}, pending);
        for (const k in h)
            if (!byKey[k]) { delete h[k]; delete p[k]; }
        for (const k in a)
            if (!byKey[k] || sig(byKey[k]) !== s[k]) { delete a[k]; delete s[k]; delete p[k]; }
        hidden = h; added = a; seen = s; pending = p;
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
        const h = Object.assign({}, hidden), a = Object.assign({}, added),
              s = Object.assign({}, seen), p = Object.assign({}, pending);
        delete h[k]; delete a[k]; delete s[k]; delete p[k];
        hidden = h; added = a; seen = s; pending = p;
    }
    function act(t, action) {
        const k = t.key, raw = rawTimer(k);
        if (!raw || !(actions && actions.live)) return;      // nothing can reach Home Assistant: ignore
        if (action === "timer.add") {
            added = Object.assign({}, added, { [k]: (added[k] || 0) + 60 });
            seen = Object.assign({}, seen, { [k]: sig(raw) });
        } else {
            hidden = Object.assign({}, hidden, { [k]: true });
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
        more: Theme.text[1]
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

        const out = [];
        let y = 0, left = 0;
        for (let i = 0; i < cands.length; i++) {
            const c = cands[i];
            const last = i === cands.length - 1;
            const reserve = last ? 0 : gap + heights.more;
            let kind = c.kind;
            let h = heights[kind === "moredone" ? "more" : kind];
            const top = out.length ? y + gap : y;
            if (top + h + reserve > height && kind === "large") {    // too tall: a line instead
                kind = "row"; h = heights.row;
            }
            if (top + h + reserve > height) {
                left = cands.slice(i).filter(x => x.t && x.t.status !== "finished").length;
                break;
            }
            out.push({ kind: kind, t: c.t, n: c.n, y: top, h: h });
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
                sourceComponent: TimerView {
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
