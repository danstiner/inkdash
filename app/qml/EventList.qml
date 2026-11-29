import QtQuick
import "Fmt.js" as Fmt

// Column 1, under the summary: a "Today" label, then today's events. All-day
// events come first, their titles at the left edge; timed events follow with
// their start time. An 18 px gap separates the two kinds, and only when both
// are listed. No event is bold: marking the next one would redraw the list
// every time an event starts. When rows run out, events that are over go first.
//
// A day with nothing on it (once the calendar has loaded) reads "Nothing
// scheduled" where the first row goes, and a short quote with its author
// sits at the list's bottom, clear of it, or not at all when it won't fit.
Item {
    id: list
    required property var events      // [{start, end, title}] or [{title, allDay: true}]
    required property date now
    property bool loaded: false       // the calendar has data: without it (offline before the first push) no empty-day text

    readonly property real rowsTop: Theme.label[1] + Theme.px(2 + 4)      // as in TodoList: the labels and first rows share a y (the 18 px gap shifts the timed rows)
    readonly property real pitch: Theme.text[1] + Theme.px(4)
    // The time column is as wide as the widest time listed, then a 10 px gap.
    readonly property real timeWidth: Math.ceil(Math.max(0, ...rows.filter(r => !r.allDay).map(r => fm.advanceWidth(r.time))))
    FontMetrics { id: fm; font.family: Theme.sans; font.pixelSize: Theme.text[0] }
    readonly property int maxRows: Math.max(0, Math.floor((height - rowsTop + Theme.px(4)) / pitch))
    readonly property real groupGap: Theme.px(18)      // between the all-day events and the timed ones
    readonly property int allDayCount: rows.filter(r => r.allDay).length

    readonly property var rows: {
        const nowMins = Fmt.minsOf(now);
        const all = list.events || [];
        const allDayRows = all.filter(e => e.allDay)
                              .map(e => ({ allDay: true, time: "", title: e.title, over: false }));
        const timed = all.filter(e => !e.allDay).slice().sort((a, b) => Fmt.mins(a.start) - Fmt.mins(b.start));
        let timedRows = timed.map(e => ({ allDay: false, time: Fmt.clock(e.start), title: e.title,
                                          over: Fmt.mins(e.end || e.start) <= nowMins }));
        // With both kinds, the gap between them costs room.
        const fit = allDayRows.length && timedRows.length
                  ? Math.max(0, Math.floor((height - rowsTop + Theme.px(4) - groupGap) / pitch)) : maxRows;
        // Too many rows: drop the earliest timed events that are already over.
        let excess = allDayRows.length + timedRows.length - fit;
        timedRows = timedRows.filter(r => {
            if (excess > 0 && r.over) { excess--; return false; }
            return true;
        });
        return allDayRows.concat(timedRows).slice(0, fit);
    }

    SectionLabel { objectName: "label"; boxTop: 0; text: "Today" }

    Repeater {
        model: list.rows
        delegate: Item {
            id: row
            required property var modelData
            required property int index
            objectName: "row" + index
            y: list.rowsTop + index * list.pitch + (list.allDayCount && !row.modelData.allDay ? list.groupGap : 0)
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
                x: row.modelData.allDay ? 0 : list.timeWidth + Theme.px(10)
                width: row.width - x
                boxTop: 0
                elide: Text.ElideRight
                text: row.modelData.title
            }
        }
    }

    // ---- an empty day
    readonly property bool empty: loaded && (events || []).length === 0
    // Public domain, one a day: picked by the date alone, so the minute clock
    // doesn't redraw it (an int only notifies when it changes).
    readonly property var quotes: [
        ["Nothing is worth more than this day.", "Goethe"],
        ["Very little is needed to make a happy life.", "Marcus Aurelius"],
        ["Adopt the pace of nature: her secret is patience.", "Emerson"],
        ["Our life is frittered away by detail. Simplify, simplify.", "Thoreau"],
        ["Rest is not idleness.", "John Lubbock"],
        ["To do nothing is sometimes a good remedy.", "Hippocrates"],
        ["Leisure is the mother of philosophy.", "Hobbes"],
        ["Write it on your heart that every day is the best day in the year.", "Emerson"],
        ["Nothing will come of nothing.", "Shakespeare"],
        ["The bow too tensely strung is easily broken.", "Publilius Syrus"]
    ]
    readonly property int dayOfYear: Fmt.dayOfYear(now)
    readonly property var quote: quotes[dayOfYear % quotes.length]

    // Sans 14 grey, its capitals level with TODO's first row.
    Txt {
        id: nothing
        objectName: "nothing"
        visible: list.empty
        boxTop: list.rowsTop + Theme.capTop(Theme.text[0], Theme.text[1], Theme.sansCap)
                - Theme.capTop(Theme.label[0], Theme.label[1], Theme.sansCap)
        width: list.width
        elide: Text.ElideRight
        font.pixelSize: Theme.label[0]
        lineBox: Theme.label[1]
        color: Theme.grey
        text: "Nothing scheduled"
    }
    // The quote (serif 16 grey, upright: the serif has no italic) and "— Author"
    // (sans 14 grey) 6 px under it. The author's baseline sits where a 16 px
    // line ending at the list's bottom has its own, level with the artwork's
    // credit. Shown only with 24 px or more between "Nothing scheduled" and the quote.
    readonly property real authorTop: height - Theme.text[1] + Theme.baselineIn(Theme.text[0], Theme.text[1])
                                      - Theme.baselineIn(Theme.label[0], Theme.label[1])
    readonly property real quoteTop: authorTop - Theme.px(6) - quoteText.lineCount * quoteText.lineBox
    readonly property bool quoteFits: quoteTop + Theme.capTop(Theme.text[0], Theme.text[1], Theme.serifCap)
                                      - (nothing.boxTop + Theme.baselineIn(Theme.label[0], Theme.label[1])) >= Theme.px(24)
    Txt {
        id: quoteText
        objectName: "quote"
        visible: list.empty && list.quoteFits
        boxTop: list.quoteTop
        width: list.width
        wrapMode: Text.WordWrap
        maximumLineCount: 4
        elide: Text.ElideRight
        font.family: Theme.serif
        font.weight: Font.Medium
        lineBox: Theme.text[1]
        color: Theme.grey
        text: "“" + list.quote[0] + "”"
    }
    Txt {
        objectName: "author"
        visible: quoteText.visible
        boxTop: list.authorTop
        width: list.width
        elide: Text.ElideRight
        font.pixelSize: Theme.label[0]
        lineBox: Theme.label[1]
        color: Theme.grey
        text: "— " + list.quote[1]
    }
}
