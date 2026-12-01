import QtQuick

// Which cooking view is on screen (DESIGN.md, "Cooking"). A tap switches at
// once, before the add-on answers; its push then fills the view in:
//
//   Cook            the picker's header and "Loading recipes…", until any push with `cooking`
//   back (recipe)   the same, until a push that shows the picker (a push still on the recipe is stale)
//   a recipe title  the card with that title and "Loading…", until a push that isn't the picker
//   ×               the dashboard, until a push without `cooking`
//
// While a switch is pending, pushes that still show the old view are stale and
// ignored. A failure (refused, a failed result, or timeoutMs of silence) goes
// back to what the add-on shows and reports it; a close that times out just
// follows the add-on.
QtObject {
    id: nav
    property var cooking: null             // the data's `cooking`, or null
    property var actions: null             // DataSource-like: live, send(map), actionResult(id, ok, error)
    property int timeoutMs: 35000          // the add-on allows cooking actions 30 s
    signal failed(string text)

    // ✕ while the add-on is unreachable: show the dashboard locally, until the next push.
    property bool dismissed: false

    // {kind: "picker" | "recipe" | "close", req, id?, name?}, or null
    property var pending: null

    // What to show: `cooking`, or a stand-in for the view a tap asked for, then `loading`.
    readonly property var shown: {
        if (dismissed) return null;
        if (!pending) return cooking;
        if (pending.kind === "picker") return { view: "picker" };
        if (pending.kind === "recipe") return { view: "recipe", recipe: { id: pending.id, name: pending.name } };
        return null;                       // closing
    }
    readonly property bool loading: !!pending && pending.kind !== "close"

    function start(p, action, failure) {
        if (!(actions && actions.live)) return;
        const req = actions.send(action);
        if (req < 0) {
            failed(failure);
            return;
        }
        pending = Object.assign({ req: req }, p);
        timer.restart();
    }
    function cook() {
        // Only from the dashboard, and not while a close waits on an add-on
        // that still shows a view: its stale pushes would answer this.
        if (shown || (pending && cooking)) return;
        start({ kind: "picker" }, { action: "cooking.picker" }, "Cook failed");
    }
    // Back from a recipe to the picker.
    function picker() {
        if (pending || !(shown && shown.view === "recipe")) return;
        start({ kind: "picker" }, { action: "cooking.picker" }, "Cook failed");
    }
    function open(id, name) {
        if (pending || id === undefined) return;
        start({ kind: "recipe", id: String(id), name: String(name || "") }, { action: "cooking.open", recipe: id }, "Recipe failed");
    }
    // Also from a stand-in view: the request it waits on is then dropped.
    function close() {
        if (pending && pending.kind === "close") return;
        start({ kind: "close" }, { action: "cooking.close" }, "Close failed");
    }
    function dismiss() {
        done();
        dismissed = true;
    }
    function done() {
        timer.stop();
        pending = null;
    }
    function fail() {
        const k = pending.kind;
        done();
        failed(k === "picker" ? "Cook failed" : k === "recipe" ? "Recipe failed" : "Close failed");
    }

    // A push the switch was waiting for: the add-on's view takes over.
    onCookingChanged: {
        dismissed = false;
        if (!pending) return;
        const k = pending.kind;
        if ((k === "picker" && cooking && cooking.view === "picker") || (k === "recipe" && !(cooking && cooking.view === "picker")) || (k === "close" && !cooking))
            done();
    }

    property Timer timer: Timer {
        interval: nav.timeoutMs
        onTriggered: {
            if (!nav.pending) return;
            // A close the add-on never confirmed: show what it shows, saying so if that is still a recipe or the picker.
            if (nav.pending.kind === "close" && !nav.cooking) nav.done();
            else nav.fail();
        }
    }
    property Connections results: Connections {
        target: nav.actions
        ignoreUnknownSignals: true
        function onActionResult(id, ok, error) {
            if (!ok && nav.pending && id === nav.pending.req) nav.fail();
        }
    }
}
