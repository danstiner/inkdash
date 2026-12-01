import QtQuick
import QtTest
import inkdash

// The cooking view: the recipe card or the picker over columns 1-2, the side
// column in column 3 (docs/superpowers/specs/2026-11-28-recipe-card-design.md).
Item {
    id: root
    width: 1872; height: 1404

    readonly property real frameW: 2 * Math.floor((Theme.canvasWidth - 2 * Theme.pad - 2 * Theme.columnGutter) / 3) + Theme.columnGutter
    readonly property real frameH: Theme.canvasHeight - 2 * Theme.pad

    Component {
        id: fakeC
        QtObject {
            property bool live: true
            property var sent: []
            property int nextId: 1
            property bool refuse: false
            signal actionResult(int id, bool ok, string error)
            function resolve(path) { return "http://stub/" + path; }
            function send(a) {
                if (refuse) return -1;
                const id = nextId++;
                sent = sent.concat([{ id: id, a: a }]);
                return id;
            }
        }
    }
    // Counts refreshSoon() calls (RefreshPolicy's only use here).
    Component { id: policyC; QtObject { property int soon: 0; function refreshSoon() { soon++; } } }
    Component {
        id: dashC
        Dashboard {
            failureMs: 5000; cookingTimeoutMs: 300
            d: root.base()
            now: new Date(2026, 10, 26, 14, 47); art: undefined; artBase: ""
        }
    }
    Component {
        id: cardC
        RecipeCard {
            width: root.frameW; height: root.frameH
            confirmTimeoutMs: 300; shopShowMs: 300
        }
    }
    Component {
        id: pickerC
        RecipePicker {
            width: root.frameW; height: root.frameH
        }
    }
    Component { id: pagerC; Pager {} }
    Component { id: spyC; SignalSpy {} }
    Component { id: probeC; TextMetrics { font.family: Theme.sans; font.pixelSize: Theme.text[0]; font.weight: Font.Bold } }
    Component { id: serifC; TextMetrics { font.family: Theme.serif; font.pixelSize: Theme.text[0]; font.weight: Font.Medium } }
    SignalSpy { id: failedSpy; signalName: "failed" }
    SignalSpy { id: closeSpy; signalName: "closeRequested" }
    SignalSpy { id: openSpy; signalName: "openRequested" }

    // ---- data
    function base() {
        return {
            summary: "Rain later.",
            cards: [
                { type: "climate", entity: "climate.hallway", mode: "heat", action: "idle", current: 66, heatTo: 68, coolTo: 76 },
                { type: "actions", label: "Actions", buttons: [{ kind: "cook", name: "Cook" }] },
                { type: "car", battery: 72, limit: 80, line: "" },
                { type: "status", label: "Home", rows: [{ icon: "car", text: "EV 72%", strong: false, hideWith: "car" }] }
            ]
        };
    }
    function withCooking(cooking, extra) { return Object.assign(base(), { cooking: cooking }, extra || {}); }
    function dur(text, phrase, seconds) {
        const s = text.indexOf(phrase);
        if (s < 0) throw new Error("no '" + phrase + "' in " + text);
        return { start: s, end: s + phrase.length, seconds: seconds || 60 };
    }
    function step(text, phrases) { return { text: text, durations: (phrases || []).map(p => dur(text, p)) }; }
    function ing(id, quantity, text, crossed) { return { id: id, quantity: quantity, text: text, crossed: !!crossed }; }
    function ribs(extra) {
        return Object.assign({
            view: "recipe", canShop: true,
            recipe: {
                id: "ribs", name: "Red Wine Braised Short Ribs", meta: "Serves 4 · 3 hr 30 min",
                photo: { key: "ribs", rev: "1" },
                ingredients: [
                    ing("i0", "4 lb", "bone-in short ribs", true), ing("i1", "2 tsp", "kosher salt", true),
                    ing("i2", "1 tsp", "black pepper"), ing("i3", "2 tbsp", "olive oil"), ing("i4", "1", "onion, diced"),
                    ing("i5", "2 cups", "dry red wine")
                ],
                steps: [
                    step("Season the ribs with the salt and pepper and let them sit while the oven heats to 325°F."),
                    step("Brown the ribs in the oil in a Dutch oven over medium-high heat, in batches, about 8 minutes a batch.", ["8 minutes"]),
                    step("Fry 8 minutes, rest 2 minutes.", ["8 minutes", "2 minutes"]),
                    step("Heat the oven to 325°F & wait <b>.")
                ]
            }
        }, extra || {});
    }
    function picker(extra) {
        return Object.assign({
            view: "picker",
            planned: [{ id: "p1", name: "Red Wine Braised Short Ribs", meal: "dinner" },
                      { id: "p2", name: "Lemon Ricotta Pancakes", meal: "side" }],
            recent: [{ id: "r1", name: "Weeknight Chicken Tikka Masala with a very long name that elides" },
                     { id: "r2", name: "Lemon Ricotta Pancakes" }],
            categories: [
                { name: "Dinner", recipes: [{ id: "d3", name: "Chili" }, { id: "d1", name: "Arroz con pollo" }, { id: "d2", name: "Braised ribs" }] },
                { name: "Soups", recipes: [{ id: "s1", name: "Black Bean Soup" }] }
            ]
        }, extra || {});
    }

    // ---- item helpers
    function find(it, name) {
        if (it.objectName === name) return it;
        for (const c of it.children) {
            const f = find(c, name);
            if (f) return f;
        }
        return null;
    }
    function visibleIn(it) {
        for (let p = it; p; p = p.parent)
            if (!p.visible) return false;
        return true;
    }
    // Visible items named `prefix` and a number ("ing3", "plannedRow0"), top to bottom.
    function rows(it, prefix) {
        const out = [], re = new RegExp("^" + prefix + "\\d*$");
        (function walk(x) {
            if (re.test(x.objectName) && x.visible) out.push(x);
            for (const c of x.children) walk(c);
        })(it);
        return out.sort((a, b) => a.mapToItem(it, 0, 0).y - b.mapToItem(it, 0, 0).y);
    }
    function texts(r) {
        const out = [];
        (function walk(it) {
            if (it.text !== undefined && it.visible && it.text !== "") out.push(it.text);
            for (const c of it.children) walk(c);
        })(r);
        return out;
    }
    function homeTexts(dash) { return texts(find(dash, "cookingHome")); }
    function dashHomeTexts(dash) { return texts(find(dash, "slot3")); }     // the Home card off the cooking view
    function cookButton(dash) {
        let out = null;
        (function walk(x) { if (x.iconName === "cook") out = x; for (const c of x.children) walk(c); })(find(dash, "slot1"));
        return out;
    }
    // Where an item's capitals start, in `to`'s coordinates.
    function capTop(item, cap, to) { return item.mapToItem(to, 0, item.baselineOffset).y - cap * item.font.pixelSize; }
    function baselineOf(item, to) { return item.mapToItem(to, 0, item.baselineOffset).y; }
    function leftOf(item, to) { return item.mapToItem(to, 0, 0).x; }
    function rightOf(item, to) { return item.mapToItem(to, item.width, 0).x; }
    function topOf(item, to) { return item.mapToItem(to, 0, 0).y; }
    function bottomOf(item, to) { return item.mapToItem(to, 0, item.height).y; }

    TestCase {
        name: "Cooking"
        when: windowShown

        function init() { failOnWarning(/.?/); }
        function near(actual, expected, msg) {
            verify(Math.abs(actual - expected) <= Theme.dp, (msg || "") + ": " + actual + " vs " + expected);
        }
        function tapOn(item) { mouseClick(item, item.width / 2, item.height / 2); }
        function dashWith(cooking, props, extra) {
            const fake = createTemporaryObject(fakeC, root);
            const dash = createTemporaryObject(dashC, root, Object.assign({ actions: fake }, props || {}));
            if (cooking) dash.d = withCooking(cooking, extra);
            return { dash: dash, fake: fake };
        }
        function card(cooking, props) {
            const fake = createTemporaryObject(fakeC, root);
            const c = createTemporaryObject(cardC, root, Object.assign({ actions: fake, cooking: cooking }, props || {}));
            failedSpy.target = c; failedSpy.clear();
            return { card: c, fake: fake };
        }
        function ingRow(c, id) { return rows(c, "ing").find(r => r.ingredient && r.ingredient.id === id); }
        function stepRow(c, i) { return rows(c, "step").find(r => r.stepIndex === i); }
        function lastSent(fake) { return fake.sent.length ? fake.sent[fake.sent.length - 1].a : null; }

        // ---- frame

        function test_cooking_hides_dashboard_and_refreshes() {
            const pol = createTemporaryObject(policyC, root);
            const t = dashWith(null, { policy: pol });
            const dash = t.dash;
            const normal = ["masthead", "summary", "events", "todo", "weather", "art", "slot0", "slot1", "slot2", "slot3"];
            for (const n of normal) verify(find(dash, n).visible, n);
            verify(!find(dash, "cookingView").visible);
            verify(!find(dash, "cookingHome").visible);
            compare(pol.soon, 0);

            dash.d = withCooking(picker());
            compare(pol.soon, 1);                               // opening: a full refresh
            for (const n of normal) verify(!find(dash, n).visible, n + " hidden while cooking");
            verify(find(dash, "cookingView").visible);
            verify(visibleIn(find(dash, "recipePicker")));
            verify(find(dash, "cookingHome").visible);
            // The Home card's EV row shows: the car card is off screen.
            verify(homeTexts(dash).indexOf("EV 72%") >= 0, homeTexts(dash));

            dash.d = withCooking(ribs());
            compare(pol.soon, 2);                               // the card replaces the picker
            verify(visibleIn(find(dash, "recipeCard")));
            dash.d = withCooking(ribs());                       // a push: no refresh
            compare(pol.soon, 2);

            dash.d = base();
            compare(pol.soon, 3);                               // closing
            for (const n of normal) verify(find(dash, n).visible, n + " back");
            verify(!find(dash, "cookingView").visible);
            verify(!find(dash, "cookingHome").visible);
        }

        function test_recipe_geometry() {
            const timer = { entity: "timer_list.k", id: "a", name: "Wine", status: "paused", finishesAt: null, remaining: 60 };
            const dash = dashWith(ribs(), {}, { activity: { timers: [timer], media: [] } }).dash;
            const c = find(dash, "recipeCard");
            // Frame: columns 1-2, y 16 to 584.
            near(leftOf(c, dash), Theme.px(16), "card x");
            near(topOf(c, dash), Theme.px(16), "card y");
            near(rightOf(c, dash), Theme.px(517.4), "card right");
            near(bottomOf(c, dash), Theme.px(584), "card bottom");

            const title = find(c, "title");
            compare(title.text, "Red Wine Braised Short Ribs");
            compare(title.font.family, Theme.serif);
            compare(title.font.weight, Font.Bold);
            compare(title.font.pixelSize, Theme.h3[0]);
            near(leftOf(title, dash), Theme.px(16), "title x");
            const titleCaps = capTop(title, Theme.serifCap, dash);
            near(titleCaps, Theme.px(16) + Theme.capTop(Theme.h3[0], Theme.h3[1], Theme.serifCap), "title caps");

            // × at the card's right edge, centred on the title's capitals, 54 x 44.
            const x = find(c, "close");
            compare(x.iconName, "close-grey");
            compare(x.width, Theme.px(54)); compare(x.height, Theme.px(44));
            near(rightOf(find(x, "icon"), dash), Theme.px(517.4), "× glyph right");
            near(topOf(x, dash) + x.height / 2, titleCaps + Theme.serifCap * Theme.h3[0] / 2, "× centred on caps");
            verify(rightOf(title, dash) <= leftOf(x, dash), "title ends before ×");

            const meta = find(c, "meta");
            verify(meta.visible);
            compare(meta.text, "Serves 4 · 3 hr 30 min");
            compare(meta.color, Theme.grey);
            compare(meta.font.family, Theme.sans);
            verify(capTop(meta, Theme.sansCap, dash) > baselineOf(title, dash), "meta under the title");

            // INGREDIENTS at x 16, METHOD at x 228, level; method to 517.4.
            const il = find(c, "ingredientsLabel"), ml = find(c, "methodLabel");
            compare(il.text, "Ingredients"); compare(ml.text, "Method");
            near(leftOf(il, dash), Theme.px(16), "INGREDIENTS x");
            near(leftOf(ml, dash), Theme.px(228), "METHOD x");
            near(baselineOf(il, dash), baselineOf(ml, dash), "labels level");
            verify(topOf(il, dash) > bottomOf(meta, dash));

            // Ingredients 180 wide, row pitch line + 6.
            const ings = rows(c, "ing");
            compare(ings.length, 6);
            near(leftOf(ings[0], dash), Theme.px(16), "ingredient x");
            near(ings[0].width, Theme.px(180), "ingredients width");
            near(topOf(ings[1], dash) - topOf(ings[0], dash), Theme.text[1] + Theme.px(6), "ingredient pitch");

            // Steps: number serif Bold, text serif Medium 16 on a 22 px line, 12 px apart.
            const s0 = stepRow(c, 0), s1 = stepRow(c, 1);
            const num = find(s0, "stepNumber"), body = find(s0, "stepBody");
            compare(num.text, "1");
            compare(num.font.family, Theme.serif); compare(num.font.weight, Font.Bold);
            compare(body.font.family, Theme.serif); compare(body.font.weight, Font.Medium);
            compare(body.font.pixelSize, Theme.text[0]);
            compare(body.lineHeight, Theme.px(22));
            near(leftOf(num, dash), Theme.px(228), "step number x");
            near(rightOf(body, dash), Theme.px(517.4), "method right edge");
            near(topOf(s1, dash) - bottomOf(s0, dash), Theme.px(12), "between steps");
            near(s0.height, body.lineCount * Theme.px(22), "a step is its lines");
            // The first step's capitals level with the first ingredient's.
            near(capTop(find(s0, "stepBody"), Theme.serifCap, dash), capTop(find(ings[0], "ingText"), Theme.sansCap, dash), "first rows level");

            // Side column: column 3.
            const sideX = Theme.pad + 2 * ((root.frameW - Theme.columnGutter) / 2 + Theme.columnGutter);
            const sideRight = sideX + (root.frameW - Theme.columnGutter) / 2;
            near(sideX, Theme.px(549.3), "side column x");
            const time = find(dash, "sideTime"), date = find(dash, "sideDate");
            compare(time.text, "2:47");
            compare(time.font.family, Theme.serifTime);
            compare(time.font.pixelSize, Theme.h1[0]);
            near(rightOf(time, dash), sideRight, "time right-aligned");
            near(capTop(time, Theme.timeCap, dash), titleCaps, "time caps level with title caps");
            compare(date.text, "Thursday, 26 November");
            compare(date.color, Theme.grey);
            near(rightOf(date, dash), sideRight, "date right-aligned");
            near(capTop(date, Theme.sansCap, dash), baselineOf(time, dash) + Theme.px(12), "date 12 under the time");

            const photo = find(dash, "photo");
            verify(photo.visible);
            near(leftOf(photo, dash), sideX, "photo x"); near(photo.width, sideRight - sideX, "photo width");
            near(topOf(photo, dash), baselineOf(date, dash) + Theme.px(16), "photo top");
            verify(String(photo.source).indexOf(encodeURIComponent("http://stub/recipe/ribs-side.png?v=1")) >= 0, photo.source);
            verify(String(photo.source).indexOf("image://art/crop/") === 0, photo.source);

            const panel = find(dash, "activity");
            verify(panel.visible);
            near(leftOf(panel, dash), sideX, "panel x");
            near(topOf(panel, dash), bottomOf(photo, dash) + Theme.px(16), "panel under the photo");
            near(bottomOf(panel, dash), Theme.px(457), "panel ends 32 above the Home card");
            // The photo only gets what the panel's rows don't need.
            near(panel.height, panel.timerHeight, "panel just fits its row");

            const home = find(dash, "cookingHome");
            near(leftOf(home, dash), sideX, "Home x");
            near(topOf(home, dash), Theme.px(489), "Home y");

            // One page each: no pagers.
            compare(c.ingPages, 1); compare(c.stepPages, 1);
            verify(!find(c, "ingPager").visible && !find(c, "methodPager").visible);
        }

        function test_photo_not_reloaded_when_panel_rows_change() {
            const timer = i => ({ entity: "timer_list.k", id: "t" + i, name: "T" + i, status: "paused", finishesAt: null, remaining: 60 });
            const dash = dashWith(ribs(), {}, { activity: { timers: [], media: [] } }).dash;
            const photo = find(dash, "photo");
            verify(photo.visible);
            const source = String(photo.source), w = photo.sourceSize.width, h = photo.sourceSize.height;
            // The largest box: the side column's width, from under the date to the panel's lowest top.
            compare(w, 549); compare(h, 789);
            near(photo.height, h, "the whole room with no rows");
            const tall = photo.height;
            dash.d = withCooking(ribs(), { activity: { timers: [timer(0)], media: [] } });
            verify(photo.visible);
            verify(photo.height < tall, "a row takes some of the room");
            compare(String(photo.source), source);
            compare(photo.sourceSize.width, w); compare(photo.sourceSize.height, h);
            compare(photo.fillMode, Image.PreserveAspectCrop);
            dash.d = withCooking(ribs(), { activity: { timers: [timer(0), timer(1)], media: [] } });
            compare(String(photo.source), source);
            compare(photo.sourceSize.width, w); compare(photo.sourceSize.height, h);
            dash.d = withCooking(ribs(), { activity: { timers: [], media: [] } });
            compare(String(photo.source), source);
            compare(photo.sourceSize.height, h);
        }

        function test_side_last_updated() {
            const panelRows = { activity: { timers: [{ entity: "timer_list.k", id: "a", name: "Wine", status: "paused", finishesAt: null, remaining: 60 }], media: [] } };
            const on = dashWith(ribs(), { online: false, lastMessageAt: new Date(2026, 10, 26, 10, 42), now: new Date(2026, 10, 26, 14, 47) }, panelRows).dash;
            const off = dashWith(ribs(), { now: new Date(2026, 10, 26, 14, 47) }, panelRows).dash;
            const lu = find(on, "sideLastUpdated"), date = find(on, "sideDate");
            verify(lu.visible);
            compare(lu.text, "Last updated 10:42");
            verify(lu.font.bold);
            compare(lu.boxTop, date.boxTop + Theme.text[1]);
            near(rightOf(lu, on), rightOf(date, on), "right-aligned like the date");
            verify(!find(off, "sideLastUpdated").visible);
            const cv = find(on, "cookingView"), cvOff = find(off, "cookingView");
            const pOn = find(on, "photo"), pOff = find(off, "photo");
            compare(pOn.sourceSize.height, pOff.sourceSize.height);
            compare(pOn.sourceSize.width, pOff.sourceSize.width);
            compare(String(pOn.source), String(pOff.source));
            near(cv.photoTop - cvOff.photoTop, Theme.text[1], "photo moves");
            near(cv.panelTop - cvOff.panelTop, 0, "under the photo the panel stays at the bottom");
            // with no photo the panel hangs from the head
            const bare = { view: "recipe", canShop: false,
                recipe: { id: "bare", name: "Toast", meta: "", photo: null, ingredients: [], steps: [step("Toast it.")] } };
            const b1 = dashWith(bare, { online: false, lastMessageAt: new Date(2026, 10, 26, 10, 42), now: new Date(2026, 10, 26, 14, 47) }, panelRows).dash;
            const b0 = dashWith(bare, { now: new Date(2026, 10, 26, 14, 47) }, panelRows).dash;
            near(find(b1, "cookingView").panelTop - find(b0, "cookingView").panelTop, Theme.text[1], "panel top moves");
            near(bottomOf(find(b1, "activity"), b1), Theme.px(457), "panel bottom");
            const panel = find(on, "activity");
            verify(bottomOf(panel, on) <= cv.panelBottom + 1, "panel ends above panelBottom");
        }

        function test_photo_hidden_under_60_px() {
            const timers = [0, 1, 2].map(i => ({ entity: "timer_list.k", id: "t" + i, name: "T" + i, status: "paused", finishesAt: null, remaining: 60 }));
            const dash = dashWith(ribs(), {}, { activity: { timers: timers, media: [] } }).dash;
            verify(!find(dash, "photo").visible);
            const date = find(dash, "sideDate"), panel = find(dash, "activity");
            near(topOf(panel, dash), baselineOf(date, dash) + Theme.px(16), "panel under the date");
            // and in the picker, never a photo
            dash.d = withCooking(picker());
            verify(!find(dash, "photo").visible);
        }

        function test_bare_recipe_no_meta_no_photo() {
            const bare = { view: "recipe", canShop: false,
                recipe: { id: "bare", name: "Toast", meta: "", photo: null, ingredients: [], steps: [step("Toast it.")] } };
            const timer = { entity: "timer_list.k", id: "a", name: "Wine", status: "paused", finishesAt: null, remaining: 60 };
            const dash = dashWith(bare, {}, { activity: { timers: [timer], media: [] } }).dash;
            const c = find(dash, "recipeCard");
            verify(!find(c, "meta").visible);
            // The labels move up under the title.
            const il = find(c, "ingredientsLabel");
            verify(topOf(il, dash) - bottomOf(find(c, "title"), dash) < Theme.px(20));
            compare(rows(c, "ing").length, 0);
            verify(!il.visible, "no INGREDIENTS over nothing");
            verify(find(c, "methodLabel").visible);
            compare(rows(c, "step").length, 1);
            verify(!find(dash, "photo").visible);
            const panel = find(dash, "activity");
            near(topOf(panel, dash), baselineOf(find(dash, "sideDate"), dash) + Theme.px(16), "panel under the date");
            near(bottomOf(panel, dash), Theme.px(457), "panel bottom");
        }

        function test_side_column_no_hero() {
            const player = { entity: "media_player.k", player: "Kitchen", title: "Song", artist: "Artist", state: "playing",
                             cover: { key: "c", rev: "1" }, canPrevious: true, canNext: true };
            const t = dashWith(null);
            const dash = t.dash;
            dash.d = Object.assign(base(), { activity: { timers: [], media: [player] } });
            const panel = find(dash, "activity");
            verify(panel.heroCase, "the hero off the cooking view");
            dash.d = withCooking(ribs(), { activity: { timers: [], media: [player] } });
            verify(!panel.heroCase, "never the hero while cooking");
            verify(panel.visible);
            compare(rows(panel, "mediaRow").length, 1);
            verify(!find(panel, "mediaHero"));
            near(panel.height, panel.mediaHeight, "the row's height only");
            near(bottomOf(panel, dash), Theme.px(457), "panel bottom");
        }

        // ---- ingredients

        function test_cross_toggles_and_sends() {
            const t = card(ribs());
            const c = t.card, fake = t.fake;
            const row = ingRow(c, "i4");
            const txt = find(row, "ingText");
            compare(txt.text, "<b>1</b> onion, diced");
            verify(!txt.font.strikeout);
            compare(txt.color, Theme.ink);
            verify(find(ingRow(c, "i0"), "ingText").font.strikeout);          // crossed in the data
            compare(find(ingRow(c, "i0"), "ingText").color, Theme.grey);

            tapOn(find(row, "crossArea"));
            verify(txt.font.strikeout, "crossed at once");
            compare(txt.color, Theme.grey);
            compare(lastSent(fake), { action: "cooking.cross", ingredient: "i4", crossed: true });

            // The add-on confirms; tap again to undo.
            const confirmed = ribs();
            confirmed.recipe.ingredients[4].crossed = true;
            c.cooking = confirmed;
            verify(txt.font.strikeout);
            tapOn(find(row, "crossArea"));
            verify(!txt.font.strikeout, "uncrossed at once");
            compare(lastSent(fake), { action: "cooking.cross", ingredient: "i4", crossed: false });
            // A failure puts it back and says so.
            fake.actionResult(fake.sent[fake.sent.length - 1].id, false, "x");
            verify(txt.font.strikeout, "reverted");
            compare(failedSpy.count, 1);
            compare(failedSpy.signalArguments[0][0], "Cross-off failed");

            // Refused (no bridge) and silence revert too.
            fake.refuse = true;
            tapOn(find(row, "crossArea"));
            verify(txt.font.strikeout);
            compare(failedSpy.count, 2);
            fake.refuse = false;
            tapOn(find(row, "crossArea"));
            verify(!txt.font.strikeout);
            tryVerify(() => txt.font.strikeout, 2000, "silence reverts");
            compare(failedSpy.count, 3);
        }

        function test_long_ingredient_wraps_to_two_lines() {
            const r = ribs();
            r.recipe.ingredients = [ing("a", "2 cups", "dry red wine, something full-bodied like a Cabernet or a Zinfandel or a Syrah, and more"),
                                    ing("b", "1", "onion")];
            const c = card(r).card;
            const a = ingRow(c, "a"), b = ingRow(c, "b");
            compare(find(a, "ingText").lineCount, 2);
            verify(find(a, "ingText").truncated, "elided after two lines");
            near(topOf(b, c) - topOf(a, c), 2 * Theme.text[1] + Theme.px(6), "a two-line row");
        }

        function longPress(item) {
            mousePress(item, item.width / 2, item.height / 2);
            wait(900);                                      // past the 800 ms hold
            mouseRelease(item, item.width / 2, item.height / 2);
        }

        function test_long_press_adds_to_the_list() {
            const t = card(ribs());
            const c = t.card, fake = t.fake;
            const row = ingRow(c, "i3");
            verify(!find(row, "plus"), "no + marks");
            near(find(row, "ingText").width, Theme.px(180), "the text keeps the row's width");
            const check = find(row, "shopCheck");
            verify(!check.visible);

            longPress(find(row, "crossArea"));
            compare(lastSent(fake), { action: "cooking.shop", ingredient: "i3" });
            compare(fake.sent.length, 1, "no cross-off too");
            verify(!find(row, "ingText").font.strikeout, "a long press doesn't cross");
            verify(check.visible, "a check at once");
            compare(check.name, "check-grey");
            compare(check.width, Theme.px(18));
            verify(leftOf(check, c) >= Theme.px(180) && rightOf(check, c) <= Theme.px(212) - Theme.px(4), "in the gutter, clear of the method");
            tryVerify(() => !check.visible, 2000, "the check goes");
            compare(failedSpy.count, 0);

            // A failure takes the check away early and says so.
            longPress(find(row, "crossArea"));
            verify(check.visible);
            fake.actionResult(fake.sent[fake.sent.length - 1].id, false, "x");
            verify(!check.visible);
            compare(failedSpy.count, 1);
            compare(failedSpy.signalArguments[0][0], "List failed");
            fake.refuse = true;
            longPress(find(row, "crossArea"));
            verify(!check.visible);
            compare(failedSpy.count, 2);
            fake.refuse = false;
            // A plain tap still crosses off.
            tapOn(find(row, "crossArea"));
            compare(lastSent(fake), { action: "cooking.cross", ingredient: "i3", crossed: true });
            verify(find(row, "ingText").font.strikeout);
        }

        function test_long_press_without_a_list_does_nothing() {
            const t = card(ribs({ canShop: false }));
            const c = t.card, fake = t.fake;
            const row = ingRow(c, "i4");
            longPress(find(row, "crossArea"));
            compare(fake.sent.length, 0);
            verify(!find(row, "ingText").font.strikeout, "not crossed");
            verify(!find(row, "shopCheck").visible);
            near(find(row, "ingText").width, Theme.px(180));
        }

        // ---- steps

        function test_duration_tap_sends_timer() {
            const t = card(ribs());
            const c = t.card, fake = t.fake;
            const body = find(stepRow(c, 2), "stepBody");
            compare(body.lineCount, 1);
            verify(body.text.indexOf("<u>8 minutes</u>") >= 0 && body.text.indexOf("<b>") >= 0, body.text);
            const m = createTemporaryObject(serifC, root);
            const w = (s, bold) => { m.font.weight = bold ? Font.Bold : Font.Medium; m.text = s; return m.advanceWidth; };
            const x2 = w("Fry ") + w("8 minutes", true) + w(", rest ") + w("2 minutes", true) / 2;
            const x1 = w("Fry ") + w("8 minutes", true) / 2;
            const cy = Theme.px(22) / 2;
            mouseClick(body, x2, cy);
            compare(lastSent(fake), { action: "cooking.timer", step: 2, duration: 1 });
            mouseClick(body, x1, cy);
            compare(lastSent(fake), { action: "cooking.timer", step: 2, duration: 0 });
            // At least 44 px tall, centred on the line.
            const n = fake.sent.length;
            mouseClick(body, x1, cy - Theme.px(21));
            mouseClick(body, x1, cy + Theme.px(21));
            compare(fake.sent.length, n + 2);
            compare(lastSent(fake), { action: "cooking.timer", step: 2, duration: 0 });
            // Step 2's one duration.
            const b1 = find(stepRow(c, 1), "stepBody");
            let hit = null;
            for (let l = 0; l < b1.lineCount && !hit; l++)
                for (let xx = 0; xx < b1.width && !hit; xx += Theme.px(4))
                    if (b1.linkAt(xx, (l + 0.5) * Theme.px(22)) !== "") hit = [xx, (l + 0.5) * Theme.px(22)];
            verify(hit, "the duration is laid out as a link");
            mouseClick(b1, hit[0] + Theme.px(4), hit[1]);
            compare(lastSent(fake), { action: "cooking.timer", step: 1, duration: 0 });
            // A refusal says so.
            fake.refuse = true;
            mouseClick(body, x1, cy);
            compare(failedSpy.count, 1);
            compare(failedSpy.signalArguments[0][0], "Timer failed");
            fake.refuse = false;
            mouseClick(body, x1, cy);
            fake.actionResult(fake.sent[fake.sent.length - 1].id, false, "x");
            compare(failedSpy.count, 2);
        }

        function test_wrapped_duration_takes_taps_on_both_lines() {
            const t = card(ribs());
            const c = t.card, fake = t.fake;
            // Grow the text before the duration until the duration breaks across two lines.
            let body = null, segs = null;
            for (let k = 20; k < 80 && !segs; k++) {
                const r = ribs();
                const text = "Braise " + "a ".repeat(k) + "for 2½ to 3 hours.";
                r.recipe.steps = [step(text, ["2½ to 3 hours"])];
                c.cooking = r;
                body = find(stepRow(c, 0), "stepBody");
                const found = [];
                for (let l = 0; l < body.lineCount; l++)
                    for (let xx = 0; xx < body.width; xx += Theme.px(2))
                        if (body.linkAt(xx, (l + 0.5) * Theme.px(22)) !== "") { found.push([xx + Theme.px(1), (l + 0.5) * Theme.px(22)]); break; }
                if (found.length === 2) segs = found;
            }
            verify(segs, "a wrapped duration");
            for (const s of segs) {
                const n = fake.sent.length;
                mouseClick(body, s[0], s[1]);
                compare(fake.sent.length, n + 1);
                compare(lastSent(fake), { action: "cooking.timer", step: 0, duration: 0 });
            }
        }

        function test_non_duration_text_not_tappable() {
            const t = card(ribs());
            const c = t.card, fake = t.fake;
            const body = find(stepRow(c, 2), "stepBody");
            const m = createTemporaryObject(serifC, root);
            const w = (s, bold) => { m.font.weight = bold ? Font.Bold : Font.Medium; m.text = s; return m.advanceWidth; };
            const cy = Theme.px(22) / 2;
            mouseClick(body, w("Fr"), cy);                                           // "Fry"
            mouseClick(body, w("Fry ") + w("8 minutes", true) + w(", re"), cy);     // "rest"
            mouseClick(body, body.width - Theme.px(4), cy);                           // past the end of the line
            mouseClick(find(stepRow(c, 0), "stepBody"), Theme.px(60), cy);          // a step without durations ("325°F")
            mouseClick(find(stepRow(c, 0), "stepNumber"), 2, cy);
            compare(fake.sent.length, 0);
            // The step text is escaped, not read as markup.
            const s3 = find(stepRow(c, 3), "stepBody");
            verify(s3.text.indexOf("&amp;") >= 0 && s3.text.indexOf("&lt;b&gt;") >= 0, s3.text);
        }

        // ---- pages

        function longRecipe(nIngs, nSteps) {
            const r = ribs();
            r.recipe.ingredients = [];
            for (let i = 0; i < nIngs; i++)
                r.recipe.ingredients.push(ing("x" + i, String(i + 1), i % 7 === 3 ? "celery stalks, diced finely, leaves kept for the garnish" : "item " + i));
            r.recipe.steps = [];
            for (let i = 0; i < nSteps; i++) {
                if (i === 6)
                    r.recipe.steps.push(step("Long. " + "Stir the pot slowly and keep stirring until it thickens. ".repeat(40)));
                else
                    r.recipe.steps.push(step("Simmer the sauce, stirring now and then, for 10 minutes until it coats a spoon.", ["10 minutes"]));
            }
            return r;
        }

        function test_long_recipe_pages_each_column_separately() {
            const r = longRecipe(30, 15);
            const pol = createTemporaryObject(policyC, root);
            const t = dashWith(r, { policy: pol });
            const dash = t.dash;
            const c = find(dash, "recipeCard");
            const soon = pol.soon;
            const ip = find(c, "ingPager"), mp = find(c, "methodPager");
            verify(c.ingPages > 1, "ingredient pages " + c.ingPages);
            verify(c.stepPages > 2, "method pages " + c.stepPages);
            verify(c.ingPages !== c.stepPages, "the columns need different counts here");
            verify(ip.visible && mp.visible);
            compare(find(ip, "count").text, "1 / " + c.ingPages);
            compare(find(mp, "count").text, "1 / " + c.stepPages);
            // Each at the bottom of its own column: the method's at the card's right, the
            // ingredients' right-aligned inside its 180 px, tap areas 44 px.
            near(rightOf(find(mp, "next"), c), c.width + Theme.px(15), "method pager right");
            near(rightOf(find(ip, "next"), c), Theme.px(180), "ingredient pager right");
            verify(leftOf(ip, c) >= 0, "ingredient pager inside its column");
            compare(find(ip, "next").width, Theme.px(44)); compare(find(ip, "next").height, Theme.px(44));
            near(baselineOf(find(ip, "count"), c), baselineOf(find(mp, "count"), c), "pagers level");
            // The chevrons' ink is on the canvas; the 44 px tap area may run a pixel or two off its edge.
            verify(bottomOf(ip, dash) - ip.height + ip.inkBottom <= Theme.canvasHeight);

            // Every ingredient and step once, none overlapping or under its pager.
            const seenIng = [], seenSteps = [];
            for (let p = 0; p < c.ingPages; p++) {
                c.ingPage = p;
                compare(find(ip, "count").text, (p + 1) + " / " + c.ingPages);
                const ings = rows(c, "ing");
                for (let i = 0; i < ings.length; i++) {
                    seenIng.push(ings[i].ingIndex);
                    verify(bottomOf(ings[i], c) <= topOf(ip, c) + 0.5, "ingredient " + ings[i].ingIndex + " runs into its pager");
                    if (i > 0) verify(topOf(ings[i], c) >= bottomOf(ings[i - 1], c), "ingredients overlap");
                }
            }
            for (let p = 0; p < c.stepPages; p++) {
                c.stepPage = p;
                const steps = rows(c, "step");
                for (let i = 0; i < steps.length; i++) {
                    seenSteps.push(steps[i].stepIndex);
                    verify(bottomOf(steps[i], c) <= topOf(mp, c) + 0.5, "step " + steps[i].stepIndex + " runs into the pager on page " + p);
                    if (i > 0) verify(topOf(steps[i], c) >= bottomOf(steps[i - 1], c) + Theme.px(12) - 1, "steps overlap");
                }
                if (steps.some(s => s.stepIndex === 6)) {
                    compare(steps.length, 1, "the over-tall step is alone");
                    verify(find(steps[0], "stepBody").truncated, "clipped");
                }
            }
            compare(seenIng, Array.from({ length: 30 }, (_, i) => i));
            compare(seenSteps, Array.from({ length: 15 }, (_, i) => i));   // each once: no step splits

            // Turning one column doesn't move the other, and isn't a full refresh.
            c.ingPage = 0; c.stepPage = 0;
            const firstIng = rows(c, "ing")[0].ingIndex, firstStep = rows(c, "step")[0].stepIndex;
            compare(find(find(mp, "prev"), "icon").name, "chevron-up-track");   // nothing before page 1
            compare(find(find(mp, "next"), "icon").name, "chevron-down");
            tapOn(find(mp, "next"));
            compare(c.stepPage, 1);
            compare(c.ingPage, 0);
            compare(rows(c, "ing")[0].ingIndex, firstIng, "ingredients stay");
            tapOn(find(ip, "next"));
            compare(c.ingPage, 1);
            compare(c.stepPage, 1);
            verify(rows(c, "ing")[0].ingIndex > firstIng);
            tapOn(find(mp, "prev"));
            compare(c.stepPage, 0);
            compare(c.ingPage, 1, "the method's turn leaves the ingredients' page");
            compare(rows(c, "step")[0].stepIndex, firstStep);
            tapOn(find(mp, "prev"));
            compare(c.stepPage, 0);
            compare(pol.soon, soon);

            // Pages hold over a push of the same recipe and reset for another one.
            c.ingPage = 1; c.stepPage = 2;
            dash.d = withCooking(r);
            compare(c.ingPage, 1); compare(c.stepPage, 2);
            const other = JSON.parse(JSON.stringify(r));
            other.recipe.id = "other";
            dash.d = withCooking(other);
            compare(c.ingPage, 0); compare(c.stepPage, 0);
            // A short recipe: one page each, no pagers.
            dash.d = withCooking(ribs());
            compare(c.ingPages, 1); compare(c.stepPages, 1);
            verify(!ip.visible && !mp.visible);
        }

        function test_recipe_zones_turn_separately() {
            const c = card(longRecipe(30, 15)).card;
            const iz = find(c, "ingZone"), mz = find(c, "methodZone");
            verify(iz && mz && iz.swipeZone === true && mz.swipeZone === true);
            verify(c.ingPages > 1 && c.stepPages > 1);
            compare(iz.x, 0); compare(iz.y, c.bodyTop);
            compare(iz.width, c.ingW + Theme.columnGutter / 2);
            compare(mz.x, c.stepsX - Theme.columnGutter / 2); compare(mz.y, c.bodyTop);
            compare(mz.x + mz.width, c.width);
            compare(mz.y + mz.height, c.height);
            iz.swiped("up");
            compare(c.ingPage, 1); compare(c.stepPage, 0);
            compare(find(find(c, "ingPager"), "count").text, "2 / " + c.ingPages);
            mz.swiped("up");
            compare(c.ingPage, 1); compare(c.stepPage, 1);
            compare(find(find(c, "methodPager"), "count").text, "2 / " + c.stepPages);
            mz.swiped("down"); compare(c.stepPage, 0);
            mz.swiped("down"); compare(c.stepPage, 0);
            iz.swiped("left"); compare(c.ingPage, 1);
            for (let i = 0; i < c.ingPages + 2; i++) iz.swiped("up");
            compare(c.ingPage, c.ingPages - 1);
            for (let i = 0; i < c.stepPages + 2; i++) mz.swiped("up");
            compare(c.stepPage, c.stepPages - 1);
            iz.swiped("up"); mz.swiped("up");
            compare(c.ingPage, c.ingPages - 1); compare(c.stepPage, c.stepPages - 1);
        }

        function test_picker_zone_turns() {
            const recipes = [];
            for (let i = 0; i < 30; i++) recipes.push({ id: "q" + i, name: "Recipe " + i });
            const p = createTemporaryObject(pickerC, root, { cooking: picker({ categories: [{ name: "All", recipes: recipes }] }) });
            const z = find(p, "listZone");
            verify(z && z.swipeZone === true);
            compare(z.x, 0); compare(z.y, p.browseTop); compare(z.width, p.width);
            compare(z.y + z.height, p.height);
            verify(p.pages > 1);
            z.swiped("up"); compare(p.page, 1);
            z.swiped("down"); compare(p.page, 0);
            z.swiped("down"); compare(p.page, 0);
            for (let i = 0; i < p.pages + 2; i++) z.swiped("up");
            compare(p.page, p.pages - 1);
            z.swiped("left"); compare(p.page, p.pages - 1);
        }

        function test_only_the_column_that_needs_it_pages() {
            // Many ingredients, few steps: only the ingredients' pager.
            const c = card(longRecipe(30, 2)).card;
            verify(c.ingPages > 1);
            compare(c.stepPages, 1);
            verify(find(c, "ingPager").visible && !find(c, "methodPager").visible);
            // Many steps, few ingredients: only the method's; the ingredients run to the bottom.
            c.cooking = longRecipe(3, 15);
            compare(c.ingPages, 1);
            verify(c.stepPages > 1);
            verify(!find(c, "ingPager").visible && find(c, "methodPager").visible);
            // Ingredients that just fit down to the bottom don't page.
            let n = 3;
            while (n < 40) {
                c.cooking = longRecipe(n + 1, 2);
                if (c.ingPages > 1) break;
                n++;
            }
            c.cooking = longRecipe(n, 2);
            compare(c.ingPages, 1);
            const ings = rows(c, "ing");
            compare(ings.length, n);
            verify(bottomOf(ings[ings.length - 1], c) > c.height - find(c, "ingPager").inkBottom, "uses the room a pager would take");
        }

        function test_pager_up_down_icons() {
            let p = createTemporaryObject(pagerC, root, { page: 0, pages: 3 });
            compare(find(find(p, "prev"), "icon").name, "chevron-up-track");
            compare(find(find(p, "next"), "icon").name, "chevron-down");
            p = createTemporaryObject(pagerC, root, { page: 2, pages: 3 });
            compare(find(find(p, "prev"), "icon").name, "chevron-up");
            compare(find(find(p, "next"), "icon").name, "chevron-down-track");
            const ic = find(find(p, "next"), "icon");
            compare(ic.width, Theme.px(20));
            near(ic.x, (Theme.px(44) - ic.width) / 2, "icon centred x");
            near(ic.y, (Theme.px(44) - ic.height) / 2, "icon centred y");
        }

        function test_pager_taps_only_when_on() {
            const p = createTemporaryObject(pagerC, root, { page: 0, pages: 3 });
            const spy = createTemporaryObject(spyC, root, { target: p, signalName: "turned" });
            tapOn(find(p, "prev"));
            compare(spy.count, 0);
            tapOn(find(p, "next"));
            compare(spy.count, 1);
            compare(spy.signalArguments[0][0], 1);
        }

        function test_pager_ink_bottom() {
            const p = createTemporaryObject(pagerC, root, { page: 1, pages: 3 });
            for (const n of ["prev", "next"]) {
                const ch = find(p, n), ic = find(ch, "icon");
                compare(ch.inkBottom, ic.y + ic.height * 18 / 24);
            }
            compare(p.inkBottom, find(p, "next").inkBottom);
        }

        function test_pager_icon_pixels() {
            const p = createTemporaryObject(pagerC, root, { page: 1, pages: 3 });
            const nx = find(p, "next");
            const img = grabImage(p);
            const k = img.width / p.width;   // grabbed pixels per item pixel (1 on the device)
            let x0 = 1e9, x1 = -1, y0 = 1e9, y1 = -1;
            for (let y = 0; y < img.height; y++)
                for (let x = Math.floor(nx.x * k); x < Math.ceil((nx.x + nx.width) * k) && x < img.width; x++)
                    if (img.red(x, y) < 128) { x0 = Math.min(x0, x); x1 = Math.max(x1, x); y0 = Math.min(y0, y); y1 = Math.max(y1, y); }
            verify(x1 >= 0, "has ink");
            const w = (x1 - x0 + 1) / k, h = (y1 - y0 + 1) / k;
            verify(Math.abs((y1 + 1) / k - nx.inkBottom) <= 1, "ink bottom " + (y1 + 1) / k + " vs " + nx.inkBottom);
            verify(w >= 28 && w <= 36, "width " + w);
            verify(h >= 17 && h <= 23, "height " + h);
            verify(w > h);
        }

        // The chevrons' ink ends on the frame's bottom edge, not below it.
        function test_pager_ink_on_bottom_edge() {
            const c = card(longRecipe(30, 15)).card;
            const picks = [];
            for (const n of ["ingPager", "methodPager"]) picks.push({ pager: find(c, n), frame: c, name: n });
            const recipes = [];
            for (let i = 0; i < 30; i++) recipes.push({ id: "q" + i, name: "Recipe " + i });
            const p = createTemporaryObject(pickerC, root, { cooking: picker({ categories: [{ name: "All", recipes: recipes }] }) });
            picks.push({ pager: find(p, "pager"), frame: p, name: "pager" });
            // Real pixels: the lowest dark row under each pager's chevrons.
            for (const q of picks) {
                verify(q.pager.visible, q.name + " shows");
                const img = grabImage(q.frame);
                const x0 = Math.max(0, Math.floor(q.pager.x)), x1 = Math.min(img.width, Math.ceil(q.pager.x + q.pager.width));
                let low = -1;
                for (let y = img.height - 1; y >= Math.floor(q.pager.y) && low < 0; y--)
                    for (let x = x0; x < x1; x++)
                        if (img.red(x, y) < 160) { low = y; break; }
                verify(low >= 0, q.name + " has ink");
                const edge = low + 1;
                verify(edge <= q.frame.height, q.name + " ink below the frame: " + edge + " vs " + q.frame.height);
                verify(edge >= q.frame.height - 1, q.name + " ink short of the edge: " + edge + " vs " + q.frame.height);
            }
        }

        // ---- close

        function test_close_switches_at_once() {
            const pol = createTemporaryObject(policyC, root);
            const t = dashWith(ribs(), { policy: pol });
            const dash = t.dash, fake = t.fake;
            let soon = pol.soon;
            tapOn(find(find(dash, "recipeCard"), "close"));
            compare(lastSent(fake), { action: "cooking.close" });
            verify(!find(dash, "cookingView").visible, "the dashboard at once");
            verify(find(dash, "masthead").visible);
            compare(pol.soon, ++soon, "one refresh");
            // A push that still has the recipe is stale: the dashboard stays.
            dash.d = withCooking(ribs());
            verify(!find(dash, "cookingView").visible);
            compare(pol.soon, soon);
            fake.actionResult(fake.sent[0].id, true, "");
            verify(!find(dash, "cookingView").visible);
            // The add-on agrees; nothing is pending any more, so a later `cooking` shows.
            dash.d = base();
            compare(pol.soon, soon);
            dash.d = withCooking(ribs());
            verify(visibleIn(find(dash, "recipeCard")));
            compare(pol.soon, ++soon);

            // A failed close shows the card again, says so, and counts as a view change.
            tapOn(find(find(dash, "recipeCard"), "close"));
            compare(pol.soon, ++soon);
            fake.actionResult(fake.sent[fake.sent.length - 1].id, false, "x");
            verify(visibleIn(find(dash, "recipeCard")), "back on the card");
            compare(pol.soon, ++soon);
            verify(homeTexts(dash).indexOf("Close failed") >= 0, homeTexts(dash));

            // Refused: nothing moves.
            dash.failures = [];
            fake.refuse = true;
            tapOn(find(find(dash, "recipeCard"), "close"));
            verify(visibleIn(find(dash, "recipeCard")));
            compare(pol.soon, soon);
            verify(homeTexts(dash).indexOf("Close failed") >= 0);
            fake.refuse = false;

            // From the picker too; silence follows the add-on, which still shows the picker.
            dash.failures = [];
            dash.d = withCooking(picker());
            compare(pol.soon, ++soon);
            compare(find(find(dash, "recipePicker"), "close").iconName, "close-grey");
            tapOn(find(find(dash, "recipePicker"), "close"));
            compare(lastSent(fake), { action: "cooking.close" });
            verify(!find(dash, "cookingView").visible);
            compare(pol.soon, ++soon);
            dash.d = withCooking(picker());                 // stale
            verify(!find(dash, "cookingView").visible);
            tryVerify(() => find(dash, "cookingView").visible, 2000, "the add-on still shows the picker");
            verify(visibleIn(find(dash, "recipePicker")));
            compare(pol.soon, ++soon);
            verify(homeTexts(dash).indexOf("Close failed") >= 0, homeTexts(dash));
        }

        function test_offline_close_shows_dashboard() {
            const t = dashWith(ribs(), { online: false });
            const dash = t.dash, fake = t.fake;
            tapOn(find(find(dash, "recipeCard"), "close"));
            verify(!find(dash, "cookingView").visible, "the dashboard at once");
            verify(find(dash, "masthead").visible);
            compare(fake.sent.length, 0, "nothing sent");
            verify(homeTexts(dash).indexOf("Close failed") < 0, homeTexts(dash));
            compare(dash.failures.length, 0);
        }

        function test_push_after_offline_close_shows_cooking_again() {
            const t = dashWith(ribs(), { online: false });
            const dash = t.dash;
            tapOn(find(find(dash, "recipeCard"), "close"));
            verify(!find(dash, "cookingView").visible);
            dash.d = withCooking(ribs());
            verify(visibleIn(find(dash, "recipeCard")), "cooking is back");
            // A push without cooking just leaves it closed.
            tapOn(find(find(dash, "recipeCard"), "close"));
            dash.d = base();
            verify(!find(dash, "cookingView").visible);
        }

        function test_online_close_unchanged() {
            const t = dashWith(ribs(), { online: true });
            tapOn(find(find(t.dash, "recipeCard"), "close"));
            compare(lastSent(t.fake), { action: "cooking.close" });
        }

        function test_cook_waits_for_a_pending_close() {
            const pol = createTemporaryObject(policyC, root);
            const t = dashWith(ribs(), { policy: pol });
            const dash = t.dash, fake = t.fake;
            let soon = pol.soon;
            tapOn(find(find(dash, "recipeCard"), "close"));
            compare(pol.soon, ++soon);
            verify(!find(dash, "cookingView").visible);
            // The add-on still has the recipe: Cook does nothing, so its stale push can't bring the card back.
            tapOn(cookButton(dash));
            compare(fake.sent.length, 1, "no cooking.picker");
            dash.d = withCooking(ribs());
            verify(!find(dash, "cookingView").visible, "the old card stays away");
            compare(pol.soon, soon);
            // Once the add-on has closed, Cook works.
            dash.d = base();
            tapOn(cookButton(dash));
            compare(lastSent(fake), { action: "cooking.picker" });
            verify(find(find(dash, "recipePicker"), "loading").visible);
            compare(pol.soon, ++soon);
        }

        function test_loading_comes_from_the_app_not_the_add_on() {
            // A `loading` key from the add-on changes nothing.
            const dash = dashWith(picker({ loading: true })).dash;
            const p = find(dash, "recipePicker");
            verify(!p.loading);
            verify(!find(p, "loading").visible);
            compare(rows(p, "plannedRow").length, 2);
            dash.d = withCooking(ribs({ loading: true }));
            const c = find(dash, "recipeCard");
            verify(!c.loading);
            verify(!find(c, "loading").visible);
            compare(rows(c, "ing").length, 6);
        }

        function test_close_from_the_loading_card() {
            const t = dashWith(picker());
            const dash = t.dash, fake = t.fake;
            tapOn(rows(find(dash, "recipePicker"), "plannedRow")[1]);
            const c = find(dash, "recipeCard");
            verify(c.loading);
            tapOn(find(c, "close"));
            compare(lastSent(fake), { action: "cooking.close" });
            verify(!find(dash, "cookingView").visible);
            // The open's late result and the recipe it fetched are both stale now.
            fake.actionResult(fake.sent[0].id, false, "x");
            verify(!find(dash, "cookingView").visible);
            compare(homeTexts(dash).indexOf("Recipe failed"), -1);
            const r = ribs();
            r.recipe.id = "p2";
            dash.d = withCooking(r);
            verify(!find(dash, "cookingView").visible);
            dash.d = base();
            verify(!find(dash, "cookingView").visible);
        }

        // ---- picker

        function test_picker_sections_and_category_drilldown() {
            const p = createTemporaryObject(pickerC, root, { cooking: picker() });
            closeSpy.target = p; closeSpy.clear();
            openSpy.target = p; openSpy.clear();
            const title = find(p, "title");
            compare(title.text, "What's cooking?");
            compare(title.font.pixelSize, Theme.h3[0]);
            compare(title.font.weight, Font.Bold);
            tapOn(find(p, "close"));
            compare(closeSpy.count, 1);

            // One column, the picker's full width: PLANNED TODAY, then BROWSE. No RECENT (not yet).
            const planned = find(p, "plannedLabel"), browse = find(p, "browseLabel");
            compare(planned.text, "Planned today"); compare(browse.text, "Browse");
            verify(planned.visible && browse.visible);
            verify(!find(p, "recentLabel"), "no RECENT");
            compare(rows(p, "recentRow").length, 0);
            near(leftOf(planned, p), 0, "PLANNED at the left");
            near(capTop(planned, Theme.sansCap, p), Theme.px(56) + Theme.capTop(Theme.label[0], Theme.label[1], Theme.sansCap), "labels at 56");
            near(leftOf(browse, p), 0, "BROWSE at the left");

            const pr = rows(p, "plannedRow");
            compare(pr.map(r => find(r, "name").text), ["Red Wine Braised Short Ribs", "Lemon Ricotta Pancakes"]);
            near(topOf(pr[1], p) - topOf(pr[0], p), Theme.para[1] + Theme.px(6), "pitch 31.2");
            const n0 = find(pr[0], "name");
            compare(n0.font.family, Theme.serif); compare(n0.font.weight, Font.Medium); compare(n0.font.pixelSize, Theme.para[0]);
            near(pr[0].width, root.frameW, "rows the picker's full width");
            verify(!n0.truncated, "a long title fits the full width");
            near(capTop(browse, Theme.sansCap, p) - Theme.capTop(Theme.label[0], Theme.label[1], Theme.sansCap),
                 bottomOf(pr[1], p) + Theme.px(6) + Theme.px(12), "BROWSE 12 below the planned rows' pitch");
            // A very long title elides at the full width.
            p.cooking = picker({ planned: [{ id: "x", name: "Weeknight Chicken Tikka Masala with a very long name that goes on and on and on past the edge", meal: "dinner" }] });
            const nx = find(rows(p, "plannedRow")[0], "name");
            verify(nx.truncated);
            verify(rightOf(nx, p) <= root.frameW + 0.5);
            // At most three planned rows.
            p.cooking = picker({ planned: Array.from({ length: 5 }, (_, i) => ({ id: "q" + i, name: "Q" + i, meal: "dinner" })) });
            compare(rows(p, "plannedRow").map(r => find(r, "name").text), ["Q0", "Q1", "Q2"]);
            p.cooking = picker();

            // Categories, counts at the right edge.
            const br = rows(p, "browseRow");
            compare(br.map(r => find(r, "name").text), ["Dinner", "Soups"]);
            compare(br.map(r => find(r, "count").text), ["3", "1"]);
            compare(find(br[0], "count").color, Theme.grey);
            near(rightOf(find(br[0], "count"), p), root.frameW, "counts at the right");

            // Into a category: A-Z, with "‹ Dinner" to go back. Nothing is sent.
            tapOn(br[0]);
            verify(!browse.visible);
            const back = find(p, "back");
            verify(back.visible);
            compare(find(back, "backText").text, "‹ Dinner");
            near(leftOf(back, p), 0, "‹ at the left");
            near(back.y + back.height / 2, browse.y + browse.height / 2, "‹ in the label's place");
            compare(rows(p, "browseRow").map(r => find(r, "name").text), ["Arroz con pollo", "Braised ribs", "Chili"]);
            verify(rows(p, "browseRow").every(r => !find(r, "count").visible && Math.abs(leftOf(r, p)) <= 1));
            verify(!find(p, "pager").visible);
            compare(openSpy.count, 0);
            tapOn(back);
            verify(browse.visible);
            compare(rows(p, "browseRow").map(r => find(r, "name").text), ["Dinner", "Soups"]);

            // A long category pages above the pager.
            const many = picker();
            many.categories[0].recipes = Array.from({ length: 40 }, (_, i) => ({ id: "m" + i, name: "Recipe " + String(100 + i) }));
            p.cooking = many;
            tapOn(rows(p, "browseRow")[0]);
            const pager = find(p, "pager");
            verify(pager.visible);
            const first = rows(p, "browseRow");
            compare(find(first[0], "name").text, "Recipe 100");
            for (const r of first) verify(bottomOf(r, p) <= topOf(pager, p) + 0.5, "rows above the pager");
            tapOn(find(pager, "next"));
            compare(find(rows(p, "browseRow")[0], "name").text, "Recipe " + String(100 + first.length));
            tapOn(back);
            verify(!pager.visible);

            // Nothing planned: BROWSE at the top.
            p.cooking = picker({ planned: [] });
            verify(!planned.visible);
            near(capTop(browse, Theme.sansCap, p), Theme.px(56) + Theme.capTop(Theme.label[0], Theme.label[1], Theme.sansCap), "BROWSE at 56");
        }

        function test_picker_one_list_shows_its_recipes() {
            const all = Array.from({ length: 28 }, (_, i) => ({ id: "a" + i, name: "Recipe " + String(200 - i) }));
            const p = createTemporaryObject(pickerC, root, { cooking: picker({ categories: [{ name: "All recipes", recipes: all }] }) });
            openSpy.target = p; openSpy.clear();
            const browse = find(p, "browseLabel"), back = find(p, "back"), pager = find(p, "pager");
            verify(browse.visible, "BROWSE stays");
            compare(browse.text, "Browse");
            verify(!back.visible, "nothing to go back to");
            const first = rows(p, "browseRow");
            compare(find(first[0], "name").text, "Recipe 173", "A-Z");
            verify(first.every(r => !find(r, "count").visible), "recipes, not categories");
            verify(pager.visible, "28 recipes page");
            for (const r of first) verify(bottomOf(r, p) <= topOf(pager, p) + 0.5, "rows above the pager");
            tapOn(find(pager, "next"));
            compare(find(rows(p, "browseRow")[0], "name").text, "Recipe " + String(173 + first.length));
            verify(!back.visible);
            // A recipe opens straight from the list.
            tapOn(rows(p, "browseRow")[0]);
            compare(openSpy.count, 1);
            compare([openSpy.signalArguments[0][0], openSpy.signalArguments[0][1]], ["a" + String(200 - 173 - first.length), "Recipe " + String(173 + first.length)]);

            // Two lists again: the categories come back.
            p.cooking = picker();
            compare(rows(p, "browseRow").map(r => find(r, "name").text), ["Dinner", "Soups"]);
            verify(browse.visible && !back.visible);
            // Into one, then down to that one alone: its recipes, no "‹".
            tapOn(rows(p, "browseRow")[0]);
            verify(back.visible);
            p.cooking = picker({ categories: [picker().categories[0]] });
            verify(browse.visible && !back.visible);
            compare(rows(p, "browseRow").map(r => find(r, "name").text), ["Arroz con pollo", "Braised ribs", "Chili"]);
        }

        // ---- switching views at once

        function test_cook_shows_the_picker_at_once() {
            const pol = createTemporaryObject(policyC, root);
            const t = dashWith(null, { policy: pol });
            const dash = t.dash, fake = t.fake;
            tapOn(cookButton(dash));
            compare(lastSent(fake), { action: "cooking.picker" });
            compare(pol.soon, 1, "one refresh, at once");
            verify(!find(dash, "masthead").visible);
            const p = find(dash, "recipePicker");
            verify(visibleIn(p));
            compare(find(p, "title").text, "What's cooking?");
            verify(find(p, "close").visible);
            const l = find(p, "loading");
            verify(l.visible);
            compare(l.text, "Loading recipes…");
            compare(l.color, Theme.grey);
            compare(l.font.family, Theme.sans);
            compare(l.font.pixelSize, Theme.text[0]);
            near(leftOf(l, p), 0, "loading x");
            near(capTop(l, Theme.sansCap, p), Theme.px(56) + Theme.capTop(Theme.label[0], Theme.label[1], Theme.sansCap), "loading caps level with the labels'");
            compare(rows(p, "browseRow").length, 0);
            verify(!find(p, "browseLabel").visible && !find(p, "plannedLabel").visible);
            verify(find(dash, "sideTime").visible && find(dash, "cookingHome").visible, "the side column as usual");
            tapOn(cookButton(dash));                        // hidden, but one at a time anyway
            compare(fake.sent.length, 1);

            // Other pushes (no `cooking` yet) don't take it away.
            dash.d = base();
            verify(visibleIn(p));
            // The picker arrives: the same picker fills in, no second refresh.
            dash.d = withCooking(picker());
            verify(find(dash, "recipePicker") === p, "the same picker");
            verify(!l.visible);
            compare(rows(p, "browseRow").map(r => find(r, "name").text), ["Dinner", "Soups"]);
            compare(pol.soon, 1);
            fake.actionResult(fake.sent[0].id, true, "");
            fake.actionResult(fake.sent[0].id, false, "late");   // too late to matter
            verify(visibleIn(p));
            compare(dashHomeTexts(dash).indexOf("Cook failed"), -1);
            compare(pol.soon, 1);
        }

        function test_cook_failure_goes_back() {
            const pol = createTemporaryObject(policyC, root);
            const t = dashWith(null, { policy: pol });
            const dash = t.dash, fake = t.fake;
            // A failed result: back to the dashboard (one refresh each way), with the row.
            tapOn(cookButton(dash));
            compare(pol.soon, 1);
            fake.actionResult(fake.sent[0].id, false, "no");
            verify(!find(dash, "cookingView").visible);
            verify(find(dash, "masthead").visible);
            compare(pol.soon, 2);
            verify(dashHomeTexts(dash).indexOf("Cook failed") >= 0, dashHomeTexts(dash));
            // Refused: it never leaves the dashboard.
            dash.failures = [];
            fake.refuse = true;
            tapOn(cookButton(dash));
            verify(!find(dash, "cookingView").visible);
            compare(pol.soon, 2);
            verify(dashHomeTexts(dash).indexOf("Cook failed") >= 0);
            fake.refuse = false;
            // Silence.
            dash.failures = [];
            tapOn(cookButton(dash));
            verify(find(dash, "cookingView").visible);
            tryVerify(() => !find(dash, "cookingView").visible, 2000, "back after the timeout");
            compare(pol.soon, 4);
            verify(dashHomeTexts(dash).indexOf("Cook failed") >= 0);
            // Not live: nothing happens.
            fake.live = false;
            tapOn(cookButton(dash));
            compare(fake.sent.length, 2);
            verify(!find(dash, "cookingView").visible);
        }

        function test_recipe_tap_shows_the_card_at_once() {
            const pol = createTemporaryObject(policyC, root);
            const t = dashWith(picker(), { policy: pol });
            const dash = t.dash, fake = t.fake;
            let soon = pol.soon;
            tapOn(rows(find(dash, "recipePicker"), "plannedRow")[1]);
            compare(lastSent(fake), { action: "cooking.open", recipe: "p2" });
            compare(pol.soon, ++soon, "one refresh, at once");
            const c = find(dash, "recipeCard");
            verify(visibleIn(c));
            verify(c.loading);
            compare(find(c, "title").text, "Lemon Ricotta Pancakes");
            compare(find(c, "meta").text, "");
            const l = find(c, "loading");
            verify(l.visible);
            compare(l.text, "Loading…");
            compare(l.color, Theme.grey);
            near(leftOf(l, dash), Theme.px(228), "in the method column");
            compare(rows(c, "ing").length, 0);
            compare(rows(c, "step").length, 0);
            verify(!find(c, "ingredientsLabel").visible && !find(c, "methodLabel").visible);
            verify(!find(c, "ingPager").visible && !find(c, "methodPager").visible);
            verify(!find(dash, "photo").visible);
            const loadingCaps = capTop(l, Theme.sansCap, dash);

            // A push that still shows the picker is stale.
            dash.d = withCooking(picker());
            verify(find(dash, "recipeCard") === c && c.loading);
            compare(pol.soon, soon);
            // The recipe arrives: the same card fills in, no second refresh.
            const r = ribs();
            r.recipe.id = "p2";
            dash.d = withCooking(r);
            verify(find(dash, "recipeCard") === c, "the same card");
            verify(!c.loading && !l.visible);
            compare(find(c, "title").text, "Red Wine Braised Short Ribs");
            compare(rows(c, "ing").length, 6);
            // "Loading…" sat where the first step goes on a card with a meta line.
            near(capTop(find(stepRow(c, 0), "stepBody"), Theme.serifCap, dash), loadingCaps, "first step where Loading… was");
            verify(find(dash, "photo").visible);
            compare(pol.soon, soon);
            fake.actionResult(fake.sent[0].id, true, "");
            compare(pol.soon, soon);
        }

        function test_recipe_failure_goes_back_to_the_picker() {
            const pol = createTemporaryObject(policyC, root);
            const t = dashWith(picker(), { policy: pol });
            const dash = t.dash, fake = t.fake;
            let soon = pol.soon;
            tapOn(rows(find(dash, "recipePicker"), "plannedRow")[1]);
            compare(pol.soon, ++soon);
            fake.actionResult(fake.sent[0].id, false, "x");
            verify(visibleIn(find(dash, "recipePicker")), "back on the picker");
            compare(pol.soon, ++soon);
            verify(homeTexts(dash).indexOf("Recipe failed") >= 0, homeTexts(dash));
            // Silence does the same.
            dash.failures = [];
            tapOn(rows(find(dash, "recipePicker"), "plannedRow")[0]);
            compare(lastSent(fake), { action: "cooking.open", recipe: "p1" });
            verify(visibleIn(find(dash, "recipeCard")));
            compare(find(find(dash, "recipeCard"), "title").text, "Red Wine Braised Short Ribs");
            tryVerify(() => !!find(dash, "recipePicker") && visibleIn(find(dash, "recipePicker")), 2000);
            compare(pol.soon, soon + 2);
            soon = pol.soon;
            verify(homeTexts(dash).indexOf("Recipe failed") >= 0);
            // Refused: the picker stays.
            dash.failures = [];
            fake.refuse = true;
            tapOn(rows(find(dash, "recipePicker"), "plannedRow")[0]);
            verify(visibleIn(find(dash, "recipePicker")));
            compare(pol.soon, soon);
            verify(homeTexts(dash).indexOf("Recipe failed") >= 0);
        }

        function test_failure_texts_fit_the_home_row() {
            for (const text of ["Cook failed", "Recipe failed", "Close failed", "Cross-off failed", "List failed", "Timer failed"]) {
                const m = createTemporaryObject(probeC, root, { text: text });
                // Home card row text: 337 px card, 26 px icon, bold
                verify(m.advanceWidth <= Theme.cardWidth - Theme.px(26), text + ": " + m.advanceWidth);
            }
        }

        function test_picker_from_a_recipe_shows_the_picker_at_once() {
            const pol = createTemporaryObject(policyC, root);
            const t = dashWith(ribs(), { policy: pol });
            const dash = t.dash, fake = t.fake;
            const soon = pol.soon;
            dash.back();
            compare(lastSent(fake), { action: "cooking.picker" });
            compare(dash.shownCooking.view, "picker");
            const p = find(dash, "recipePicker");
            verify(visibleIn(p));
            verify(find(p, "loading").visible);
            compare(pol.soon, soon + 1);
            // A stale push still showing the recipe doesn't end it.
            dash.d = withCooking(ribs());
            compare(dash.shownCooking.view, "picker");
            verify(find(p, "loading").visible);
            // The picker's push does.
            dash.d = withCooking(picker());
            compare(dash.shownCooking.view, "picker");
            verify(!find(find(dash, "recipePicker"), "loading").visible);
            compare(find(dash, "recipeCard"), null);
            // Another back from the picker closes.
            dash.back();
            compare(lastSent(fake), { action: "cooking.close" });
        }

        function test_picker_from_a_recipe_failure_goes_back_to_the_recipe() {
            let t = dashWith(ribs());
            let dash = t.dash, fake = t.fake;
            dash.back();
            compare(dash.shownCooking.view, "picker");
            fake.actionResult(fake.sent[0].id, false, "x");
            compare(dash.shownCooking.view, "recipe");
            verify(homeTexts(dash).indexOf("Cook failed") >= 0, homeTexts(dash));
            dash.destroy();
            // Refused: it never leaves the recipe.
            t = dashWith(ribs());
            dash = t.dash; fake = t.fake;
            fake.refuse = true;
            dash.back();
            compare(dash.shownCooking.view, "recipe");
            verify(homeTexts(dash).indexOf("Cook failed") >= 0);
            dash.destroy();
            // Silence.
            t = dashWith(ribs());
            dash = t.dash;
            dash.back();
            compare(dash.shownCooking.view, "picker");
            tryVerify(() => dash.shownCooking.view === "recipe", 2000, "back to the recipe after the timeout");
            verify(homeTexts(dash).indexOf("Cook failed") >= 0);
        }

        function test_back_from_the_picker_asks_nothing_new() {
            const t = dashWith(picker());
            t.dash.back();
            compare(lastSent(t.fake), { action: "cooking.close" });
            compare(t.fake.sent.length, 1);
        }
    }
}
