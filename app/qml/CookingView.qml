import QtQuick
import "Fmt.js" as Fmt

// The dashboard while cooking (DESIGN.md, "Cooking"), on the dashboard's own
// canvas:
//
//   [recipe card or picker      ] [      time]   columns 1-2, y 16 to 584
//   [                           ] [      date]   column 3, top to bottom
//   [                           ] [photo     ]
//   [                           ] [activity  ]   the dashboard's ActivityPanel,
//   [                           ] [Home card ]   placed at panelTop by Dashboard
//
// The photo only gets the height the activity panel's rows don't need, and
// goes when that is under 60 px. It is decoded once at the largest size it can
// have and cropped to what it gets, so a timer row coming or going doesn't
// reload it (a blank, then a redraw, on e-ink). Long-press the time for the
// system menu.
Item {
    id: view
    property var cooking: null             // the data's `cooking`, or null
    property var now: new Date()
    property var actions: null
    property Item panel: null              // the ActivityPanel: what its rows need
    signal failed(string text)
    signal menuRequested()

    readonly property string kind: (cooking && cooking.view) || ""
    readonly property real col3: Math.floor((width - 2 * Theme.pad - 2 * Theme.columnGutter) / 3)
    readonly property real frameW: 2 * col3 + Theme.columnGutter
    readonly property real sideX: Theme.pad + 2 * (col3 + Theme.columnGutter)
    readonly property real panelBottom: height - Theme.pad - Theme.px(95) - Theme.cardsGap   // 457: the Home card's top - 32

    // ---- columns 1-2
    Loader {
        x: Theme.pad
        y: Theme.pad
        width: view.frameW
        height: view.height - 2 * Theme.pad
        sourceComponent: view.kind === "recipe" ? cardC : view.kind === "picker" ? pickerC : null
    }
    Component {
        id: cardC
        RecipeCard {
            objectName: "recipeCard"
            cooking: view.cooking
            actions: view.actions
            onFailed: text => view.failed(text)
            onCloseRequested: view.close()
        }
    }
    Component {
        id: pickerC
        RecipePicker {
            objectName: "recipePicker"
            cooking: view.cooking
            actions: view.actions
            onFailed: text => view.failed(text)
            onCloseRequested: view.close()
        }
    }

    property var closeReqs: ({})           // action id -> true, until its result
    function close() {
        if (!(actions && actions.live)) return;
        const id = actions.send({ action: "cooking.close" });
        if (id < 0) {
            failed("Close failed");
            return;
        }
        closeReqs = Object.assign({}, closeReqs, { [id]: true });
    }
    Connections {
        target: view.actions
        ignoreUnknownSignals: true
        function onActionResult(id, ok, error) {
            if (!view.closeReqs[id]) return;
            const m = Object.assign({}, view.closeReqs);
            delete m[id];
            view.closeReqs = m;
            if (!ok) view.failed("Close failed");
        }
    }

    // ---- column 3
    // The time's capitals level with the title's (the frame's top + the title's cap offset).
    Txt {
        id: time
        objectName: "sideTime"
        x: view.sideX + view.col3 - width
        boxTop: Theme.pad + Theme.capTop(Theme.h3[0], Theme.h3[1], Theme.serifCap) - Theme.capTop(Theme.h1[0], Theme.h1[1], Theme.timeCap)
        text: Fmt.clock(Fmt.hhmm(view.now))
        font.family: Theme.serifTime
        font.weight: Font.ExtraBold
        font.pixelSize: Theme.h1[0]
        lineBox: Theme.h1[1]
        font.letterSpacing: -Theme.px(1)
        MouseArea {
            anchors.fill: parent
            pressAndHoldInterval: 800
            onPressAndHold: view.menuRequested()
        }
    }
    readonly property real timeBaseline: time.boxTop + Theme.baselineIn(Theme.h1[0], Theme.h1[1])
    Txt {
        id: date
        objectName: "sideDate"
        x: view.sideX + view.col3 - width
        boxTop: view.timeBaseline + Theme.px(12) - Theme.capTop(Theme.text[0], Theme.text[1], Theme.sansCap)
        text: Fmt.dayName(view.now) + ", " + Fmt.dayMonth(view.now)
        color: Theme.grey
    }
    readonly property real dateBaseline: date.boxTop + Theme.baselineIn(Theme.text[0], Theme.text[1])

    // The activity panel's rows, stacked 16 apart: what it needs to show them all.
    readonly property real panelNeed: {
        if (!panel || !panel.active) return 0;
        const t = panel.shownTimers.length, m = panel.shownMedia.length;
        return t * panel.timerHeight + m * panel.mediaHeight + Math.max(0, t + m - 1) * panel.gap;
    }
    readonly property var photo: kind === "recipe" && cooking.recipe ? cooking.recipe.photo : null
    readonly property real photoTop: dateBaseline + Theme.px(16)
    // Whole pixels, rounded down: the panel then never ends up a hair short of its rows.
    readonly property real photoRoom: Math.floor(panelBottom - photoTop - (panelNeed > 0 ? panelNeed + Theme.px(16) : 0))
    readonly property bool showPhoto: !!(photo && photo.key) && photoRoom >= Theme.px(60)
    // The room with no rows: the add-on renders the photo to cover this (549 x 789).
    readonly property real photoRoomMax: Math.floor(panelBottom - photoTop)
    // 16 under the photo, or under the date.
    readonly property real panelTop: showPhoto ? photoTop + photoRoom + Theme.px(16) : dateBaseline + Theme.px(16)

    Image {
        objectName: "photo"
        visible: view.showPhoto
        x: view.sideX
        y: view.photoTop
        width: view.col3
        height: Math.max(0, view.photoRoom)
        fillMode: Image.PreserveAspectCrop
        // Decoded at the largest size it can have, grey and dithered like the
        // artwork; a shorter box crops it, centred.
        sourceSize.width: Math.round(view.col3 * Theme.pixelScale)
        sourceSize.height: Math.round(view.photoRoomMax * Theme.pixelScale)
        smooth: Theme.greyLevels < 2
        source: {
            if (!view.showPhoto) return "";
            const path = "recipe/" + view.photo.key + "-side.png?v=" + view.photo.rev;
            return Theme.artSource(String(view.actions && view.actions.resolve ? view.actions.resolve(path) : path), "crop");
        }
    }
}
