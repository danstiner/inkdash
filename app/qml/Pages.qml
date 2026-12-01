import QtQuick

// Which full-screen page is open, if any: "contents", "calendar", "gallery"
// or "touch". Opening and closing do a full refresh; 15 minutes without a
// touch, a timer finishing, or cooking starting closes the page. The tablet's
// own state, never visible.
Item {
    id: pages
    visible: false

    property string page: ""                  // "" while none is open
    property string from: "dashboard"         // "dashboard" | "contents": where close() returns to
    property bool cooking: false              // input: the cooking view is shown
    property var finishedTimers: []           // input: keys of finished timers
    property int idleMs: 15 * 60000
    property var policy: null                 // RefreshPolicy-like: refreshSoon()
    property bool cookFromContents: false     // one-time flag for the cooking back swipe

    property var seenFinished: []             // finishedTimers as last seen while open

    function open(name, fromPage) {
        if (page === name)
            return;
        page = name;
        from = fromPage || "dashboard";
        seenFinished = finishedTimers;
        idle.restart();
        policy && policy.refreshSoon();
    }
    function close() {
        if (page === "")
            return;
        page = "";
        idle.stop();
        policy && policy.refreshSoon();
    }
    function touched() {
        if (page !== "")
            idle.restart();
    }

    // Cooking closes the page; the cooking view's own refresh covers it.
    onCookingChanged: {
        if (cooking) {
            page = "";
            idle.stop();
        } else {
            cookFromContents = false;
        }
    }
    // A timer that finishes closes the page, so the finished row isn't hidden;
    // one already finished when it opened doesn't.
    onFinishedTimersChanged: {
        if (page === "")
            return;
        const fresh = finishedTimers.some(k => seenFinished.indexOf(k) < 0);
        seenFinished = finishedTimers;
        if (fresh)
            close();
    }
    Timer {
        id: idle
        interval: pages.idleMs
        onTriggered: pages.close()
    }
}
