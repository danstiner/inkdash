import QtQuick
import "Fmt.js" as Fmt

// Column 2, under the summary: TODO, the open tasks with checkboxes. An
// overdue task shows its due date in grey at the right. Tap a task to tick
// it; it leaves the list a moment later. Past the rows that fit, the last row
// reads "+N more".
Item {
    id: list
    required property var tasks       // [{id, title, done, due, overdue}]
    property var actions: null        // DataSource-like: live, send(map), actionResult(id, ok, error)
    property int leaveMs: 2500
    property int confirmTimeoutMs: 15000
    signal failed(string text)

    readonly property real rowsTop: Theme.label[1] + Theme.px(2 + 4)
    readonly property real pitch: Theme.text[1] + Theme.px(4)
    readonly property int maxRows: Math.max(0, Math.floor((height - rowsTop + Theme.px(4)) / pitch))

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
        const open = (list.tasks || []).filter(t => !t.done && !gone[t.id])
            .map(t => ({ kind: "task", id: t.id, title: t.title,
                         due: t.overdue && t.due ? Fmt.shortDate(t.due) : "" }));
        if (open.length <= maxRows)
            return open;
        if (maxRows === 0)
            return [];
        const keep = maxRows - 1;
        return open.slice(0, keep).concat([{ kind: "more", title: "+" + (open.length - keep) + " more" }]);
    }

    SectionLabel { boxTop: 0; text: "Todo" }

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

            Rectangle {
                visible: row.isTask
                y: (Theme.text[1] - height) / 2
                width: Theme.px(14)
                height: Theme.px(14)
                radius: Theme.px(2)
                color: row.isTicked ? Theme.ink : Theme.paper
                border.width: Theme.stroke
                border.color: Theme.ink
                Icon { anchors.centerIn: parent; size: Theme.px(12); name: "check-white"; visible: row.isTicked }
            }
            Txt {
                id: due
                objectName: "due"
                visible: text !== ""
                x: row.width - width
                boxTop: 0
                text: row.modelData.due || ""
                color: Theme.grey
            }
            Txt {
                objectName: "title"
                x: Theme.px(14 + 10)
                width: (due.visible ? due.x - Theme.px(10) : row.width) - x
                boxTop: 0
                elide: Text.ElideRight
                text: row.modelData.title
                color: row.isTask ? Theme.ink : Theme.grey
            }
            MouseArea {
                enabled: row.isTask
                y: -Theme.px(2)
                width: row.width
                height: list.pitch
                onClicked: list.toggle(row.modelData.id)
            }
        }
    }
}
