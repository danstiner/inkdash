import QtQuick
import QtTest
import inkdash

// The contents page inside the dashboard: the battery tap, the section rows,
// the values read once, the buttons (docs/superpowers/specs/2026-11-30-contents-page-design.md, "Part 3").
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
            signal actionResult(int id, bool ok, string error)
            function resolve(path) { return "http://stub/" + path; }
            function send(a) {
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
                    { type: "car", battery: 72, limit: 80, line: "" },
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

    TestCase {
        name: "ContentsNav"
        when: windowShown

        function init() { failOnWarning(/.?/); actionSpy.clear(); }
        function make(props) {
            const fake = createTemporaryObject(fakeC, root);
            const policy = createTemporaryObject(policyC, root);
            const dash = createTemporaryObject(dashC, root, Object.assign({ policy: policy, actions: fake }, props || {}));
            verify(dash);
            actionSpy.target = dash;
            
            return dash;
        }
        function tapOn(item) { mouseClick(item, item.width / 2, item.height / 2); }
        function tapBattery(dash) { tapOn(find(dash, "batteryTap")); }
        function page(dash) { return find(dash, "contentsLayer"); }
        function pageView(dash) { return find(page(dash), "title") ? find(page(dash), "title").parent : null; }
        function row(dash, i) { return find(page(dash), "row" + i); }
        function rowNames(dash) {
            const out = [];
            for (let i = 0; i < 8; i++) {
                const r = row(dash, i);
                if (!r) break;
                out.push(find(r, "name").text);
            }
            return out;
        }

        function test_battery_tap_opens_contents() {
            const dash = make();
            verify(!page(dash).visible);
            tapBattery(dash);
            compare(dash.pages.page, "contents");
            compare(dash.pages.from, "dashboard");
            compare(dash.policy.soon, 1);
            verify(page(dash).visible);
            verify(!find(dash, "masthead").visible);
        }

        function test_battery_tap_from_cooking_and_calendar() {
            const cook = make({ d: cookingData() });
            verify(cook.cooking);
            const before = cook.policy.soon;            // the cooking view's own refresh
            tapBattery(cook);
            compare(cook.pages.page, "contents");
            compare(cook.policy.soon, before + 1);
            verify(!find(cook, "cookingView").visible);

            const cal = make();
            tapOn(find(cal, "eventsTap"));
            compare(cal.pages.page, "calendar");
            compare(cal.policy.soon, 1);
            tapBattery(cal);
            compare(cal.pages.page, "contents");
            compare(cal.pages.from, "dashboard");
            compare(cal.policy.soon, 2, "one refresh for the switch");
        }

        function test_art_tap_opens_gallery_only_with_art() {
            let dash = make();
            tapOn(find(dash, "art"));
            compare(dash.pages.page, "gallery");
            dash = make({ artCount: 0 });
            tapOn(find(dash, "art"));
            compare(dash.pages.page, "");
        }

        function test_press_on_contents_restarts_idle() {
            const dash = make();
            dash.pages.idleMs = 600;
            tapBattery(dash);
            wait(400);
            mouseClick(page(dash), 100, 1000);      // empty area of the page
            wait(400);
            compare(dash.pages.page, "contents", "restarted by the press");
            tapOn(find(row(dash, 0), "name").parent);   // a row still gets its tap
            compare(dash.pages.page, "", "the row's own tap still works");
        }

        function test_battery_tap_is_off_while_contents_open() {
            const dash = make();
            tapBattery(dash);
            compare(find(dash, "batteryTap").enabled, false);
            tapBattery(dash);
            compare(dash.policy.soon, 1);
        }

        // The tap area takes only its own patch: the neighbours' nearest points still reach their targets.
        function test_battery_tap_spares_neighbours() {
            const dash = make();
            const tap = find(dash, "batteryTap");
            compare(tap.width, Theme.px(44));
            compare(tap.height, Theme.px(44));
            compare(tap.y + tap.height, dash.height);
            fuzzyCompare(tap.x + tap.width / 2, dash.width / 2, 1);
            // Points just outside the area, level with it, on each side.
            const pts = [];
            for (const n of ["slot1", "slot2"]) {
                const slot = find(dash, n);
                const area = slot.mapToItem(tap.parent, 0, 0);
                pts.push({ name: n, x: n === "slot1" ? area.x + slot.width - 2 : area.x + 2, y: dash.height - Theme.pad - 4 });
            }
            for (const p of pts) {
                const slot = find(dash, p.name);
                const loc = tap.parent.mapToItem(slot, p.x, p.y);
                verify(loc.x >= 0 && loc.x < slot.width && loc.y >= 0 && loc.y < slot.height, p.name + " point is on the card");
                verify(p.x < tap.x || p.x >= tap.x + tap.width, p.name + " point is outside the tap area: " + p.x + " vs " + tap.x);
                mouseClick(dash, p.x, p.y);
                compare(dash.pages.page, "", p.name + " tap did not open contents");
            }
            compare(dash.policy.soon, 0);
            // The actions card's Cook button still reaches CookingNav.
            const slot1 = find(dash, "slot1");
            let btn = null;
            (function walk(x) { if (x.iconName === "cook") btn = x; for (const c of x.children) walk(c); })(slot1);
            verify(btn);
            tapOn(btn);
            compare(dash.actions.sent.length, 1);
        }

        // No visible MouseArea / button of the cooking view overlaps the tap area; returns the targets seen.
        function checkNoOverlap(dash) {
            const tap = find(dash, "batteryTap");
            const r = tap.mapToItem(dash, 0, 0);
            const hits = [];
            const seen = [];
            (function walk(x) {
                if (!x.visible) return;
                const isTarget = x.hasOwnProperty("pressed") && x.hasOwnProperty("hoverEnabled") || x.iconName !== undefined && x.clicked !== undefined;
                if (isTarget && x !== tap && x.width > 0 && x.enabled !== false) {
                    const p = x.mapToItem(dash, 0, 0);
                    const full = x.width >= dash.width - 1 && x.height >= dash.height - 1;
                    seen.push({ name: x.objectName, bottom: p.y + x.height });
                    if (!full && p.x < r.x + tap.width && p.x + x.width > r.x && p.y < r.y + tap.height && p.y + x.height > r.y)
                        hits.push(x.objectName + "@" + p.x + "," + p.y + " " + x.width + "x" + x.height);
                }
                for (const c of x.children) walk(c);
            })(find(dash, "cookingView"));
            compare(hits, [], "targets under the battery tap area");
            return seen;
        }
        // The lowest a target reaches: the control that the old 44 x 44 area would have covered it.
        function lowest(seen) { return Math.max.apply(null, seen.map(t => t.bottom)); }

        function test_battery_tap_spares_cooking_view() {
            const dash = make({ d: cookingData() });
            verify(checkNoOverlap(dash).length > 0, "positive control: the walk saw targets");
        }

        function singleRecipe() {
            return { view: "recipe", canShop: true, recipe: { id: "r", name: "One", meta: "", photo: { key: "r", rev: "1" },
                ingredients: [{ id: "i0", quantity: "1", text: "item", crossed: false }],
                steps: [{ text: "Simmer for 10 minutes.", durations: [] }] } };
        }
        // A picker whose list fills the frame, with no pager.
        function fullPicker(dashData) {
            for (let n = 30; n > 0; n--) {
                const cooking = { view: "picker", planned: [], recent: [], categories: [
                    { name: "Dinner", recipes: Array.from({ length: n }, (_, i) => ({ id: "m" + i, name: "Recipe " + (100 + i) })) }] };
                const dash = make({ d: baseData({ cooking: cooking }) });
                if (!find(find(dash, "cookingView"), "pager").visible)
                    return dash;
            }
            return null;
        }

        function test_battery_tap_spares_recipe_method() {
            const dash = make({ d: baseData({ cooking: singleRecipe() }) });
            const tap = find(dash, "batteryTap");
            verify(!find(dash, "methodPager").visible, "one page of method");
            const seen = checkNoOverlap(dash);
            verify(lowest(seen) > dash.height - Theme.px(44), "positive control: the method area reaches the old tap area: " + lowest(seen));
            verify(tap.y >= lowest(seen) - 0.5, "tap area starts below the cooking frame");
            compare(tap.y + tap.height, dash.height);
            // A click just above it goes to the method, just inside it opens contents.
            clickAt(dash, tap.x + tap.width / 2, tap.y - 2);
            compare(dash.pages.page, "");
            clickAt(dash, tap.x + tap.width / 2, tap.y + tap.height / 2);
            compare(dash.pages.page, "contents");
        }

        function test_battery_tap_spares_full_picker() {
            const dash = fullPicker();
            verify(dash, "found a list that fills the frame without paging");
            const tap = find(dash, "batteryTap");
            const seen = checkNoOverlap(dash);
            verify(lowest(seen) > dash.height - Theme.px(44), "positive control: the last row reaches the old tap area: " + lowest(seen));
            verify(tap.y >= lowest(seen) - 0.5, "tap area starts below the last row");
            clickAt(dash, tap.x + tap.width / 2, tap.y - 2);
            compare(dash.pages.page, "");
            clickAt(dash, tap.x + tap.width / 2, tap.y + tap.height / 2);
            compare(dash.pages.page, "contents");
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
        // A click in the dashboard's coordinates.
        function clickAt(dash, x, y) { mouseClick(dash, x, y); }
        function checkPagerBesideTap(cooking, pagerName) {
            const dash = make({ d: baseData({ cooking: cooking }) });
            const view = find(dash, "cookingView");
            const pager = find(view, pagerName);
            verify(pager && pager.visible, pagerName + " shown");
            const tap = find(dash, "batteryTap");
            const full = Math.round((dash.width - Theme.px(44)) / 2);
            const prev = find(pager, "prev"), next = find(pager, "next");
            const pr = prev.mapToItem(dash, 0, 0);
            verify(pr.x < full + Theme.px(44) && pr.x + prev.width > full, "the pager overlaps the unclipped area: " + pr.x);
            compare(tap.x, full);
            verify(tap.x + tap.width <= pr.x, "area stops at the pager: " + (tap.x + tap.width) + " vs " + pr.x);
            verify(tap.width > 0);
            // Turn to page 2 with the right chevron, then back with the left one.
            const nr = next.mapToItem(dash, next.width / 2, next.height / 2);
            clickAt(dash, nr.x, nr.y);
            compare(pager.page, 1);
            clickAt(dash, pr.x + prev.width / 2, pr.y + prev.height / 2);
            compare(pager.page, 0, "the ‹ centre turns the page");
            clickAt(dash, nr.x, nr.y);
            clickAt(dash, pr.x + 1, pr.y + prev.height / 2);
            compare(pager.page, 0, "the ‹ left edge turns the page");
            compare(dash.pages.page, "", "no click opened contents");
            // The remaining left part of the area still opens it.
            const ty = tap.y + tap.height / 2;
            clickAt(dash, tap.x + 2, ty);
            compare(dash.pages.page, "contents");
        }
        function test_battery_tap_clips_to_recipe_pager() { checkPagerBesideTap(longRecipe(), "methodPager"); }
        function test_battery_tap_clips_to_picker_pager() { checkPagerBesideTap(manyPicker(), "pager"); }

        function test_cooking_ends_while_contents_open() {
            const dash = make({ d: cookingData() });
            tapBattery(dash);
            compare(dash.pages.page, "contents");
            dash.d = baseData();
            compare(dash.pages.page, "contents");
            tapOn(find(page(dash), "close"));
            compare(dash.pages.page, "");
            verify(!find(dash, "cookingView").visible);
            verify(find(dash, "masthead").visible);
        }

        function test_sections_shown() {
            let dash = make();
            tapBattery(dash);
            compare(rowNames(dash), ["Cook", "Calendar", "Art"]);

            dash = make({ artCount: 0 });
            tapBattery(dash);
            compare(rowNames(dash), ["Cook", "Calendar"]);

            dash = make({ d: baseData({ calendar: { today: [], days: [] } }) });
            tapBattery(dash);
            compare(rowNames(dash), ["Cook", "Art"]);

            dash = make({ d: baseData({ cards: [{ type: "actions", label: "Actions", buttons: [{ kind: "lights", name: "x" }] }] }) });
            tapBattery(dash);
            compare(rowNames(dash), ["Calendar", "Art"]);

            dash = make({ d: baseData({ calendar: undefined, cards: [] }), artCount: 0 });
            tapBattery(dash);
            compare(rowNames(dash), []);
        }

        function test_calendar_row_from_contents() {
            const dash = make();
            tapBattery(dash);
            tapOn(find(row(dash, 1), "name").parent);
            compare(dash.pages.page, "calendar");
            compare(dash.pages.from, "contents");
            compare(dash.policy.soon, 2);
        }

        function test_art_row_opens_gallery() {
            const dash = make();
            tapBattery(dash);
            tapOn(find(row(dash, 2), "name").parent);
            compare(dash.pages.page, "gallery");
            compare(dash.pages.from, "contents");
        }

        function test_cook_row_opens_picker() {
            const dash = make();
            tapBattery(dash);
            compare(dash.policy.soon, 1);
            tapOn(find(row(dash, 0), "name").parent);
            compare(dash.actions.sent.length, 1);
            compare(dash.actions.sent[0].a, { action: "cooking.picker" });
            compare(dash.pages.page, "");
            verify(dash.cooking);
            verify(find(dash, "cookingView").visible);
            verify(!page(dash).visible);
            verify(dash.pages.cookFromContents);
            compare(dash.policy.soon, 2, "the picker's one refresh covers closing contents");
        }

        function test_cook_row_twice_sends_once() {
            const dash = make();
            tapBattery(dash);
            tapOn(find(row(dash, 0), "name").parent);
            compare(dash.actions.sent.length, 1);
            tapBattery(dash);                            // contents over the (pending) picker
            compare(dash.pages.page, "contents");
            tapOn(find(row(dash, 0), "name").parent);    // Cook again
            compare(dash.actions.sent.length, 1);
            compare(dash.pages.page, "");
        }

        function test_cook_row_when_add_on_is_down_clears_flag() {
            const dash = make();
            dash.actions.live = false;
            tapBattery(dash);
            tapOn(find(row(dash, 0), "name").parent);
            compare(dash.actions.sent.length, 0);
            verify(!dash.cooking);
            verify(!dash.pages.cookFromContents);
            compare(dash.pages.page, "");
        }

        function test_contents_over_cooking_then_cooking_closes() {
            const dash = make({ d: cookingData() });
            tapBattery(dash);
            compare(dash.pages.page, "contents");
            // The Cook row while cooking is shown just closes contents.
            tapOn(find(row(dash, 0), "name").parent);
            compare(dash.actions.sent.length, 0);
            compare(dash.pages.page, "");
            verify(find(dash, "cookingView").visible);
            // Cooking starting closes contents on the dashboard, with no refresh of its own.
            const d2 = make();
            tapBattery(d2);
            compare(d2.policy.soon, 1);
            d2.d = cookingData();
            compare(d2.pages.page, "");
            compare(d2.policy.soon, 2, "the cooking view's refresh alone");
            verify(find(d2, "cookingView").visible);
        }

        function test_values_frozen_while_open() {
            const dash = make();
            tapBattery(dash);
            const v = pageView(dash);
            const before = texts(v, []).join("|");
            verify(before.indexOf("60%") >= 0, before);
            dash.battery = { known: true, level: 20, charging: false };
            dash.online = false;
            dash.lastMessageAt = new Date(2026, 10, 29, 11, 0);
            dash.d = baseData({ calendar: { today: [], days: [] } });
            compare(texts(v, []).join("|"), before);
            compare(rowNames(dash), ["Cook", "Calendar", "Art"]);
            // Reopened, it reads the new values.
            dash.pages.close();
            tapBattery(dash);
            verify(texts(pageView(dash), []).join("|").indexOf("20%") >= 0);
            compare(rowNames(dash), ["Cook", "Art"]);
        }

        function test_buttons_reach_menuAction() {
            const dash = make();
            const names = ["refresh", "clean", "rotate", "exit"];
            for (let i = 0; i < 4; i++) {
                tapBattery(dash);
                const b = find(page(dash), "button" + i);
                verify(b, "button" + i);
                tapOn(b);
                compare(actionSpy.count, i + 1);
                compare(actionSpy.signalArguments[i][0], names[i]);
                dash.pages.close();
            }
        }

        function test_touch_test_opens_from_contents() {
            const dash = make();
            tapBattery(dash);
            find(page(dash), "title").parent.touchTestRequested();
            compare(dash.pages.page, "touch");
            compare(dash.pages.from, "contents");
        }

        function test_close_goes_to_dashboard() {
            const dash = make();
            tapBattery(dash);
            tapOn(find(page(dash), "close"));
            compare(dash.pages.page, "");
            compare(dash.policy.soon, 2);
        }
    }
}
