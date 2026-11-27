import QtQuick
import "Fmt.js" as Fmt

// Column 1, under the date: today's events, with no label. All-day events come
// first, their titles at the left edge; timed events follow with their start
// time, the next one to start in bold. When rows run out, events that are
// over go first.
Item {
    id: list
    required property var events      // [{start, end, title}] or [{title, allDay: true}]
    required property date now

    readonly property real pitch: Theme.text[1] + 4
    readonly property int maxRows: Math.max(0, Math.floor((height + 4) / pitch))

    readonly property var rows: {
        const nowMins = Fmt.minsOf(now);
        const all = list.events || [];
        const allDayRows = all.filter(e => e.allDay)
                              .map(e => ({ allDay: true, time: "", title: e.title, bold: false, over: false }));
        const timed = all.filter(e => !e.allDay).slice().sort((a, b) => Fmt.mins(a.start) - Fmt.mins(b.start));
        const next = timed.findIndex(e => Fmt.mins(e.start) > nowMins);
        let timedRows = timed.map((e, i) => ({ allDay: false, time: Fmt.clock(e.start), title: e.title,
                                               bold: i === next, over: Fmt.mins(e.end || e.start) <= nowMins }));
        // Too many rows: drop the earliest timed events that are already over.
        let excess = allDayRows.length + timedRows.length - maxRows;
        timedRows = timedRows.filter(r => {
            if (excess > 0 && r.over) { excess--; return false; }
            return true;
        });
        return allDayRows.concat(timedRows).slice(0, maxRows);
    }

    Repeater {
        model: list.rows
        delegate: Item {
            id: row
            required property var modelData
            required property int index
            objectName: "row" + index
            y: index * list.pitch
            width: list.width
            height: Theme.text[1]

            Txt {
                visible: !row.modelData.allDay
                boxTop: 0
                text: row.modelData.time
                color: Theme.grey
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
        }
    }
}
