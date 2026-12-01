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
// Pages (Pages.qml, owned by `pages`) open over everything: the three-day
// calendar (a tap on TODAY), the gallery (a tap on the art), the contents page
// (the battery tap) and the Touch test. An open page hides the dashboard and
// the cooking view, so nothing redraws under it. Its ✕, 15 minutes without a
// touch, a timer finishing or cooking opening closes it; opening and closing
// do a full refresh.
//
// Swipes (SwipeLayer, fed to swipe() by Main): up from the bottom edge opens
// the contents page; down from the top edge closes the open page or the
// cooking view; left to right across the title band goes back (to contents
// when the page was opened from it, and from cooking to contents when cooking
// was started there); up or down elsewhere turns the page of the SwipeZone
// under the start point. The Touch test takes none.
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
    property int cookingTimeoutMs: 35000        // the add-on allows cooking actions 30 s
    property var houseTime: ms => new Date(ms)  // ms -> Date whose local fields read the house's clock
    property var policy: null                   // RefreshPolicy, for refreshSoon()
    property var battery: null                  // {known, level, charging} or the Battery object; read once when contents opens
    property string info: ""                    // the contents page's info line
    property int artCount: 0                    // the Art section shows with at least one
    signal menuAction(string name)              // a contents button: refresh, clean, rotate, exit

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

    // ---- pages: contents, the calendar, gallery and touch test
    readonly property alias pages: pages
    Pages {
        id: pages
        cooking: dash.cooking
        finishedTimers: dash.finishedTimers
        policy: dash.policy
    }
    // Any open page hides the dashboard and the cooking view.
    readonly property bool covered: pages.page !== ""
    // Keys "entity|id" of the finished timers; Pages closes on a new one.
    readonly property var finishedTimers: ((d && d.activity && d.activity.timers) || [])
        .filter(t => t.status === "finished").map(t => t.entity + "|" + t.id)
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
        visible: !dash.cooking && !dash.covered
        x: Theme.pad
        y: Theme.pad
        width: 2 * dash.col3 + Theme.columnGutter
        now: dash.now
        status: dash.lastUpdatedText
    }

    // The summary and the art start 32 px under the weather. The lists start
    // below room for two summary lines, so they stay put however long it is.
    readonly property real summaryTop: wx.y + wx.height + Theme.headerGap          // 114.4
    readonly property real listTop: summaryTop + 3 * Theme.para[1] + Theme.px(24)           // 214

    EventList {
        objectName: "events"
        visible: !dash.cooking && !dash.covered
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
        visible: !dash.cooking && !dash.covered
        x: Theme.pad
        y: dash.listTop
        width: dash.col3
        height: dash.topBottom - y
        onClicked: pages.open("calendar")
    }

    Weather {
        id: wx
        objectName: "weather"
        visible: !dash.cooking && !dash.covered
        x: Theme.pad + 2 * (dash.col3 + Theme.columnGutter)
        y: Theme.pad
        width: dash.col3
        weather: dash.d.weather
    }

    TodoList {
        objectName: "todo"
        visible: !dash.cooking && !dash.covered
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
        visible: !dash.cooking && !dash.covered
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
        visible: !activity.active && !dash.cooking && !dash.covered
        art: dash.art
        base: dash.artBase
        onTapped: if (dash.artCount > 0) pages.open("gallery")
    }

    CookingView {
        id: cookingView
        objectName: "cookingView"
        width: dash.width
        height: dash.height
        visible: dash.cooking && !dash.covered
        cooking: dash.shownCooking
        loading: nav.loading
        now: dash.now
        status: dash.lastUpdatedText
        actions: dash.actions
        panel: activity
        onFailed: text => dash.addFailure(text)
        onOpenRequested: (id, name) => nav.open(id, name)
        onCloseRequested: dash.closeCooking()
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
        visible: active && !dash.covered
        allowHero: !dash.cooking
        activity: dash.d.activity || null
        now: dash.now
        houseTime: dash.houseTime
        actions: dash.actions
        policy: dash.covered ? null : dash.policy      // its ghost refreshes would flash over the view
        onFailed: text => dash.addFailure(text)
    }

    readonly property string lastUpdatedText: Fmt.lastUpdated(online, lastMessageAt, now)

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
            visible: !dash.cooking && !dash.covered
            x: Theme.pad + index * (Theme.cardWidth + Theme.cardGutter)
            y: dash.cardsTop
            card: (dash.d.cards || [])[index]
            actions: dash.actions
            shownCardTypes: (dash.d.cards || []).slice(0, 4).map(c => c && c.type)
            onFailed: text => dash.addFailure(text)
            onCookRequested: nav.cook()
            extraRows: card && card.type === "status" ? dash.failureRows : []
        }
    }

    // While cooking, the Home card alone, at column 3's left edge. With the
    // car card off screen its EV row shows.
    CardSlot {
        objectName: "cookingHome"
        visible: dash.cooking && !dash.covered
        x: dash.col3X
        y: dash.cardsTop
        card: dash.cooking ? ((dash.d.cards || []).find(c => c && c.type === "status") || { type: "status", label: "Home", rows: [] })
                           : undefined
        actions: dash.actions
        shownCardTypes: ["status"]
        extraRows: dash.failureRows
    }

    // Over everything. The MouseArea keeps taps from reaching the dashboard
    // below and restarts the idle timer.
    Item {
        objectName: "weekLayer"
        anchors.fill: parent
        visible: pages.page === "calendar"
        MouseArea {
            anchors.fill: parent
            onPressed: pages.touched()
        }
        WeekView {
            objectName: "weekView"
            anchors.fill: parent
            days: dash.weekDays
            nowQuarter: dash.nowQuarter
            todayDate: dash.nowQuarter
            onClosed: pages.close()
        }
    }

    // The contents page, over everything. The Loader is active only while open,
    // so the page reads its values once; pushes don't change it.
    Item {
        objectName: "contentsLayer"
        anchors.fill: parent
        visible: pages.page === "contents"
        Loader {
            anchors.fill: parent
            active: pages.page === "contents"
            sourceComponent: ContentsPage {
                info: dash.info
                onSectionTapped: key => dash.openSection(key)
                onAction: name => dash.menuAction(name)
                onTouchTestRequested: dash.pages.open("touch", "contents")
                onClosed: dash.pages.close()      // not `pages`: the page has its own
            }
            onLoaded: {
                const b = dash.battery;
                item.sections = dash.contentsSections();
                item.battery = b ? { known: !!b.known, level: b.level, charging: !!b.charging } : null;
                item.lastMessageAt = dash.lastMessageAt;
                item.online = dash.online;
            }
        }
        // On top of the page, only to restart the idle timer: it declines every
        // press, so the page's own areas still get them.
        MouseArea {
            anchors.fill: parent
            onPressed: mouse => { pages.touched(); mouse.accepted = false; }
        }
    }

    function contentsSections() {
        const out = [];
        const cards = (d && d.cards) || [];
        if (cards.some(c => c && c.type === "actions" && (c.buttons || []).some(b => b.kind === "cook")))
            out.push({ key: "cook", name: "Cook" });
        if (d && d.calendar && d.calendar.days && d.calendar.days.length)
            out.push({ key: "calendar", name: "Calendar" });
        if (artCount > 0)
            out.push({ key: "art", name: "Art" });
        return out;
    }
    function openSection(key) {
        if (key === "cook") {
            if (!cooking) {
                pages.cookFromContents = true;
                nav.cook();
                if (!cooking)
                    pages.cookFromContents = false;
            }
            pages.close();                // a no-op when cooking opening already closed it
        } else if (key === "calendar") {
            pages.open("calendar", "contents");
        } else if (key === "art") {
            pages.open("gallery", "contents");
        }
    }

    // The way in to contents: the battery's patch at the bottom centre. Last, so on top.
    MouseArea {
        objectName: "batteryTap"
        // 44 x 44 centred, but never over a shown pager of the cooking view, and
        // under a recipe or the picker only the strip below their frame.
        readonly property real baseX: Math.round((dash.width - Theme.px(44)) / 2)
        width: Math.max(0, Math.min(baseX + Theme.px(44), cookingView.batteryClip) - baseX)
        height: cookingView.visible ? Math.min(Theme.px(44), Math.max(0, dash.height - cookingView.batteryTop)) : Theme.px(44)
        x: baseX
        y: dash.height - height
        enabled: pages.page === "" || pages.page === "calendar"
        onClicked: pages.open("contents")
    }

    // ---- swipes
    function closeCooking() { online ? nav.close() : nav.dismiss(); }
    function back() {
        if (pages.page !== "") {
            if (pages.from === "contents" && pages.page !== "contents")
                pages.open("contents");
            else
                pages.close();
        } else if (cooking) {
            const toContents = pages.cookFromContents;
            closeCooking();
            if (toContents && !cooking)
                pages.open("contents");
        }
    }
    // The last-painted visible SwipeZone containing the point (dashboard coordinates).
    function zoneAt(x, y) {
        let found = null;
        (function walk(it) {
            if (!it.visible || it.opacity === 0)
                return;
            if (it.swipeZone === true) {
                const p = it.mapFromItem(dash, x, y);
                if (p.x >= 0 && p.y >= 0 && p.x < it.width && p.y < it.height)
                    found = it;
            }
            const kids = Array.from(it.children).map((c, i) => ({ c: c, i: i }));
            kids.sort((a, b) => (a.c.z - b.c.z) || (a.i - b.i));
            for (const k of kids)
                walk(k.c);
        })(dash);
        return found;
    }
    function swipe(kind, x, y) {
        if (pages.page === "touch")
            return;
        if (kind === "up" && y >= height - Theme.px(4) && Math.abs(x - width / 2) <= Theme.px(100)) {
            if (pages.page !== "contents")
                pages.open("contents");
        } else if (kind === "down" && y < Theme.pad) {
            if (pages.page !== "")
                pages.close();
            else if (cooking)
                closeCooking();
        } else if (kind === "right" && y >= Theme.pad && y < Theme.px(84)) {
            back();
        } else if (kind === "up" || kind === "down") {
            const z = zoneAt(x, y);
            if (z)
                z.swiped(kind);
        }
    }
}
