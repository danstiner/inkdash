import QtQuick

// The open recipe over columns 1-2 (DESIGN.md, "Cooking"): the title (elided
// before the ×) and a grey meta line, then INGREDIENTS (180 wide) beside
// METHOD (numbered steps, serif on a 22 px line). Durations in a step are bold,
// underlined links; a tap on one starts that step's timer in the add-on.
//
// Pages are measured, not budgeted: each ingredient and step is laid out in a
// hidden probe at its column's width, and each column is cut into chunks that
// fit (a step never splits; one taller than the column sits alone on its page,
// cut off above the pager). The two columns page separately, each with its own
// pager at its bottom right, shown only when that column has more than one page.
//
// Taps show at once. A crossed-off ingredient is local until a push agrees
// (or a failure or confirmTimeoutMs of silence puts it back). A long press on
// an ingredient adds it to the shopping list (only with `canShop`) and shows a
// grey check beside it for shopShowMs, gone early on a failure.
//
// Right after a tap on a title (`loading`: CookingNav's stand-in) the card has
// only that title, room for the meta line and "Loading…" where the method goes.
Item {
    id: card
    required property var cooking          // {view: "recipe", canShop, recipe: {id, name, meta, photo, ingredients, steps}}
    property var actions: null             // DataSource-like: live, send(map), actionResult(id, ok, error)
    property int confirmTimeoutMs: 15000
    property int shopShowMs: 3000
    signal failed(string text)
    signal closeRequested()

    property int ingPage: 0
    property int stepPage: 0
    readonly property int ingPages: Math.max(1, plan.ings.length)
    readonly property int stepPages: Math.max(1, plan.steps.length)

    readonly property var recipe: (cooking && cooking.recipe) || ({})
    readonly property var ingredients: recipe.ingredients || []
    readonly property var steps: recipe.steps || []
    readonly property bool canShop: !!(cooking && cooking.canShop)
    readonly property string recipeId: recipe.id === undefined ? "" : String(recipe.id)

    // ---- geometry (card coordinates)
    readonly property real titleCapTop: Theme.capTop(Theme.h3[0], Theme.h3[1], Theme.serifCap)
    property bool loading: false           // only the tapped title yet: the add-on hasn't answered
    readonly property bool hasMeta: !!recipe.meta || loading       // loading: most recipes have one
    readonly property real metaTop: Theme.h3[1] + Theme.px(4)
    readonly property real bodyTop: bodyTopFor(hasMeta)
    readonly property real ingTop: ingTopFor(hasMeta)
    readonly property real ingW: Theme.px(180)
    readonly property real ingGap: Theme.px(6)                       // row pitch: its lines + 6
    readonly property real ingTextW: ingW
    readonly property real stepsX: ingW + Theme.columnGutter         // x 228 on the canvas
    readonly property real stepsW: width - stepsX
    readonly property real stepLine: Theme.px(22)
    readonly property real stepGap: Theme.px(12)
    readonly property real stepsTop: stepsTopFor(ingTop)
    property real bodyX: Theme.px(20)                                // the step text, after its number
    // A pager's chevron ink ends on the card's bottom edge; a column that pages stops above its tap areas.
    readonly property real pagerTop: height - stepPager.inkBottom

    // As functions too, so relayout() can work from `cooking` before the bindings above catch up.
    function bodyTopFor(meta) { return meta ? metaTop + Theme.text[1] + Theme.px(18) : Theme.h3[1] + Theme.px(14); }
    function ingTopFor(meta) { return bodyTopFor(meta) + Theme.label[1] + Theme.px(6); }
    // The first step's capitals level with the first ingredient's.
    function stepsTopFor(top) {
        return top + Theme.capTop(Theme.text[0], Theme.text[1], Theme.sansCap) - Theme.capTop(Theme.text[0], Theme.px(22), Theme.serifCap);
    }

    // ---- text
    function esc(s) {
        return String(s === undefined || s === null ? "" : s)
            .replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/\n/g, "<br>");
    }
    function ingHtml(i) {
        const q = String(i.quantity || "").trim();
        return (q ? "<b>" + esc(q) + "</b> " : "") + esc(i.text);
    }
    // The step's text with each duration as a link to its index ("0", "1"…), bold and underlined.
    function stepHtml(s) {
        const text = String((s && s.text) || "");
        const ds = ((s && s.durations) || []).map((d, k) => ({ k: k, start: d.start, end: d.end }))
            .filter(d => d.start >= 0 && d.end > d.start && d.end <= text.length)
            .sort((a, b) => a.start - b.start);
        let out = "", at = 0;
        for (const d of ds) {
            if (d.start < at) continue;                         // overlapping: keep the first
            out += esc(text.slice(at, d.start)) + "<a href=\"" + d.k + "\"><b><u>" + esc(text.slice(d.start, d.end)) + "</u></b></a>";
            at = d.end;
        }
        return out + esc(text.slice(at));
    }

    // ---- measuring and paging
    Txt {
        id: ingProbe
        visible: false
        wrapMode: Text.Wrap
        maximumLineCount: 2
        textFormat: Text.StyledText
    }
    Txt {
        id: stepProbe
        visible: false
        wrapMode: Text.Wrap
        textFormat: Text.StyledText
        font.family: Theme.serif
        font.weight: Font.Medium
        lineBox: card.stepLine
    }
    TextMetrics {
        id: numProbe
        font.family: Theme.serif
        font.weight: Font.Bold
        font.pixelSize: Theme.text[0]
    }

    // {ings: [[{i, y, h}]], steps: [[{i, y, h, maxLines}]]}: y from the column's top.
    property var plan: ({ ings: [], steps: [] })
    property string _planKey: ""
    property bool _ready: false

    // Cut heights into chunks of at most `avail`; an item taller than that sits alone, cut to whole lines.
    function chunks(heights, gap, avail, line) {
        const out = [];
        let cur = [], y = 0;
        heights.forEach((h, i) => {
            let top = cur.length ? y + gap : 0;
            if (cur.length && top + h > avail) {
                out.push(cur);
                cur = [];
                top = 0;
            }
            const tall = h > avail;
            const lines = tall ? Math.max(1, Math.floor(avail / line)) : 1000000;
            cur.push({ i: i, y: top, h: tall ? lines * line : h, maxLines: lines });
            y = top + (tall ? lines * line : h);
        });
        if (cur.length) out.push(cur);
        return out;
    }
    function relayout() {
        if (!_ready || width <= 0 || height <= 0) return;
        const r = (cooking && cooking.recipe) || {};
        const ings = r.ingredients || [], sts = r.steps || [];
        const top = ingTopFor(!!r.meta || loading), sTop = stepsTopFor(top);
        let numW = 0;
        for (let n = 1; n <= sts.length; n++) {
            numProbe.text = String(n);
            numW = Math.max(numW, numProbe.advanceWidth);
        }
        bodyX = Math.max(Theme.px(20), Math.ceil(numW + Theme.px(8)));
        ingProbe.width = ingTextW;
        stepProbe.width = width - stepsX - bodyX;
        const key = JSON.stringify([width, height, top, ingProbe.width, stepProbe.width,
                                    ings.map(i => [i.quantity, i.text]), sts.map(s => [s.text, s.durations])]);
        if (key === _planKey) return;
        _planKey = key;
        const ih = ings.map(i => {
            ingProbe.text = ingHtml(i);
            return Math.min(2, Math.max(1, ingProbe.lineCount)) * Theme.text[1];
        });
        const sh = sts.map(s => {
            stepProbe.text = stepHtml(s);
            return Math.max(1, stepProbe.lineCount) * stepLine;
        });
        // Down to the card's bottom; above the pager when the column pages.
        let ingChunks = chunks(ih, ingGap, height - top, Theme.text[1]);
        if (ingChunks.length > 1)
            ingChunks = chunks(ih, ingGap, pagerTop - top, Theme.text[1]);
        let stepChunks = chunks(sh, stepGap, height - sTop, stepLine);
        if (stepChunks.length > 1)
            stepChunks = chunks(sh, stepGap, pagerTop - sTop, stepLine);
        plan = { ings: ingChunks, steps: stepChunks };
        if (ingPage >= ingPages) ingPage = ingPages - 1;
        if (stepPage >= stepPages) stepPage = stepPages - 1;
    }
    onCookingChanged: { settle(); relayout(); }
    onLoadingChanged: relayout()
    onWidthChanged: relayout()
    onHeightChanged: relayout()
    Component.onCompleted: { _ready = true; relayout(); }

    // A different recipe starts on its first page with nothing local.
    onRecipeIdChanged: {
        ingPage = 0;
        stepPage = 0;
        crossLocal = {};
        crossReqs = {};
        shopShown = {};
        shopReqs = {};
        crossTimer.stop();
    }

    // ---- crossing off
    property var crossLocal: ({})          // ingredient id -> crossed, until a push agrees
    property var crossReqs: ({})           // ingredient id -> action id
    function shownCrossed(i) { return crossLocal[i.id] !== undefined ? crossLocal[i.id] : !!i.crossed; }
    function without(m, k) { const o = Object.assign({}, m); delete o[k]; return o; }
    function settle() {
        const byId = {};
        for (const i of ((cooking && cooking.recipe && cooking.recipe.ingredients) || [])) byId[i.id] = i;
        let local = crossLocal, reqs = crossReqs;
        for (const id in crossLocal) {
            if (!byId[id] || !!byId[id].crossed === crossLocal[id]) {
                local = without(local, id);
                reqs = without(reqs, id);
            }
        }
        crossLocal = local;
        crossReqs = reqs;
        if (Object.keys(reqs).length === 0) crossTimer.stop();
    }
    function revertCross(id) {
        crossLocal = without(crossLocal, id);
        crossReqs = without(crossReqs, id);
    }
    function cross(i) {
        if (!i || i.id === undefined) return;
        const want = !shownCrossed(i);
        crossLocal = Object.assign({}, crossLocal, { [i.id]: want });
        if (!(actions && actions.live)) return;
        const id = actions.send({ action: "cooking.cross", ingredient: i.id, crossed: want });
        if (id < 0) {
            revertCross(i.id);
            failed("Cross-off failed");
            return;
        }
        crossReqs = Object.assign({}, crossReqs, { [i.id]: id });
        crossTimer.restart();
    }
    Timer {
        id: crossTimer
        interval: card.confirmTimeoutMs
        onTriggered: {
            const ids = Object.keys(card.crossReqs);
            ids.forEach(id => card.revertCross(id));
            if (ids.length) card.failed("Cross-off failed");
        }
    }

    // ---- shopping list
    property var shopShown: ({})           // ingredient id -> until (ms): the check shows
    property var shopReqs: ({})            // action id -> ingredient id, until its result
    function shop(i) {
        if (!(actions && actions.live)) return;
        const id = actions.send({ action: "cooking.shop", ingredient: i.id });
        if (id < 0) {
            failed("List failed");
            return;
        }
        shopShown = Object.assign({}, shopShown, { [i.id]: Date.now() + shopShowMs });
        shopReqs = Object.assign({}, shopReqs, { [id]: i.id });
        shopTimer.restart();
    }
    Timer {
        id: shopTimer
        interval: Math.max(1, Object.keys(card.shopShown).length
                              ? Math.min(...Object.values(card.shopShown)) - Date.now() : 1)
        onTriggered: {
            const now = Date.now(), keep = {};
            for (const id in card.shopShown)
                if (card.shopShown[id] > now) keep[id] = card.shopShown[id];
            card.shopShown = keep;
            if (Object.keys(keep).length) restart();
        }
    }

    // ---- step timers
    property var timerReqs: ({})           // action id -> true, until its result
    function startTimer(step, duration) {
        if (!(actions && actions.live)) return;
        const id = actions.send({ action: "cooking.timer", step: step, duration: duration });
        if (id < 0) {
            failed("Timer failed");
            return;
        }
        timerReqs = Object.assign({}, timerReqs, { [id]: true });
    }
    // A tap in the method column: the duration under it on the nearest line whose
    // centre is within 22 px (so each duration is a 44 px tall target, also
    // where it wraps onto a second line). Lines whose centres tie go top first.
    function tapMethod(x, y) {
        const hits = [];
        for (let k = 0; k < stepRepeater.count; k++) {
            const row = stepRepeater.itemAt(k);
            if (!row) continue;
            const body = row.bodyText, p = methodArea.mapToItem(body, x, y);
            const top = body.baselineOffset - Theme.baselineIn(Theme.text[0], stepLine);   // line 0's box, in body coordinates
            for (let l = 0; l < body.lineCount; l++) {
                const cy = top + (l + 0.5) * stepLine, d = Math.abs(p.y - cy);
                if (d <= Theme.px(22)) hits.push({ d: d, body: body, x: p.x, cy: cy, step: row.stepIndex });
            }
        }
        hits.sort((a, b) => a.d - b.d);
        for (const h of hits) {
            const href = h.body.linkAt(h.x, h.cy);
            if (href !== "") {
                startTimer(h.step, Number(href));
                return;
            }
        }
    }

    Connections {
        target: card.actions
        ignoreUnknownSignals: true
        function onActionResult(id, ok, error) {
            if (card.shopReqs[id] !== undefined) {
                const ing = card.shopReqs[id];
                card.shopReqs = card.without(card.shopReqs, id);
                if (!ok) {
                    card.shopShown = card.without(card.shopShown, ing);
                    card.failed("List failed");
                }
                return;
            }
            if (card.timerReqs[id]) {
                card.timerReqs = card.without(card.timerReqs, id);
                if (!ok) card.failed("Timer failed");
                return;
            }
            if (ok) return;
            for (const ing in card.crossReqs) {
                if (card.crossReqs[ing] === id) {
                    card.revertCross(ing);
                    card.failed("Cross-off failed");
                    return;
                }
            }
        }
    }

    // ---- header
    Txt {
        id: title
        objectName: "title"
        width: close.x - Theme.px(4)
        boxTop: 0
        text: card.recipe.name || ""
        elide: Text.ElideRight
        maximumLineCount: 1
        font.family: Theme.serif
        font.weight: Font.Bold
        font.pixelSize: Theme.h3[0]
        lineBox: Theme.h3[1]
    }
    // The glyph's right edge on the card's, centred on the title's capitals.
    IconButton {
        id: close
        objectName: "close"
        x: card.width - width + (width - Theme.px(24)) / 2
        y: card.titleCapTop + Theme.serifCap * Theme.h3[0] / 2 - height / 2
        iconName: "close-grey"
        onClicked: card.closeRequested()
    }
    Txt {
        objectName: "meta"
        visible: card.hasMeta
        width: card.width
        boxTop: card.metaTop
        text: card.recipe.meta || ""
        elide: Text.ElideRight
        color: Theme.grey
    }

    // The stand-in: one grey line where the first step goes.
    Txt {
        objectName: "loading"
        visible: card.loading
        x: card.stepsX
        boxTop: card.ingTop
        text: "Loading…"
        color: Theme.grey
    }

    SectionLabel { objectName: "ingredientsLabel"; visible: card.ingredients.length > 0; boxTop: card.bodyTop; text: "Ingredients" }
    SectionLabel { objectName: "methodLabel"; visible: card.steps.length > 0; x: card.stepsX; boxTop: card.bodyTop; text: "Method" }

    // ---- ingredients
    Repeater {
        model: card.plan.ings[card.ingPage] || []
        delegate: Item {
            id: row
            required property var modelData
            readonly property int ingIndex: modelData.i
            readonly property var ingredient: card.ingredients[ingIndex] || ({})
            readonly property bool crossed: card.crossLocal[ingredient.id] !== undefined ? card.crossLocal[ingredient.id] : !!ingredient.crossed
            readonly property bool checked: card.shopShown[ingredient.id] !== undefined
            objectName: "ing" + ingIndex
            y: card.ingTop + modelData.y
            width: card.ingW
            height: modelData.h
            // The middle of the first line's capitals: the check centres on it.
            readonly property real markY: Theme.baselineIn(Theme.text[0], Theme.text[1]) - Theme.sansCap * Theme.text[0] / 2

            Txt {
                objectName: "ingText"
                width: card.ingTextW
                boxTop: 0
                wrapMode: Text.Wrap
                maximumLineCount: 2
                elide: Text.ElideRight
                textFormat: Text.StyledText
                text: card.ingHtml(row.ingredient)
                font.strikeout: row.crossed
                color: row.crossed ? Theme.grey : Theme.ink
            }
            // A tap crosses off; a long press (as the time's) adds to the
            // shopping list instead, and never crosses.
            MouseArea {
                objectName: "crossArea"
                y: -card.ingGap / 2
                width: card.ingTextW
                height: row.height + card.ingGap
                pressAndHoldInterval: 800
                onClicked: card.cross(row.ingredient)
                onPressAndHold: if (card.canShop) card.shop(row.ingredient)
            }
            // Added: a grey check in the gutter beside the row, so the text doesn't move.
            Icon {
                objectName: "shopCheck"
                visible: card.canShop && row.checked
                x: card.ingW + Theme.px(6)
                y: row.markY - height / 2
                name: "check-grey"
            }
        }
    }

    // ---- method
    Repeater {
        id: stepRepeater
        model: card.plan.steps[card.stepPage] || []
        delegate: Item {
            id: step
            required property var modelData
            readonly property int stepIndex: modelData.i
            objectName: "step" + stepIndex
            x: card.stepsX
            y: card.stepsTop + modelData.y
            width: card.stepsW
            height: Math.max(1, body.lineCount) * card.stepLine     // its line boxes (the last line's descent aside)
            readonly property Item bodyText: body               // for tapMethod()

            Txt {
                objectName: "stepNumber"
                boxTop: 0
                text: String(step.stepIndex + 1)
                font.family: Theme.serif
                font.weight: Font.Bold
                lineBox: card.stepLine
            }
            Txt {
                id: body
                objectName: "stepBody"
                x: card.bodyX
                width: step.width - x
                boxTop: 0
                wrapMode: Text.Wrap
                maximumLineCount: step.modelData.maxLines
                elide: Text.ElideRight
                textFormat: Text.StyledText
                text: card.stepHtml(card.steps[step.stepIndex])
                linkColor: Theme.ink
                font.family: Theme.serif
                font.weight: Font.Medium
                lineBox: card.stepLine
            }
        }
    }

    // Over the whole method column, so neighbouring steps' 44 px targets don't fight over the gap.
    MouseArea {
        id: methodArea
        x: card.stepsX
        y: card.stepsTop - Theme.px(11)
        width: card.stepsW
        height: card.height - y
        onClicked: mouse => card.tapMethod(mouse.x, mouse.y)
    }

    function turnIng(delta) {
        const p = ingPage + delta;
        if (p >= 0 && p < ingPages) ingPage = p;
    }
    function turnSteps(delta) {
        const p = stepPage + delta;
        if (p >= 0 && p < stepPages) stepPage = p;
    }
    // Swipes over a column turn its page.
    SwipeZone {
        objectName: "ingZone"
        y: card.bodyTop
        width: card.ingW + Theme.columnGutter / 2
        height: card.height - y
        onSwiped: kind => card.turnIng(kind === "up" ? 1 : kind === "down" ? -1 : 0)
    }
    SwipeZone {
        objectName: "methodZone"
        x: card.stepsX - Theme.columnGutter / 2
        y: card.bodyTop
        width: card.width - x
        height: card.height - y
        onSwiped: kind => card.turnSteps(kind === "up" ? 1 : kind === "down" ? -1 : 0)
    }

    readonly property var pagers: [ingPager, stepPager]       // for CookingView's tap-area clip

    // The ingredients' pager, its tap areas inside the column (the › glyph about 15 short of its edge).
    Pager {
        id: ingPager
        objectName: "ingPager"
        visible: card.ingPages > 1
        x: card.ingW - width
        y: card.height - inkBottom
        page: card.ingPage
        pages: card.ingPages
        onTurned: p => card.ingPage = p
    }
    Pager {
        id: stepPager
        objectName: "methodPager"
        visible: card.stepPages > 1
        x: card.width + Theme.px(15) - width             // the › glyph about level with the card's edge
        y: card.height - inkBottom
        page: card.stepPage
        pages: card.stepPages
        onTurned: p => card.stepPage = p
    }
}
