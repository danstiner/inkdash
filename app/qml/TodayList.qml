import QtQuick
import "Fmt.js" as Fmt

// Column 2: today's timed events (the next one to start in bold), then the
// open to-dos with checkboxes. Tap a to-do to tick it; it leaves the list a
// moment later. When rows run out, events that are over go first.
Item {
    id: list
    required property var events      // [{start, end, title}]
    required property var tasks       // [{id, title, done}]
    required property date now
    property var actions: null        // DataSource-like: live, send(map), actionResult(id, ok, error)
    property int leaveMs: 2500
    property int confirmTimeoutMs: 15000
    signal failed(string text)

    readonly property real rowsTop: Theme.label[1] + 2 + 4
    readonly property real pitch: Theme.text[1] + 4
    readonly property int maxRows: Math.max(0, Math.floor((height - rowsTop + 4) / pitch))

    // Local tick state until a bridge writes it back (todo.update_item).
    property var ticked: ({})
    property var gone: ({})
    // A push forgets only the tasks that are no longer listed.
    onTasksChanged: {
        const ids = {};
        for (const t of (tasks || [])) ids[t.id] = true;
        const keep = m => {
            const out = {};
            for (const id in m) if (ids[id]) out[id] = m[id];
            return out;
        };
        ticked = keep(ticked);
        gone = keep(gone);
        pending = keep(pending);      // a task that left the list was completed
        if (Object.keys(pending).length === 0)
            confirmTimer.stop();
    }

    // Sent to Todoist and still listed: task id -> action id.
    property var pending: ({})
    function unhide(id) {
        const t = Object.assign({}, ticked), g = Object.assign({}, gone), p = Object.assign({}, pending);
        delete t[id]; delete g[id]; delete p[id];
        ticked = t; gone = g; pending = p;
    }

    function toggle(id) {
        const t = Object.assign({}, ticked);
        if (t[id]) delete t[id]; else t[id] = true;
        ticked = t;
        hideTimer.restart();
    }
    Timer {
        id: hideTimer
        interval: list.leaveMs
        onTriggered: {
            const fresh = Object.keys(list.ticked).filter(id => !list.gone[id]);
            list.gone = Object.assign({}, list.gone, list.ticked);
            if (!(list.actions && list.actions.live))
                return;
            for (const id of fresh) {
                const req = list.actions.send({ action: "todo.complete", task: id });
                if (req < 0) {
                    list.unhide(id);
                    list.failed("Couldn't reach Todoist");
                } else {
                    list.pending = Object.assign({}, list.pending, { [id]: req });
                    confirmTimer.restart();
                }
            }
        }
    }
    Timer {
        id: confirmTimer
        interval: list.confirmTimeoutMs
        onTriggered: {
            for (const id of Object.keys(list.pending))
                list.unhide(id);
        }
    }
    Connections {
        target: list.actions
        ignoreUnknownSignals: true
        function onActionResult(req, ok, error) {
            if (ok)
                return;
            for (const id in list.pending) {
                if (list.pending[id] === req) {
                    list.unhide(id);
                    list.failed("Couldn't reach Todoist");
                    return;
                }
            }
        }
    }

    readonly property var rows: {
        const nowMins = Fmt.minsOf(now);
        const all = list.events || [];
        // All-day events: untimed (the title starts at the left edge), never
        // bold, never dropped.
        const allDayRows = all.filter(e => e.allDay)
                              .map(e => ({ kind: "event", allDay: true, time: "", title: e.title,
                                           bold: false, over: false }));
        const timed = all.filter(e => !e.allDay).slice().sort((a, b) => Fmt.mins(a.start) - Fmt.mins(b.start));
        const next = timed.findIndex(e => Fmt.mins(e.start) > nowMins);
        let evRows = timed.map((e, i) => ({ kind: "event", time: Fmt.clock(e.start), title: e.title,
                                            bold: i === next, over: Fmt.mins(e.end || e.start) <= nowMins }));
        const taskRows = (list.tasks || []).filter(t => !t.done && !gone[t.id])
                                           .map(t => ({ kind: "task", id: t.id, title: t.title }));
        // Too many rows: drop the earliest timed events that are already over.
        let excess = allDayRows.length + evRows.length + taskRows.length - maxRows;
        evRows = evRows.filter(r => {
            if (excess > 0 && r.over) { excess--; return false; }
            return true;
        });
        return allDayRows.concat(evRows, taskRows).slice(0, maxRows);
    }

    SectionLabel { boxTop: 0; text: "Today" }

    Repeater {
        model: list.rows
        delegate: Item {
            id: row
            required property var modelData
            required property int index
            objectName: "row" + index
            y: list.rowsTop + index * list.pitch
            width: list.width
            height: Theme.text[1]
            readonly property bool isTask: modelData.kind === "task"
            readonly property bool isTicked: isTask && !!list.ticked[modelData.id]

            Txt {
                visible: !row.isTask
                boxTop: 0
                text: row.modelData.time || ""
                color: Theme.grey
            }
            Rectangle {
                visible: row.isTask
                y: (Theme.text[1] - height) / 2
                width: 14
                height: 14
                radius: 2
                color: row.isTicked ? Theme.ink : Theme.paper
                border.width: Theme.stroke
                border.color: Theme.ink
                Icon { anchors.centerIn: parent; size: 12; name: "check-white"; visible: row.isTicked }
            }
            Txt {
                objectName: "title"
                x: row.modelData.allDay ? 0 : 44.8 + 10
                width: row.width - x
                boxTop: 0
                elide: Text.ElideRight
                text: row.modelData.title
                font.weight: row.modelData.bold ? Font.Bold : Font.Normal
            }
            MouseArea {
                enabled: row.isTask
                y: -2
                width: row.width
                height: list.pitch
                onClicked: list.toggle(row.modelData.id)
            }
        }
    }
}
