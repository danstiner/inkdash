import QtQuick
import QtTest
import inkdash

// The contents page view: rows and taps, paging, the tablet column, geometry.
Item {
    id: root
    width: 1872; height: 1404

    Component {
        id: pageC
        ContentsPage {
            width: Theme.canvasWidth; height: Theme.canvasHeight
            sections: [{ key: "cook", name: "Cook" }, { key: "calendar", name: "Calendar" }, { key: "art", name: "Art" }]
            info: "Qt 6.8 | linuxfb | 1872x1404"
        }
    }
    Component {
        id: underC
        Item {
            property alias area: area
            anchors.fill: parent
            MouseArea { id: area; anchors.fill: parent }
        }
    }
    SignalSpy { id: clickedSpy; signalName: "clicked" }
    SignalSpy { id: tappedSpy; signalName: "sectionTapped" }
    SignalSpy { id: actionSpy; signalName: "action" }
    SignalSpy { id: closedSpy; signalName: "closed" }
    SignalSpy { id: touchSpy; signalName: "touchTestRequested" }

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
        name: "Contents"
        when: windowShown

        function init() {
            failOnWarning(/.?/);
            tappedSpy.clear(); actionSpy.clear(); closedSpy.clear(); touchSpy.clear();
        }
        function make(props) {
            const p = createTemporaryObject(pageC, root, props || {});
            verify(p);
            return p;
        }
        function sections(n) {
            const s = [];
            for (let i = 0; i < n; i++) s.push({ key: "k" + i, name: "Section " + i });
            return s;
        }
        function nameOf(page, i) { return find(find(page, "row" + i), "name").text; }

        function test_list_zone_turns() {
            const p = make({ sections: sections(9) });
            const z = find(p, "listZone");
            verify(z && z.swipeZone === true);
            compare(p.pages, 2);
            z.swiped("up"); compare(p.page, 1);
            z.swiped("up"); compare(p.page, 1);
            z.swiped("down"); compare(p.page, 0);
            z.swiped("down"); compare(p.page, 0);
            z.swiped("left"); compare(p.page, 0);
            const q = make({ sections: sections(3) });
            find(q, "listZone").swiped("up"); compare(q.page, 0);
        }

        function test_list_zone_geometry() {
            const p = make({ sections: sections(9) });
            const z = find(p, "listZone");
            compare(z.x, 0);
            compare(z.y, p.listTop);
            compare(z.x + z.width, p.listRight + Theme.columnGutter / 2);
            compare(z.y + z.height, p.height);
        }

        function test_rows_and_taps() {
            const p = make();
            compare(nameOf(p, 0), "Cook");
            compare(nameOf(p, 1), "Calendar");
            compare(nameOf(p, 2), "Art");
            verify(!find(p, "row3"));
            verify(!find(p, "pager").visible);
            tappedSpy.target = p;
            const row = find(p, "row1");
            mouseClick(row, row.width / 2, row.height / 2);
            compare(tappedSpy.count, 1);
            compare(tappedSpy.signalArguments[0][0], "calendar");
        }

        function test_pages_of_eight() {
            const p = make({ sections: sections(9) });
            const pager = find(p, "pager");
            verify(pager.visible);
            compare(pager.pages, 2);
            compare(pager.page, 0);
            compare(nameOf(p, 0), "Section 0");
            compare(nameOf(p, 7), "Section 7");
            verify(!find(p, "row8"));
            const next = find(pager, "next");
            mouseClick(next, next.width / 2, next.height / 2);
            compare(pager.page, 1);
            compare(nameOf(p, 0), "Section 8");
            verify(!find(p, "row1"));
            tappedSpy.target = p;
            const row = find(p, "row0");
            mouseClick(row, row.width / 2, row.height / 2);
            compare(tappedSpy.signalArguments[0][0], "k8");
        }

        function test_buttons_and_close() {
            const p = make();
            actionSpy.target = p;
            closedSpy.target = p;
            const want = { "Refresh data": "refresh", "Clean screen": "clean", "Rotate 180°": "rotate", "Exit to reMarkable": "exit" };
            const names = Object.keys(want);
            for (let i = 0; i < names.length; i++) {
                const b = find(p, "button" + i);
                compare(b.text, names[i]);
                mouseClick(b, b.width / 2, b.height / 2);
                compare(actionSpy.count, i + 1);
                compare(actionSpy.signalArguments[i][0], want[names[i]]);
            }
            const c = find(p, "close");
            mouseClick(c, c.width / 2, c.height / 2);
            compare(closedSpy.count, 1);
        }

        function test_long_press_tablet() {
            const p = make();
            touchSpy.target = p;
            const t = find(p, "tabletLabel");
            mouseClick(t, t.width / 2, t.height / 2);
            compare(touchSpy.count, 0);
            mousePress(t, t.width / 2, t.height / 2);
            wait(900);
            mouseRelease(t, t.width / 2, t.height / 2);
            compare(touchSpy.count, 1);
        }

        function test_geometry() {
            const p = make({ sections: sections(9), battery: { known: true, level: 60, charging: false } });
            const top = Theme.px(84);
            const rule0 = find(p, "rule0");
            compare(rule0.mapToItem(p, 0, 0).y, top);
            compare(rule0.mapToItem(p, 0, 0).x, Theme.pad);
            compare(rule0.mapToItem(p, rule0.width, 0).x, Theme.px(517.4));
            compare(rule0.height, Theme.stroke);
            compare(find(p, "row1").y - find(p, "row0").y, Theme.px(54));
            compare(find(p, "row0").y, top);
            const label = find(p, "tabletLabel");
            compare(label.x, Theme.px(549.3));
            compare(find(p, "tabletRule").mapToItem(p, 0, 0).y, top);
            compare(find(p, "tabletRule").x, Theme.px(549.3));
            compare(find(p, "tabletRule").width, Theme.canvasWidth - Theme.pad - Theme.px(549.3));
            compare(find(p, "button0").mapToItem(p, 0, 0).x, Theme.px(549.3));
            compare(find(p, "button0").width, Theme.canvasWidth - Theme.pad - Theme.px(549.3));

            // Nothing but the pager's tap area hangs below y 584.
            const pager = find(p, "pager");
            let lowest = 0;
            function walk(it) {
                if (it === pager || it.objectName === "swallow" || it.swipeZone || !it.visible) return;
                if (it.width > 0 && it.height > 0 && it !== p)
                    lowest = Math.max(lowest, it.mapToItem(p, 0, 0).y + it.height);
                for (const c of it.children) walk(c);
            }
            walk(p);
            verify(lowest <= Theme.px(584), "lowest " + lowest);
            // The pager's chevron ink ends on 584.
            compare(Math.round(pager.mapToItem(p, 0, 0).y + pager.inkBottom), Theme.px(584));
        }

        function test_empty_area_swallows_taps() {
            const under = createTemporaryObject(underC, root);
            const p = createTemporaryObject(pageC, root);
            clickedSpy.target = under.area;
            clickedSpy.clear();
            mouseClick(p, Theme.px(300), Theme.px(570));    // below the list, clear of the pager
            mouseClick(p, Theme.px(300), Theme.px(40));     // beside the title
            compare(clickedSpy.count, 0);
        }

        function test_title_and_close() {
            const p = make();
            compare(find(p, "title").x, Theme.pad);
            compare(find(p, "title").text, "Contents");
            compare(find(p, "close").iconName, "close-grey");
        }

        function test_long_info_ends_at_584() {
            const p = make({ info: "a long line of build and screen details that has to wrap inside the column more than once for sure, yes" });
            const info = find(p, "info");
            verify(info.lineCount > 1);
            compare(info.mapToItem(p, 0, 0).y + info.height, Theme.px(584));
        }

        function test_battery_rows() {
            let p = make({ battery: { known: true, level: 60, charging: false } });
            compare(find(p, "batteryValue").text, "60%");
            p = make({ battery: { known: true, level: 60, charging: true } });
            compare(find(p, "batteryValue").text, "60%, charging");
        }

        function test_updated_and_connection() {
            const p = make({ lastMessageAt: new Date(2026, 10, 30, 14, 46), online: true });
            compare(find(p, "updatedValue").text, "2:46\u202fpm");
            compare(find(p, "connectionValue").text, "Connected");
        }

        function test_missing_values() {
            const p = make({ battery: null, lastMessageAt: undefined, online: false });
            verify(!find(p, "batteryValue"));
            verify(texts(p, []).indexOf("Battery") < 0);
            compare(find(p, "updatedValue").text, "Never");
            compare(find(p, "connectionValue").text, "Not connected");
            const q = make({ battery: { known: false, level: 0, charging: false } });
            verify(!find(q, "batteryValue"));
        }
    }
}
