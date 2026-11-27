import QtQuick
import "Fmt.js" as Fmt

// The dashboard on its 800 x 600 canvas (DESIGN.md, "Layout"):
//
//   16 px padding all round, 32 px between the top columns, 64 px between the
//   cards, 48 px between the top block and the cards
//   top:    [time, date, events] [weather, todo]  [artwork]   three 234.7 px columns
//           [summary, under the first two columns]  [caption]
//   bottom: [heat] [lights] [car] [home]                  four 144 px columns,
//                                                         bottom-aligned
Item {
    id: dash
    required property var d
    required property date now
    required property var art
    required property url artBase
    property bool online: true
    property var lastMessageAt                // JS Date, or undefined before the first message
    property var actions: null                // DataSource-like; see HeatCard
    property int failureMs: 60000
    signal menuRequested()
    signal artTapped()

    width: Theme.canvasWidth
    height: Theme.canvasHeight

    readonly property real col3: (width - 2 * Theme.pad - 2 * Theme.columnGutter) / 3     // 234.7
    readonly property real col4: Theme.cardWidth                                                       // 144, the cards' width
    readonly property real cardsTop: height - Theme.pad - 95                        // 489
    readonly property real topBottom: cardsTop - Theme.cardsGap                     // 441: end of summary and caption

    Masthead {
        id: head
        x: Theme.pad
        y: Theme.pad
        width: 2 * dash.col3 + Theme.columnGutter
        now: dash.now
        onMenuRequested: dash.menuRequested()
    }

    // The event rows and the task rows start at the same y, so the two lists
    // line up row for row. They stop 18 px above the summary, or with no
    // summary at the top block's bottom edge.
    readonly property real listTop: head.y + head.height + 18
    readonly property real listsBottom: summary.text !== "" ? summary.y - 18 : dash.topBottom

    EventList {
        objectName: "events"
        x: Theme.pad
        y: dash.listTop
        width: dash.col3
        height: dash.listsBottom - y
        now: dash.now
        events: dash.d.calendar ? dash.d.calendar.today : []
    }

    Weather {
        id: wx
        objectName: "weather"
        x: Theme.pad + 2 * (dash.col3 + Theme.columnGutter)
        y: Theme.pad
        width: dash.col3
        weather: dash.d.weather
    }

    TodoList {
        objectName: "todo"
        x: Theme.pad + dash.col3 + Theme.columnGutter
        y: dash.listTop - rowsTop
        width: dash.col3
        height: dash.listsBottom - y
        tasks: dash.d.tasks || []
        actions: dash.actions
        onFailed: text => dash.addFailure(text)
    }

    // One or two lines of LLM-written summary, sitting on the caption's last line.
    Txt {
        id: summary
        x: Theme.pad
        width: 2 * dash.col3 + Theme.columnGutter
        boxTop: dash.topBottom - Math.max(1, lineCount) * Theme.para[1]
        wrapMode: Text.Wrap
        maximumLineCount: 2
        elide: Text.ElideRight
        text: dash.d.summary || ""
        font.family: Theme.serif
        font.weight: Font.Medium
        font.pixelSize: Theme.para[0]
        lineBox: Theme.para[1]
    }

    Artwork {
        x: Theme.pad + 2 * (dash.col3 + Theme.columnGutter)
        y: Theme.pad
        width: dash.col3
        height: dash.topBottom - y
        art: dash.art
        base: dash.artBase
        onTapped: dash.artTapped()
    }

    readonly property var offlineRows: {
        if (online)
            return [];
        const known = lastMessageAt instanceof Date && !isNaN(lastMessageAt);
        return [{ icon: "offline", strong: true,
                  text: known ? "Offline since " + Fmt.clock(Fmt.hhmm(lastMessageAt)) : "Offline" }];
    }

    // "Couldn't reach …" rows for failureMs; the same text shares one row.
    property var failures: []                 // [{text, until}]
    function addFailure(text) {
        const until = Date.now() + failureMs;
        const rest = failures.filter(f => f.text !== text);
        failures = rest.concat([{ text: text, until: until }]);
        pruneTimer.restart();
    }
    Timer {
        id: pruneTimer
        interval: Math.max(1, dash.failures.length ? Math.min(...dash.failures.map(f => f.until)) - Date.now() : 1)
        onTriggered: {
            const now = Date.now();
            dash.failures = dash.failures.filter(f => f.until > now);
            if (dash.failures.length)
                restart();
        }
    }
    readonly property var failureRows: failures.map(f => ({ icon: "alert", text: f.text, strong: true }))

    Repeater {
        model: 4
        delegate: CardSlot {
            required property int index
            objectName: "slot" + index
            x: Theme.pad + index * (dash.col4 + Theme.cardGutter)
            y: dash.cardsTop
            card: (dash.d.cards || [])[index]
            actions: dash.actions
            onFailed: text => dash.addFailure(text)
            extraRows: card && card.type === "status" ? dash.offlineRows.concat(dash.failureRows) : []
        }
    }
}
