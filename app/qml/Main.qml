import QtQuick
import "Fmt.js" as Fmt
import "Power.js" as Power

Window {
    id: win
    required property DataSource dataSource
    required property DataSource artSource     // the add-on's catalog, or --art
    required property DataSource builtinArt    // stands in until artSource loads
    required property InputActivity inputActivity
    required property Battery battery
    property bool kiosk: false          // true on the tablet (epaper platform)
    property bool freezeClock: false
    property int canvasRotation: 90     // used when the screen is portrait
    property real simulateInches: 0     // >0: draw the canvas at this physical diagonal
    property real dpiOverride: 0        // --dpi, for panels that report a wrong density
    property string qtVersion: ""
    property string initialOverlay: ""  // --show, for screenshots and demos
    property string initialArtwork: ""  // --artwork, instead of the artwork of the day
    property int fullRefreshAfter: 0    // --full-refresh-after; 0 disables counting
    property int greyLevels: 0          // --grey-levels: the artwork is dithered to these (0: not)

    property bool fullSize: false       // --screenshot: render the canvas at its full 1872 x 1404
    // On a desktop the window opens at half the canvas (1872 x 1404 is bigger
    // than most screens); --size or resizing changes it, and the canvas scales.
    width: kiosk ? Screen.width : Theme.canvasWidth / (fullSize ? 1 : 2)
    height: kiosk ? Screen.height : Theme.canvasHeight / (fullSize ? 1 : 2)
    visible: true
    color: Theme.paper
    title: "inkdash"

    readonly property var d: dataSource.data

    // ---- fit the 800 x 600 canvas to the screen
    readonly property bool portraitScreen: height > width
    readonly property real landscapeWidth: portraitScreen ? height : width
    readonly property real landscapeHeight: portraitScreen ? width : height
    Binding { target: Theme; property: "pixelScale"; value: canvas.scale }
    Binding { target: Theme; property: "greyLevels"; value: win.greyLevels }

    // Physical-size preview: scale the canvas so its diagonal is
    // simulateInches on this screen (the reMarkable 2 reports ~226 dpi).
    readonly property real dpi: dpiOverride > 0 ? dpiOverride : Screen.pixelDensity * 25.4
    readonly property real simulatedScale: {
        const aspect = Theme.canvasWidth / Theme.canvasHeight;
        const widthInches = simulateInches * aspect / Math.sqrt(1 + aspect * aspect);
        return widthInches * dpi / Theme.canvasWidth;
    }

    // ---- ghosting: a full refresh just after midnight (and after N partial updates, if set)
    RefreshPolicy {
        id: policy
        partialsBeforeFull: win.fullRefreshAfter
        onFullRefreshDue: if (!win.lowBattery) win.cleanScreen()
    }
    // ---- the tablet's battery: a frozen screen at 5%
    property bool lowBattery: false
    property real lowSinceMs: 0                 // the instant of entry; the screen formats it once the house zone is known
    // --freeze-clock shows the frozen clock itself (its fields already read house time).
    function lowSinceTime(ms) { return freezeClock ? new Date(ms) : houseTime(ms); }
    function updateLowBattery() {
        const low = Power.lowScreen(lowBattery, battery.known, battery.level, battery.charging);
        if (low === lowBattery)
            return;
        if (low) {
            lowSinceMs = freezeClock ? now.getTime() : Date.now();
            lowBattery = true;
            cleanScreen();
        } else {
            lowBattery = false;
            policy.refreshSoon();
        }
    }
    Connections { target: win.battery; function onChanged() { win.updateLowBattery() } }

    // ---- the battery report: once when the data link comes up, then hourly
    property bool wasSendable: false
    function sendReport() {
        const msg = Power.reportMessage(battery);
        if (msg)
            dataSource.report(msg);
    }
    Connections {
        target: win.dataSource
        // onlineChanged fires on every message: only the false -> true edge counts.
        function onOnlineChanged() {
            const can = win.dataSource.canSend;
            if (can && !win.wasSendable)
                win.sendReport();
            win.wasSendable = can;
        }
    }
    Timer {
        interval: 3600000
        repeat: true
        running: win.dataSource.canSend
        onTriggered: win.sendReport()
    }
    Connections { target: win.inputActivity; function onInput() { policy.touched(Date.now()); if (dashLoader.item) dashLoader.item.pages.touched() } }
    onFrameSwapped: if (!flash.visible) policy.frame(Date.now())

    // ---- clock: repaint once a minute, the cheapest e-ink update there is
    // The house's time: Home Assistant's zone from the add-on, whatever zone the
    // device runs in (the tablet runs on UTC). Without one, the device's own.
    readonly property string timeZone: (dataSource.ready && d.timeZone) || ""
    function houseTime(ms) { return Fmt.inZone(ms, TimeZones.offsetSeconds(timeZone, ms)); }
    property date now: houseTime(Date.now())
    onTimeZoneChanged: if (!freezeClock) now = houseTime(Date.now())
    Timer {
        interval: 1000
        repeat: true
        running: !win.freezeClock
        onTriggered: {
            const ms = Date.now();
            const t = win.houseTime(ms);
            policy.tick(ms, Qt.formatDate(t, "yyyy-MM-dd"));
            if (t.getMinutes() !== win.now.getMinutes() || t.getHours() !== win.now.getHours()) {
                win.now = t;
                win.battery.read();
            }
        }
    }
    function snapshotTime() { return new Date(d.snapshot.date + "T" + d.snapshot.time); }

    // ---- artwork: one per day, browsable in the gallery
    readonly property DataSource art: artSource.ready ? artSource : builtinArt
    readonly property var artItems: art.ready ? art.data.items : []
    property int artIndex: 0
    // A different starting point on each boot, then one step a day. Screenshots
    // (--freeze-clock) always start at the same place.
    readonly property int artSeed: freezeClock ? 0 : Math.floor(Math.random() * 1000000)

    function resetState() {
        if (dataSource.ready && freezeClock && d.snapshot)
            now = snapshotTime();
        if (artItems.length) {
            const pinned = artItems.findIndex(a => a.id === initialArtwork);
            artIndex = pinned >= 0 ? pinned : (Fmt.dayOfYear(now) + artSeed) % artItems.length;
        }
    }
    Connections { target: win.dataSource; function onDataChanged() { win.resetState(); } }
    Connections { target: win.artSource; function onDataChanged() { win.resetState(); } }
    Connections { target: win.builtinArt; function onDataChanged() { win.resetState(); } }
    // The add-on was unreachable when the catalog was first asked for: ask again
    // when the data reconnects.
    Connections {
        target: win.dataSource
        function onOnlineChanged() {
            if (win.dataSource.online && !win.artSource.ready)
                win.artSource.reload();
        }
    }
    Component.onCompleted: {
        resetState();
        battery.read();
        updateLowBattery();
        openInitialPage();
    }

    // The page open now, "" for the dashboard.
    readonly property string openPage: dashLoader.item ? dashLoader.item.pages.page : ""
    function closePage() {
        if (dashLoader.item)
            dashLoader.item.pages.close();
    }
    // --show: open a page once the dashboard has loaded. Anything else is ignored.
    property bool initialPageDone: false
    function openInitialPage() {
        if (initialPageDone || !dashLoader.item)
            return;
        initialPageDone = true;
        if (["contents", "calendar", "gallery", "touch"].indexOf(initialOverlay) >= 0)
            dashLoader.item.pages.open(initialOverlay);
    }

    function handleMenu(name) {
        if (dashLoader.item)
            dashLoader.item.pages.close();
        if (name === "refresh") {
            dataSource.reload();
            artSource.reload();
            cleanScreen();
        } else if (name === "clean") {
            cleanScreen();
        } else if (name === "rotate") {
            canvasRotation = (canvasRotation + 180) % 360;
        } else if (name === "exit") {
            Qt.quit();
        }
    }

    // Black, then white, then the UI again: clears e-ink ghosting.
    function cleanScreen() {
        flash.color = Theme.ink;
        flash.visible = true;
        flashTimer.phase = 0;
        flashTimer.restart();
    }

    // The stage is the screen seen in landscape. On the reMarkable the panel
    // is 1404 x 1872 portrait, so the stage is turned on its side; Qt Quick
    // maps touch through the same transform.
    Item {
        id: stage
        width: win.landscapeWidth
        height: win.landscapeHeight
        anchors.centerIn: parent
        rotation: win.portraitScreen ? win.canvasRotation : 0

        Item {
            id: canvas
            width: Theme.canvasWidth
            height: Theme.canvasHeight
            anchors.centerIn: parent
            scale: win.simulateInches > 0 ? win.simulatedScale
                                          : Math.min(stage.width / width, stage.height / height)

            // Under low battery this goes inactive, so Pages is destroyed and the
            // page is "" again when the dashboard comes back.
            Loader {
                id: dashLoader
                anchors.fill: parent
                active: win.dataSource.ready && !win.lowBattery
                onLoaded: win.openInitialPage()
                sourceComponent: Dashboard {
                    d: win.d
                    actions: win.dataSource
                    online: win.dataSource.online
                    lastMessageAt: win.dataSource.lastMessageAt instanceof Date ? win.houseTime(win.dataSource.lastMessageAt.getTime())
                                                                                 : win.dataSource.lastMessageAt
                    now: win.now
                    houseTime: win.houseTime
                    policy: policy
                    art: win.artItems[win.artIndex]
                    artBase: win.art.baseUrl
                    battery: win.battery
                    artCount: win.artItems.length
                    info: "Qt %1 · %2 · %3 x %4 · %5 dpi%6".arg(win.qtVersion).arg(Qt.platform.pluginName)
                          .arg(Screen.width).arg(Screen.height).arg(Math.round(win.dpi))
                          .arg(win.simulateInches > 0 ? " · " + win.simulateInches + "″ preview" : "")
                    onMenuAction: name => win.handleMenu(name)
                }
            }
            Txt {
                visible: !win.dataSource.ready && !win.lowBattery
                anchors.centerIn: parent
                text: win.dataSource.error || "Loading…"
                font.family: Theme.serif
                font.pixelSize: Theme.para[0]
            }

            LowBattery {
                anchors.fill: parent
                visible: win.lowBattery
                sinceMs: win.lowSinceMs
                zoneKnown: win.freezeClock || win.timeZone !== ""
                houseTime: win.lowSinceTime
            }

            Item {
                id: overlay
                anchors.fill: parent
                visible: !win.lowBattery

                Loader {
                    anchors.fill: parent
                    active: win.openPage === "gallery" && win.artItems.length > 0
                    sourceComponent: Gallery {
                        items: win.artItems
                        base: win.art.baseUrl
                        index: win.artIndex
                        now: win.now
                        onClosed: win.closePage()
                        onBrowse: delta => win.artIndex = (win.artIndex + delta + win.artItems.length) % win.artItems.length
                    }
                }
                Loader {
                    anchors.fill: parent
                    active: win.openPage === "touch"
                    sourceComponent: TouchTest { onDone: win.closePage() }
                }
            }

            BatteryMark {
                known: win.battery.known && !win.lowBattery
                level: win.battery.level
                charging: win.battery.charging
            }

            // Below flash, so the flash's MouseArea blocks swipes; off on low
            // battery and in the touch test.
            SwipeLayer {
                anchors.fill: parent
                enabled: !win.lowBattery && !!dashLoader.item && win.openPage !== "touch"
                onSwiped: (kind, x, y) => dashLoader.item.swipe(kind, x, y)
            }

            Rectangle {
                id: flash
                anchors.fill: parent
                visible: false
                MouseArea { anchors.fill: parent }
            }
        }

        // Outline of the simulated screen, so its edges are visible.
        Rectangle {
            visible: win.simulateInches > 0
            anchors.centerIn: parent
            width: canvas.width * canvas.scale + 8
            height: canvas.height * canvas.scale + 8
            color: "transparent"
            border.width: 2
            border.color: Theme.ink
        }
        Txt {
            visible: win.simulateInches > 0
            anchors.horizontalCenter: parent.horizontalCenter
            y: (stage.height + canvas.height * canvas.scale) / 2 + 24
            text: "%1″ screen at actual size".arg(win.simulateInches)
            font.family: Theme.serif
            font.weight: Font.Medium
            font.pixelSize: 28
            color: Theme.grey
        }
    }

    Timer {
        id: flashTimer
        property int phase: 0
        interval: 400
        onTriggered: {
            if (phase++ === 0) {
                flash.color = Theme.paper;
                restart();
            } else {
                flash.visible = false;
                policy.reset();
            }
        }
    }
}
