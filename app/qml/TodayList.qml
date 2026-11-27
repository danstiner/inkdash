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
    }

    function toggle(id) {
        const t = Object.assign({}, ticked);
        if (t[id]) delete t[id]; else t[id] = true;
        ticked = t;
        hideTimer.restart();
    }
    Timer {
        id: hideTimer
        interval: 2500
        onTriggered: list.gone = Object.assign({}, list.gone, list.ticked)
    }

    readonly property var rows: {
        const nowMins = Fmt.minsOf(now);
        const all = list.events || [];
        // All-day events: untimed, never bold, never dropped.
        const allDayRows = all.filter(e => e.allDay)
                              .map(e => ({ kind: "event", time: "", title: e.title, bold: false, over: false }));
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
                x: 44.8 + 10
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
