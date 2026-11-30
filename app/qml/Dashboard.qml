import QtQuick
import "Fmt.js" as Fmt
import "Week.js" as Week

// The dashboard on its 800 x 600 canvas (DESIGN.md, "Layout"):
//
//   16 px padding all round, 32 px between the columns, 64 px between the
//   cards, 32 px between the top block and the cards
//
//   [time, date          ] [weather]      header across columns 1-2; weather in column 3
//   [summary (2 lines)   ] [artwork]      summary and art start together
//   [TODAY ] [TODO       ] [artwork]      lists under the summary, art to the same bottom
//   [heat] [actions] [car] [home]          four 144 px cards, bottom-aligned
//
// While the data has `cooking`, the recipe card or the picker takes columns
// 1-2 and column 3 becomes the side column (CookingView): the time, the date,
// the recipe's photo, this same activity panel and the Home card. Everything
// else is hidden. A tap switches views at once (CookingNav), before the add-on
// answers. Opening, switching and closing do a full refresh; the add-on's data
// filling in a view already shown doesn't.
//
// A tap on TODAY opens the three-day calendar (WeekView) over everything; its
// x, 15 minutes without a tap, or a timer finishing closes it. That state is
// the tablet's own, and opening and closing do a full refresh. The dashboard
// is hidden under it, so nothing redraws there. It and the cooking view never
// show together.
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
    property int batteryStep: 0                 // 0 hides the header's battery icon
    property bool batteryLow: false
    property bool batteryCharging: false
    property int cookingTimeoutMs: 35000        // the add-on allows cooking actions 30 s
    property var houseTime: ms => new Date(ms)  // ms -> Date whose local fields read the house's clock
    property var policy: null                   // RefreshPolicy, for refreshSoon()
    property int weekIdleMs: 15 * 60000         // the calendar view closes itself after this long without a tap
    signal menuRequested()
    signal artTapped()

    width: Theme.canvasWidth
    height: Theme.canvasHeight

    readonly property real col3: Math.floor((width - 2 * Theme.pad - 2 * Theme.columnGutter) / 3)       // 234.7
    readonly property real cardsTop: height - Theme.pad - Theme.px(95)                                // 489
    readonly property real topBottom: cardsTop - Theme.cardsGap                             // 457: the lists and the caption end here
    readonly property real col3X: Theme.pad + 2 * (col3 + Theme.columnGutter)                  // 549.3

    CookingNav {
        id: nav
        cooking: (dash.d && dash.d.cooking) || null
        actions: dash.actions
        timeoutMs: dash.cookingTimeoutMs
        onFailed: text => dash.addFailure(text)
    }
    readonly property var shownCooking: nav.shown
    readonly property bool cooking: !!shownCooking
    // "picker" or "recipe" while cooking: a change of view redraws the whole frame.
    readonly property string cookingKey: cooking ? "open:" + (shownCooking.view || "") : ""
    onCookingKeyChanged: policy && policy.refreshSoon()

    // ---- the calendar view
    property bool weekOpen: false
    function openWeek() {
        if (weekOpen || cooking)
            return;
        weekOpen = true;
        weekFinished = finishedTimers;
        weekIdle.restart();
        policy && policy.refreshSoon();
    }
    function closeWeek() {
        if (!weekOpen)
            return;
        weekOpen = false;
        weekIdle.stop();
        policy && policy.refreshSoon();
    }
    // Opening cooking closes it; the cooking view's own refresh covers both.
    onCookingChanged: if (cooking && weekOpen) {
        weekOpen = false;
        weekIdle.stop();
    }
    // A timer that finishes closes it, so the finished row isn't hidden; one
    // already finished when it opened doesn't.
    readonly property var finishedTimers: ((d && d.activity && d.activity.timers) || [])
        .filter(t => t.status === "finished").map(t => t.entity + "|" + t.id)
    property var weekFinished: []             // finishedTimers as last seen while open
    onFinishedTimersChanged: {
        if (!weekOpen)
            return;
        const fresh = finishedTimers.some(k => weekFinished.indexOf(k) < 0);
        weekFinished = finishedTimers;
        if (fresh)
            closeWeek();
    }
    Timer {
        id: weekIdle
        interval: dash.weekIdleMs
        onTriggered: dash.closeWeek()
    }
    // The wall clock snapped to :00/:15/:30/:45. A number, so a bound view
    // sees a change only when the quarter does, not every minute.
    readonly property real quarterMs: new Date(now.getFullYear(), now.getMonth(), now.getDate(),
                                               now.getHours(), Math.floor(now.getMinutes() / 15) * 15).getTime()
    readonly property date nowQuarter: new Date(quarterMs)
    readonly property var weekDays: {
        const c = d.calendar;
        if (c && c.days && c.days.length)
            return c.days;
        return [{ date: Week.isoDate(nowQuarter), events: (c && c.today) || [] }];
    }

    Masthead {
        id: head
        objectName: "masthead"
        visible: !dash.cooking && !dash.weekOpen
        x: Theme.pad
        y: Theme.pad
        width: 2 * dash.col3 + Theme.columnGutter
        now: dash.now
        batteryStep: dash.batteryStep
        batteryLow: dash.batteryLow
        batteryCharging: dash.batteryCharging
        onMenuRequested: dash.menuRequested()
    }

    // The summary and the art start 32 px under the weather. The lists start
    // below room for two summary lines, so they stay put however long it is.
    readonly property real summaryTop: wx.y + wx.height + Theme.headerGap          // 114.4
    readonly property real listTop: summaryTop + 3 * Theme.para[1] + Theme.px(24)           // 214

    EventList {
        objectName: "events"
        visible: !dash.cooking && !dash.weekOpen
        x: Theme.pad
        y: dash.listTop
        width: dash.col3
        height: dash.topBottom - y
        now: dash.now
        events: dash.d.calendar ? dash.d.calendar.today : []
        loaded: !!(dash.d.calendar && dash.d.calendar.today)
    }
    MouseArea {
        objectName: "eventsTap"
        visible: !dash.cooking && !dash.weekOpen
        x: Theme.pad
        y: dash.listTop
        width: dash.col3
        height: dash.topBottom - y
        onClicked: dash.openWeek()
    }

    Weather {
        id: wx
        objectName: "weather"
        visible: !dash.cooking && !dash.weekOpen
        x: Theme.pad + 2 * (dash.col3 + Theme.columnGutter)
        y: Theme.pad
        width: dash.col3
        weather: dash.d.weather
    }

    TodoList {
        objectName: "todo"
        visible: !dash.cooking && !dash.weekOpen
        x: Theme.pad + dash.col3 + Theme.columnGutter
        y: dash.listTop
        width: dash.col3
        height: dash.topBottom - y
        tasks: dash.d.tasks || []
        actions: dash.actions
        onFailed: text => dash.addFailure(text)
    }

    // Up to three lines of LLM-written summary, under the header; longer text elides.
    Txt {
        id: summary
        objectName: "summary"
        visible: !dash.cooking && !dash.weekOpen
        x: Theme.pad
        width: 2 * dash.col3 + Theme.columnGutter
        boxTop: dash.summaryTop
        wrapMode: Text.Wrap
        maximumLineCount: 3
        elide: Text.ElideRight
        text: dash.d.summary || ""
        font.family: Theme.serif
        font.weight: Font.Medium
        font.pixelSize: Theme.para[0]
        lineBox: Theme.para[1]
    }

    Artwork {
        objectName: "art"
        x: Theme.pad + 2 * (dash.col3 + Theme.columnGutter)
        y: dash.summaryTop
        width: dash.col3
        height: dash.topBottom - y
        visible: !activity.active && !dash.cooking && !dash.weekOpen
        art: dash.art
        base: dash.artBase
        onTapped: dash.artTapped()
    }

    CookingView {
        id: cookingView
        objectName: "cookingView"
        width: dash.width
        height: dash.height
        visible: dash.cooking
        cooking: dash.shownCooking
        loading: nav.loading
        now: dash.now
        actions: dash.actions
        panel: activity
        onFailed: text => dash.addFailure(text)
        onOpenRequested: (id, name) => nav.open(id, name)
        onCloseRequested: nav.close()
        onMenuRequested: dash.menuRequested()
    }

    // Timers (and media) take the artwork's place while there are any; while
    // cooking, the side column's place under the photo, and never as the hero.
    ActivityPanel {
        id: activity
        objectName: "activity"
        x: dash.col3X
        y: dash.cooking ? cookingView.panelTop : dash.summaryTop
        width: dash.col3
        height: dash.topBottom - y
        visible: active && !dash.weekOpen
        allowHero: !dash.cooking
        activity: dash.d.activity || null
        now: dash.now
        houseTime: dash.houseTime
        actions: dash.actions
        policy: dash.weekOpen ? null : dash.policy      // its ghost refreshes would flash over the view
        onFailed: text => dash.addFailure(text)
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
            visible: !dash.cooking && !dash.weekOpen
            x: Theme.pad + index * (Theme.cardWidth + Theme.cardGutter)
            y: dash.cardsTop
            card: (dash.d.cards || [])[index]
            actions: dash.actions
            shownCardTypes: (dash.d.cards || []).slice(0, 4).map(c => c && c.type)
            onFailed: text => dash.addFailure(text)
            onCookRequested: nav.cook()
            extraRows: card && card.type === "status" ? dash.offlineRows.concat(dash.failureRows) : []
        }
    }

    // While cooking, the Home card alone, at column 3's left edge. With the
    // car card off screen its EV row shows.
    CardSlot {
        objectName: "cookingHome"
        visible: dash.cooking
        x: dash.col3X
        y: dash.cardsTop
        card: dash.cooking ? ((dash.d.cards || []).find(c => c && c.type === "status") || { type: "status", label: "Home", rows: [] })
                           : undefined
        actions: dash.actions
        shownCardTypes: ["status"]
        extraRows: dash.offlineRows.concat(dash.failureRows)
    }

    // Over everything. The MouseArea keeps taps from reaching the dashboard
    // below and restarts the idle timer.
    Item {
        objectName: "weekLayer"
        anchors.fill: parent
        visible: dash.weekOpen && !dash.cooking
        MouseArea {
            anchors.fill: parent
            onPressed: weekIdle.restart()
        }
        WeekView {
            objectName: "weekView"
            anchors.fill: parent
            days: dash.weekDays
            nowQuarter: dash.nowQuarter
            todayDate: dash.nowQuarter
            onClosed: dash.closeWeek()
        }
    }
}
