import QtQuick
import QtTest
import inkdash
import "touch.js" as Touch

// Swipes routed by the dashboard, through a real SwipeLayer and touch input.
Item {
    id: root
    width: 1872; height: 1404

    Component { id: policyC; QtObject { property int soon: 0; function refreshSoon() { soon++; } } }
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
                if (refuse)
                    return -1;
                const id = nextId++;
                sent = sent.concat([{ id: id, a: a }]);
                return id;
            }
        }
    }
    Component {
        id: dashC
        Dashboard {
            d: root.baseData()
            now: new Date(2026, 10, 29, 10, 7); art: undefined; artBase: ""
            artCount: 3
            battery: ({ known: true, level: 60, charging: false })
            online: true
            lastMessageAt: new Date(2026, 10, 29, 10, 0)
            info: "Qt test"
        }
    }
    SignalSpy { id: actionSpy; signalName: "menuAction" }

    function baseData(extra) {
        return Object.assign({
            summary: "Rain later.",
            calendar: { today: [], days: [{ date: "2026-11-29", events: [] }, { date: "2026-11-30", events: [] }, { date: "2026-12-01", events: [] }] },
            cards: [{ type: "climate", entity: "climate.hallway", mode: "heat", action: "idle", current: 66, heatTo: 68, coolTo: 76 },
                    { type: "actions", label: "Actions", buttons: [{ kind: "cook", name: "Cook" }] },
                    { type: "car", battery: 72, limit: 80, status: [] },
                    { type: "status", label: "Home", rows: [{ icon: "car", text: "EV 72%", strong: false, hideWith: "car" }] }]
        }, extra || {});
    }
    function cookingData(extra) {
        return baseData(Object.assign({ cooking: { view: "picker", planned: [], recent: [], categories: [] } }, extra || {}));
    }
    function find(it, name) {
        if (it.objectName === name) return it;
        for (const c of it.children) {
            const f = find(c, name);
            if (f) return f;
        }
        return null;
    }
    function texts(it, out) {
        if (it.visible && it.text !== undefined && it.objectName !== "glyph" && it.objectName !== "count")
            out.push(it.text);
        for (const c of it.children) texts(c, out);
        return out;
    }
    Component {
        id: layerC
        SwipeLayer {
            id: sl
            property var dash: null
            anchors.fill: parent
            onSwiped: (k, x, y) => dash.swipe(k, x, y)
        }
    }

    function longRecipe() {
        const steps = [];
        for (let i = 0; i < 15; i++)
            steps.push({ text: "Simmer the sauce, stirring now and then, for 10 minutes until it coats a spoon.", durations: [] });
        return { view: "recipe", canShop: true, recipe: { id: "r", name: "Long", meta: "", photo: { key: "r", rev: "1" },
            ingredients: [{ id: "i0", quantity: "1", text: "item", crossed: false }], steps: steps } };
    }
    function manyPicker() {
        return { view: "picker", planned: [], recent: [], categories: [
            { name: "Dinner", recipes: Array.from({ length: 40 }, (_, i) => ({ id: "m" + i, name: "Recipe " + (100 + i) })) }] };
    }

    TestCase {
        id: tc
        name: "SwipesNav"
        when: windowShown

        function init() { failOnWarning(/.?/); wait(500); }
        function make(props) {
            const fake = createTemporaryObject(fakeC, root);
            const policy = createTemporaryObject(policyC, root);
            const dash = createTemporaryObject(dashC, root, Object.assign({ policy: policy, actions: fake }, props || {}));
            verify(dash);
            // A child of the dashboard, above its content, so it goes with it.
            verify(createTemporaryObject(layerC, dash, { dash: dash }));
            return dash;
        }
        function rowButton(dash) { return find(find(dash, "contentsLayer"), "row0").children[0]; }
        function swipe(x0, y0, x1, y1) { Touch.swipe(tc, root, x0, y0, x1, y1); }
        function up(x, y) { swipe(x, y, x, y - 400); }
        function down(x, y) { swipe(x, y, x, y + 400); }
        function goRight(y) { swipe(36, y, 436, y); }
        function find(it, name) { return root.find(it, name); }
        function center(dash, item) { return item.mapToItem(dash, item.width / 2, item.height / 2); }
        function tapItem(dash, item) { const p = center(dash, item); Touch.tap(tc, root, p.x, p.y); }
        function manyPicker() { return root.manyPicker(); }
        function baseData(e) { return root.baseData(e); }
        function cookingData(e) { return root.cookingData(e); }

        function test_bottom_edge_opens_contents() {
            for (const x of [936, 702, 1170]) {
                const dash = make();
                up(x, x === 936 ? 1403 : 1395);
                compare(dash.pages.page, "contents", "x " + x);
                compare(dash.policy.soon, 1);
                dash.destroy();
            }
            let dash = make({ d: cookingData() });
            up(936, 1403);
            compare(dash.pages.page, "contents");
            dash = make();
            dash.pages.open("calendar");
            up(936, 1403);
            compare(dash.pages.page, "contents");
        }

        function test_bottom_edge_bounds() {
            const dash = make();
            for (const s of [[936, 1394], [701, 1400], [1171, 1400]]) {
                up(s[0], s[1]);
                compare(dash.pages.page, "", s.join(","));
            }
        }

        function test_bottom_edge_on_contents_does_nothing() {
            const dash = make();
            dash.pages.open("contents");
            const soon = dash.policy.soon;
            up(936, 1403);
            compare(dash.pages.page, "contents");
            compare(dash.policy.soon, soon);
        }

        function test_top_edge_closes_pages() {
            const dash = make();
            for (const name of ["contents", "calendar", "gallery"]) {
                dash.pages.open(name);
                down(900, 36);
                compare(dash.pages.page, "", name);
            }
        }

        function test_top_edge_bounds() {
            const dash = make();
            dash.pages.open("contents");
            down(900, 37);
            compare(dash.pages.page, "contents");
        }

        function test_top_edge_on_dashboard_does_nothing() {
            const dash = make();
            down(900, 10);
            compare(dash.actions.sent.length, 0);
            compare(dash.policy.soon, 0);
            compare(dash.pages.page, "");
        }

        function test_top_edge_on_cooking_closes() {
            let dash = make({ d: cookingData() });
            down(900, 10);
            compare(dash.actions.sent.length, 1);
            compare(dash.actions.sent[0].a, { action: "cooking.close" });
            dash.destroy();
            dash = make({ d: cookingData(), online: false });
            down(900, 10);
            compare(dash.actions.sent.length, 0);
            verify(!dash.cooking);
        }

        function test_back_from_pages() {
            for (const y of [100, 700, 1300]) {
                let dash = make();
                dash.pages.open("calendar", "contents");
                goRight(y);
                compare(dash.pages.page, "contents", "calendar from contents, y " + y);
                dash.destroy();
                dash = make();
                dash.pages.open("calendar");
                goRight(y);
                compare(dash.pages.page, "");
                dash.destroy();
                dash = make();
                dash.pages.open("contents");
                goRight(y);
                compare(dash.pages.page, "");
                dash.destroy();
                dash = make();
                dash.pages.open("gallery", "contents");
                goRight(y);
                compare(dash.pages.page, "contents");
                dash.destroy();
            }
        }

        function test_back_bounds() {
            const dash = make();
            dash.pages.open("calendar", "contents");
            for (const y of [100, 700, 1300]) {
                swipe(36, y, 436, y);
                compare(dash.pages.page, "contents", "x 36, y " + y);
                dash.pages.open("calendar", "contents");
                swipe(37, y, 437, y);
                compare(dash.pages.page, "calendar", "x 37, y " + y);
                compare(dash.pages.from, "contents");
            }
            // The old title band no longer goes back.
            swipe(900, 100, 1300, 100);
            compare(dash.pages.page, "calendar");
            swipe(100, 100, 500, 100);
            compare(dash.pages.page, "calendar");
        }

        function test_back_on_the_dashboard_does_nothing() {
            const dash = make();
            goRight(700);
            compare(dash.pages.page, "");
            verify(!dash.cooking);
            compare(dash.actions.sent.length, 0);
        }

        function test_back_with_failed_close_stays_on_cooking() {
            const dash = make({ d: cookingData() });
            dash.actions.refuse = true;
            goRight(700);
            verify(dash.cooking);
            compare(dash.pages.page, "");
        }

        function test_back_from_the_picker_to_contents() {
            let dash = make();
            dash.pages.open("contents");
            tapItem(dash, rowButton(dash));
            compare(dash.actions.sent.length, 1);
            verify(dash.cooking);
            verify(dash.pages.cookFromContents);
            dash.actions.sent = [];
            goRight(700);
            compare(dash.actions.sent.length, 1);
            compare(dash.actions.sent[0].a, { action: "cooking.close" });
            compare(dash.pages.page, "contents");
            dash.destroy();

            dash = make({ online: false });
            dash.pages.open("contents");
            tapItem(dash, rowButton(dash));
            verify(dash.cooking);
            dash.actions.sent = [];
            goRight(700);
            compare(dash.actions.sent.length, 0);
            verify(!dash.cooking);
            compare(dash.pages.page, "contents");
            dash.destroy();

            dash = make();
            let btn = null;
            (function walk(x) { if (x.iconName === "cook") btn = x; for (const c of x.children) walk(c); })(find(dash, "slot1"));
            tapItem(dash, btn);
            verify(dash.cooking);
            dash.actions.sent = [];
            goRight(700);
            compare(dash.actions.sent.length, 1);
            compare(dash.pages.page, "");
        }

        function test_back_from_a_recipe_goes_to_the_picker() {
            const dash = make();
            dash.pages.open("contents");
            tapItem(dash, rowButton(dash));
            dash.d = baseData({ cooking: manyPicker() });
            dash.d = baseData({ cooking: longRecipe() });
            compare(dash.shownCooking.view, "recipe");
            verify(dash.pages.cookFromContents);
            dash.actions.sent = [];
            goRight(700);
            compare(dash.actions.sent.length, 1);
            compare(dash.actions.sent[0].a, { action: "cooking.picker" });
            compare(dash.shownCooking.view, "picker");
            compare(dash.pages.page, "");
            verify(dash.pages.cookFromContents, "the flag survives");
            dash.d = baseData({ cooking: manyPicker() });
            dash.actions.sent = [];
            goRight(700);
            compare(dash.actions.sent.length, 1);
            compare(dash.actions.sent[0].a, { action: "cooking.close" });
            compare(dash.pages.page, "contents");
        }

        function test_back_from_a_recipe_offline_closes() {
            let dash = make({ d: baseData({ cooking: longRecipe() }), online: false });
            goRight(700);
            compare(dash.actions.sent.length, 0);
            verify(!dash.cooking);
            compare(dash.pages.page, "");
            dash.destroy();

            dash = make({ online: false });
            dash.pages.open("contents");
            tapItem(dash, rowButton(dash));
            dash.d = baseData({ cooking: manyPicker() });
            dash.d = baseData({ cooking: longRecipe() });
            dash.actions.sent = [];
            goRight(700);
            compare(dash.actions.sent.length, 0);
            verify(!dash.cooking);
            compare(dash.pages.page, "contents");
        }

        function test_back_from_a_category_returns_to_the_list() {
            const data = { view: "picker", planned: [], recent: [], categories: [
                { name: "Dinner", recipes: [{ id: "d1", name: "Chili" }, { id: "d2", name: "Stew" }] },
                { name: "Soups", recipes: [{ id: "s1", name: "Bean soup" }] }] };
            const dash = make({ d: baseData({ cooking: data }) });
            const pick = find(dash, "recipePicker");
            tapItem(dash, find(pick, "browseRow0"));
            compare(pick.category, "Dinner");
            goRight(700);
            compare(pick.category, "");
            compare(dash.actions.sent.length, 0);
            verify(dash.cooking);
            goRight(700);
            compare(dash.actions.sent.length, 1);
            compare(dash.actions.sent[0].a, { action: "cooking.close" });
        }

        function bigRecipe() {
            const r = longRecipe();
            r.recipe.ingredients = Array.from({ length: 40 }, (_, i) => ({ id: "i" + i, quantity: "1", text: "item " + i, crossed: false }));
            return r;
        }
        function test_zones_turn_pages() {
            let dash = make({ d: baseData({ cooking: bigRecipe() }) });
            const card = find(find(dash, "cookingView"), "methodZone").parent;
            verify(card.stepPages > 1 && card.ingPages > 1);
            let z = find(card, "methodZone");
            let p = center(dash, z);
            up(p.x, p.y);
            compare(card.stepPage, 1);
            compare(card.ingPage, 0);
            down(p.x, p.y);
            compare(card.stepPage, 0);
            down(p.x, p.y);
            compare(card.stepPage, 0, "nothing before the first page");
            z = find(card, "ingZone");
            p = center(dash, z);
            up(p.x, p.y);
            compare(card.ingPage, 1);
            compare(card.stepPage, 0);
            dash.destroy();

            dash = make({ d: baseData({ cooking: manyPicker() }) });
            const pager = find(find(dash, "cookingView"), "pager");
            verify(pager.visible);
            z = find(find(dash, "cookingView"), "listZone");
            p = center(dash, z);
            up(p.x, p.y);
            compare(pager.page, 1);
        }

        function test_short_vertical_move_is_no_turn() {
            const dash = make({ d: baseData({ cooking: bigRecipe() }) });
            const card = find(find(dash, "cookingView"), "methodZone").parent;
            const p = center(dash, find(card, "methodZone"));
            swipe(p.x, p.y, p.x, p.y - 139);
            compare(card.stepPage, 0);
        }

        function test_touch_taps_still_work() {
            let dash = make();
            dash.pages.open("contents");
            tapItem(dash, rowButton(dash));
            compare(dash.actions.sent[0].a, { action: "cooking.picker" });
            dash.destroy();

            dash = make();
            dash.pages.open("contents");
            tapItem(dash, find(find(dash, "contentsLayer"), "close"));
            compare(dash.pages.page, "");
            dash.destroy();

            dash = make({ d: baseData({ cooking: bigRecipe() }) });
            const card = find(find(dash, "cookingView"), "methodZone").parent;
            const next = find(find(card, "methodPager"), "next");
            tapItem(dash, next);
            compare(card.stepPage, 1);
            const ing = find(find(card, "ing0"), "crossArea");
            tapItem(dash, ing);
            compare(dash.actions.sent.length, 1);
            compare(dash.actions.sent[0].a.action, "cooking.cross");
            dash.actions.sent = [];
            const hp = center(dash, ing);
            Touch.hold(tc, root, hp.x, hp.y, 900);
            compare(dash.actions.sent.length, 1);
            compare(dash.actions.sent[0].a.action, "cooking.shop");
            dash.destroy();

            dash = make();
            dash.pages.open("contents");
            const lbl = find(find(dash, "contentsLayer"), "tabletLabel");
            const lp = center(dash, lbl);
            Touch.hold(tc, root, lp.x, lp.y, 900);
            compare(dash.pages.page, "touch");
        }

        function test_swipe_never_taps() {
            let dash = make();
            dash.pages.open("contents");
            const r = center(dash, rowButton(dash));
            up(r.x, r.y);
            compare(dash.actions.sent.length, 0);
            compare(dash.pages.page, "contents");
            dash.destroy();

            dash = make({ d: baseData({ cooking: bigRecipe() }) });
            const area = find(find(dash, "cookingView"), "crossArea");
            const p = center(dash, area);
            swipe(p.x - 100, p.y, p.x + 150, p.y);
            compare(dash.actions.sent.length, 0);
        }

        function test_touch_page_ignores_swipes() {
            const dash = make();
            dash.pages.open("touch");
            dash.swipe("down", 900, 5);
            dash.swipe("right", 900, 100);
            compare(dash.pages.page, "touch");
        }

        // The battery's old tap is gone: a click or a touch tap at the bottom centre does nothing.
        function test_no_tap_at_bottom_centre() {
            const dash = make();
            mouseClick(root, 936, 1400);
            compare(dash.pages.page, "");
            Touch.tap(tc, root, 936, 1400);
            compare(dash.pages.page, "");
            compare(dash.policy.soon, 0);
        }

        // The method pager's tap area reaches the bottom edge; the swipe still wins there, and the pager still turns.
        function test_swipe_over_method_pager_and_chevron_tap() {
            const dash = make({ d: baseData({ cooking: longRecipe() }) });
            const card = find(find(dash, "cookingView"), "methodZone").parent;
            verify(find(card, "methodPager").visible, "method pager shown");
            up(936, 1403);
            compare(dash.pages.page, "contents");
            dash.pages.close();
            wait(500);
            tapItem(dash, find(find(card, "methodPager"), "next"));
            compare(card.stepPage, 1);
            compare(dash.pages.page, "");
        }
    }
}
