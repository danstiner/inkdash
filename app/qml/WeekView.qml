import QtQuick
import "Fmt.js" as Fmt
import "Week.js" as Week

// The three-day calendar, full screen (docs/superpowers/specs/2026-11-29-week-calendar-design.md,
// "Layout"; 16 px padding, no title, no clock):
//
//         [Sun 29          ] [Mon 30          ] [Tue 1 Dec        ]  ×    day headers, today bold
//         [all-day band: at most 2 rows, "+N more"                ]
//   7 am  ─────────────────────────────────────────────────────────       one hour range for all
//         ▌Long run 7:30–8 am ░░░░░░                                       three, events as grey boxes
//   8 am  ─────────────────────────────────────────────────────────       with a left bar
//
// The hour gutter runs x 16 to 59, then three equal columns 6 px apart. It
// redraws only when `days` or `nowQuarter` change, so the e-ink panel stays
// calm: the now line moves on the quarter hour, not with the minute.
Rectangle {
    id: view
    property var days: []                 // calendar.days: [{date: "YYYY-MM-DD", events}], today first
    required property date nowQuarter     // the wall clock snapped to :00/:15/:30/:45
    required property date todayDate      // today's date: its column gets the now line and bold header
    signal closed()

    color: Theme.paper

    readonly property int columns: 3
    readonly property var shownDays: (days || []).slice(0, columns)
    readonly property string todayIso: Week.isoDate(todayDate)
    readonly property int todayColumn: shownDays.findIndex(d => d.date === todayIso)
    readonly property int nowMins: Fmt.minsOf(nowQuarter)

    // ---- columns
    readonly property real gridX: Theme.px(59)
    readonly property real gridRight: width - Theme.pad
    readonly property real colGap: Theme.px(6)
    readonly property real colW: Math.floor((gridRight - gridX - (columns - 1) * colGap) / columns)    // 237.6
    function colX(i) { return gridX + i * (colW + colGap); }

    // ---- top row: the day headers and the ×
    readonly property real dayTop: Theme.pad
    readonly property real dayCapMid: dayTop + Theme.capTop(Theme.text[0], Theme.text[1], Theme.sansCap) + Theme.sansCap * Theme.text[0] / 2
    readonly property real dayBaseline: dayTop + Theme.baselineIn(Theme.text[0], Theme.text[1])
    IconButton {
        id: close
        objectName: "close"
        // The icon's right edge on the padding, centred on the headers' capitals.
        x: view.width - Theme.pad - width + (width - Theme.px(24)) / 2
        y: Math.round(view.dayCapMid - height / 2)
        iconName: "close-grey"
        onClicked: view.closed()
    }
    Repeater {
        model: view.shownDays
        delegate: Txt {
            required property var modelData
            required property int index
            objectName: "dayHeader" + index
            readonly property bool today: index === view.todayColumn
            x: view.colX(index)
            width: Math.min(view.colW, close.x - x)
            boxTop: view.dayTop
            elide: Text.ElideRight
            font.bold: today
            color: today ? Theme.ink : Theme.grey
            text: Week.dayLabel(modelData.date)
        }
    }

    // ---- all-day band
    readonly property int maxRows: 2
    readonly property real rowH: Theme.px(20)
    readonly property real rowGap: Theme.px(4)
    readonly property real bandTop: dayBaseline + Theme.px(10)
    readonly property var allDay: Week.allDayRows(shownDays, maxRows)
    readonly property real bandH: allDay.rows ? allDay.rows * rowH + (allDay.rows - 1) * rowGap : 0
    // A label line's box top that centres its capitals in a row `h` tall.
    function rowTextTop(h) { return (h - Theme.sansCap * Theme.label[0]) / 2 - Theme.capTop(Theme.label[0], Theme.label[1], Theme.sansCap); }
    Repeater {
        model: view.allDay.bars
        delegate: Rectangle {
            required property var modelData
            readonly property var bar: modelData
            objectName: "allDay"
            x: view.colX(bar.firstDay)
            y: view.bandTop + bar.row * (view.rowH + view.rowGap)
            width: view.colX(bar.lastDay) + view.colW - x
            height: view.rowH
            color: Theme.ground
            Txt {
                x: Theme.px(5)
                width: parent.width - Theme.px(10)
                boxTop: view.rowTextTop(parent.height)
                lineBox: Theme.label[1]
                font.pixelSize: Theme.label[0]
                elide: Text.ElideRight
                text: parent.bar.title
            }
        }
    }
    Repeater {
        model: view.allDay.more
        delegate: Txt {
            required property int modelData
            required property int index
            objectName: "allDayMore"
            visible: modelData > 0
            x: view.colX(index) + Theme.px(5)
            boxTop: view.bandTop + (view.maxRows - 1) * (view.rowH + view.rowGap) + view.rowTextTop(view.rowH)
            lineBox: Theme.label[1]
            font.pixelSize: Theme.label[0]
            color: Theme.grey
            text: "+" + modelData + " more"
        }
    }

    // ---- timed grid: hour rules from startHour to endHour, to the bottom padding
    readonly property var hours: Week.hourRange(shownDays)
    readonly property int startHour: hours.start
    readonly property int endHour: hours.end
    readonly property real gridTop: (allDay.rows ? bandTop + bandH : dayBaseline) + Theme.px(14)
    readonly property real gridBottom: height - Theme.pad - Theme.px(6)     // room for the last label's lower half
    readonly property real pph: (gridBottom - gridTop) / (endHour - startHour)
    function yOf(mins) { return Math.round(gridTop + (mins / 60 - startHour) * pph); }
    function clampY(y) { return Math.max(gridTop, Math.min(gridBottom, y)); }
    function hourLabel(h) { return h === 12 ? "noon" : ((h % 12) || 12) + (h < 12 || h === 24 ? "\u202fam" : "\u202fpm"); }
    Repeater {
        model: view.endHour - view.startHour + 1
        delegate: Item {
            required property int index
            readonly property real ry: view.yOf((view.startHour + index) * 60)
            Rectangle {
                objectName: "hourRule"
                x: view.gridX
                y: parent.ry - height / 2
                width: view.colX(view.columns - 1) + view.colW - view.gridX     // to the last column's edge: no nub past a box there
                height: Theme.stroke
                color: Theme.track
            }
            Txt {
                objectName: "hourLabel"
                x: Math.round(view.gridX - Theme.px(8) - width)
                boxTop: parent.ry - Theme.sansCap * Theme.label[0] / 2 - Theme.capTop(Theme.label[0], Theme.label[1], Theme.sansCap)
                lineBox: Theme.label[1]
                font.pixelSize: Theme.label[0]
                color: Theme.grey
                text: view.hourLabel(view.startHour + index)
            }
        }
    }

    // ---- events: each a box in its lane, [{entry (Week.lanes), date, x, y, w, h, openTop, openBottom}].
    // The true length, at least one text line (oneLine: the title's capitals
    // capPad under the top, its descenders and the 2 px gap inside), but never
    // into the next box below. A part before the first hour (only ever one
    // continued from the day before) sits one line tall at the grid's top.
    // Week.lanes packs with the same minimum, so a short event and one
    // starting within its line go side by side.
    readonly property real oneLine: Theme.px(22)
    readonly property real laneGap: Theme.px(3)
    readonly property var boxes: {
        const out = [];
        shownDays.forEach((day, col) => {
            const placed = Week.lanes(day.events, startHour * 60, Math.ceil(oneLine / pph * 60)).map(entry => {
                const laneW = (colW - (entry.lanes - 1) * laneGap) / entry.lanes;
                const s = Week.startOf(entry.event), e = Week.endOf(entry.event);
                const y = clampY(yOf(s)), trueH = clampY(yOf(e)) - y;
                const x = Math.round(colX(col) + entry.lane * (laneW + laneGap));
                return { entry: entry, date: day.date, x: x, y: y, w: Math.round(colX(col) + entry.lane * (laneW + laneGap) + laneW) - x,
                         h: Math.max(trueH, oneLine),
                         openTop: !!entry.event.from, openBottom: !!entry.event.until || yOf(e) > gridBottom };
            });
            for (const b of placed) {
                for (const o of placed)
                    if (o.y > b.y && o.x < b.x + b.w && b.x < o.x + o.w) b.h = Math.min(b.h, o.y - b.y);
                b.h = Math.min(b.h, gridBottom - b.y);
                out.push(b);
            }
        });
        return out;
    }
    readonly property real capPad: Theme.px(4)                              // box top to the title's capitals
    readonly property real lineInk: Theme.sansCap * Theme.label[0] + Theme.px(4)   // capitals and descenders
    readonly property real textInset: Theme.px(7)
    readonly property real textEnd: Theme.px(4)                             // the text stops this short of the box's right edge
    FontMetrics { id: labelFm; font.family: Theme.sans; font.pixelSize: Theme.label[0] }
    function textW(s) { return labelFm.advanceWidth(s); }
    // The fonts' ↓ is CJK width with its own side room: no spaces around it.
    function shownTime(e, date) { return Week.timeText(e, date).replace(" ↓ ", "↓"); }

    // An event: a box filled Theme.ground across its lane, its length (2 px
    // short of the next box; open at a clipped end: to the grid's edge, no
    // gap), hiding the hour rules under it; a 3 px bar down its left (grey
    // once past); the title on the fill, and the time in grey: after the title
    // when both fit on the line, else on a line of its own when the box is
    // tall enough, else just the start after the title, else none. Titles wrap
    // at spaces in tall boxes and elide in short ones. A "+N" is the same box.
    Repeater {
        model: view.boxes
        delegate: Item {
            id: box
            required property var modelData
            readonly property var entry: modelData.entry
            readonly property var event: entry.event
            readonly property bool openTop: modelData.openTop
            readonly property bool openBottom: modelData.openBottom
            readonly property bool past: Week.isPast(event, modelData.date, view.todayIso, view.nowMins)
            readonly property color fg: past ? Theme.grey : Theme.ink
            objectName: "event"
            // Earlier boxes over later ones: a short one's descenders stay over the next one's fill.
            z: 2 - modelData.y / view.height
            x: modelData.x
            y: modelData.y
            width: modelData.w
            height: modelData.h

            readonly property real clearBelow: openBottom ? 0 : Theme.px(2)
            readonly property int lines: 1 + Math.max(0, Math.floor((height - view.capPad - view.lineInk - Theme.px(3)) / Theme.label[1]))
            readonly property real textRoom: width - view.textInset - view.textEnd
            readonly property string time: entry.more ? "" : view.shownTime(event, modelData.date)
            readonly property string at: entry.more ? "" : Week.startText(event)
            readonly property bool wordsFit: String(event.title).split(" ").every(w => view.textW(w) <= textRoom)
            readonly property string after: !time ? ""
                : view.textW(event.title + "  " + time) <= textRoom ? time
                : lines < 2 && at && view.textW(event.title + "  " + at) <= textRoom ? at : ""
            readonly property bool timeLine: !after && lines >= 2 && !!time
            readonly property real firstCapTop: Math.min(view.capPad, (height - clearBelow - Theme.sansCap * Theme.label[0]) / 2)

            Rectangle {
                objectName: "fill"
                width: box.width
                height: box.height - box.clearBelow
                color: Theme.ground
            }
            Rectangle {
                objectName: "bar"
                width: Theme.px(3)
                height: box.height - box.clearBelow
                color: box.fg
            }
            Txt {
                id: title
                objectName: "title"
                x: view.textInset
                width: box.textRoom
                boxTop: box.firstCapTop - Theme.capTop(Theme.label[0], Theme.label[1], Theme.sansCap)
                lineBox: Theme.label[1]
                font.pixelSize: Theme.label[0]
                // Wraps only at spaces: a word wider than the lane keeps the title to one elided line.
                maximumLineCount: box.wordsFit ? Math.max(1, box.lines - (box.timeLine ? 1 : 0)) : 1
                wrapMode: maximumLineCount > 1 ? Text.WordWrap : Text.NoWrap
                elide: Text.ElideRight
                color: box.fg
                text: box.event.title
            }
            Txt {
                objectName: "after"
                visible: !!box.after
                x: title.x + view.textW(box.event.title + "  ")
                boxTop: title.boxTop
                lineBox: Theme.label[1]
                font.pixelSize: Theme.label[0]
                color: Theme.grey
                text: box.after
            }
            Txt {
                id: timeLine
                objectName: "timeLine"
                visible: box.timeLine
                x: title.x
                width: title.width
                boxTop: title.boxTop + title.lineCount * Theme.label[1]
                lineBox: Theme.label[1]
                font.pixelSize: Theme.label[0]
                elide: Text.ElideRight
                color: Theme.grey
                text: box.time
            }
        }
    }

    // ---- now line: 2 px ink across today's column, a dot at its left, at the quarter hour.
    readonly property real nowY: yOf(nowMins)
    Rectangle {
        objectName: "nowLine"
        z: 3
        visible: view.todayColumn >= 0 && view.nowMins >= view.startHour * 60 && view.nowMins <= view.endHour * 60
        x: view.colX(Math.max(0, view.todayColumn))
        y: view.nowY - height / 2
        width: view.colW
        height: Theme.px(2)
        color: Theme.ink
        Rectangle {
            objectName: "nowDot"
            width: Theme.px(8)
            height: width
            radius: width / 2
            x: -width / 2
            y: (parent.height - height) / 2
            color: Theme.ink
        }
    }
}
