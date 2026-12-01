import QtQuick
import QtTest
import inkdash
import "../qml/Week.js" as Week

// The three-day calendar view (docs/superpowers/specs/2026-11-29-week-calendar-design.md,
// "Layout"): the hour range, lanes, all-day rows and time texts in Week.js,
// then WeekView's geometry, past events, the now line and clipped events.
Item {
    id: root
    width: 1872; height: 1404

    Component {
        id: viewC
        WeekView {
            width: Theme.canvasWidth; height: Theme.canvasHeight
            todayDate: new Date(2026, 10, 29)
            nowQuarter: new Date(2026, 10, 29, 10, 15)
        }
    }
    SignalSpy { id: closedSpy; signalName: "closed" }

    // ---- data
    function ev(start, end, title, extra) { return Object.assign({ start: start, end: end, title: title || start + "-" + end }, extra || {}); }
    function allDay(title) { return { title: title, allDay: true }; }
    function days3(sun, mon, tue) {
        return [{ date: "2026-11-29", events: sun || [] }, { date: "2026-11-30", events: mon || [] },
                { date: "2026-12-01", events: tue || [] }];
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
    function all(it, name) {
        const out = [];
        (function walk(x) {
            if (x.objectName === name && x.visible) out.push(x);
            for (const c of x.children) walk(c);
        })(it);
        return out;
    }
    function eventBox(view, title) { return all(view, "event").find(b => b.entry.event.title === title); }
    function leftOf(item, to) { return item.mapToItem(to, 0, 0).x; }
    function rightOf(item, to) { return item.mapToItem(to, item.width, 0).x; }
    function topOf(item, to) { return item.mapToItem(to, 0, 0).y; }
    function bottomOf(item, to) { return item.mapToItem(to, 0, item.height).y; }
    function capTop(item, to) { return item.mapToItem(to, 0, item.baselineOffset).y - Theme.sansCap * item.font.pixelSize; }

    TestCase {
        name: "Week"
        when: windowShown

        function init() { failOnWarning(/.?/); }
        function near(actual, expected, msg) {
            verify(Math.abs(actual - expected) <= Theme.dp, (msg || "") + ": " + actual + " vs " + expected);
        }
        function view(days, props) {
            const v = createTemporaryObject(viewC, root, Object.assign({ days: days }, props || {}));
            verify(v);
            return v;
        }

        // ---- Week.js

        function test_hour_range_defaults_8_to_20() {
            compare(Week.hourRange(days3()), { start: 8, end: 20 });
            compare(Week.hourRange(days3([ev("09:00", "10:00"), allDay("Bins")], [ev("19:00", "20:00")])), { start: 8, end: 20 });
            compare(Week.hourRange([]), { start: 8, end: 20 });
        }

        function test_hour_range_early_and_late() {
            compare(Week.hourRange(days3([], [ev("06:15", "07:00")])).start, 6);
            compare(Week.hourRange(days3([], [], [ev("07:59", "08:30")])).start, 7);
            // The latest end of an event ending that day, rounded up.
            compare(Week.hourRange(days3([ev("20:00", "21:10")])).end, 22);
            // The latest start + 1 h, rounded up: a short late event still gets its hour.
            compare(Week.hourRange(days3([ev("21:10", "21:20")])).end, 23);
            // 23:30 + 1 h is past midnight: the grid stops at 24, not 25.
            compare(Week.hourRange(days3([ev("23:30", "23:59")])), { start: 8, end: 24 });
        }

        function test_hour_range_ignores_continuations() {
            // Mon 22:00 to Tue 01:00: Tuesday's part starts at the clamped 00:00,
            // which isn't a real start; Monday's clamped 23:59 isn't a real end.
            const days = days3([], [ev("22:00", "23:59", "Stargazing", { until: "2026-12-01 01:00" })],
                                   [ev("00:00", "01:00", "Stargazing", { from: "2026-11-30 22:00" })]);
            compare(Week.hourRange(days), { start: 8, end: 23 });
            // From yesterday into today's afternoon: neither its start nor its end counts.
            compare(Week.hourRange(days3([ev("00:00", "21:30", "Retreat", { from: "2026-11-28 18:00" })])), { start: 8, end: 20 });
        }

        function test_lanes_overlap_vs_back_to_back() {
            // Back to back: no overlap, each the full width.
            const stack = Week.lanes([ev("09:30", "10:00", "Standup"), ev("10:00", "10:30", "Design review"),
                                      ev("10:30", "11:00", "Vet")]);
            compare(stack.map(x => [x.event.title, x.lane, x.lanes]),
                    [["Standup", 0, 1], ["Design review", 0, 1], ["Vet", 0, 1]]);
            // Real overlaps share lanes; a later event clear of them is full width again.
            const game = Week.lanes([ev("14:00", "14:45", "Bake"), ev("13:00", "15:00", "Game"), ev("13:30", "14:30", "Grandma"),
                                     ev("15:00", "16:00", "After"), allDay("Bins")]);
            compare(game.map(x => [x.event.title, x.lane, x.lanes]),
                    [["Game", 0, 3], ["Grandma", 1, 3], ["Bake", 2, 3], ["After", 0, 1]]);
            // An event that only overlaps the first frees its lane for the next.
            const two = Week.lanes([ev("09:00", "11:00", "Long"), ev("09:00", "10:00", "A"), ev("10:00", "11:00", "B")]);
            compare(two.map(x => [x.event.title, x.lane, x.lanes]), [["Long", 0, 2], ["A", 1, 2], ["B", 1, 2]]);
            // A part from the day before that ends above an 8\u202fam grid shows one
            // line (here 25 min) at its top: beside an 8:00 event, not over it.
            const top = [ev("00:00", "01:00", "Late", { from: "2026-11-28 22:00" }), ev("08:00", "08:15", "Sourdough"),
                         ev("08:30", "09:00", "Later")];
            compare(Week.lanes(top).map(x => x.lanes), [1, 1, 1]);
            compare(Week.lanes(top, 8 * 60, 25).map(x => [x.event.title, x.lane, x.lanes]),
                    [["Late", 0, 2], ["Sourdough", 1, 2], ["Later", 0, 1]]);
        }

        function test_lanes_cap_three_plus_more() {
            const four = Week.lanes([ev("11:00", "12:00", "Tour"), ev("11:00", "11:45", "Breakfast"),
                                     ev("11:15", "12:00", "Photo"), ev("11:30", "12:00", "Gift shop")]);
            compare(four.length, 3);
            compare(four.slice(0, 2).map(x => [x.event.title, x.lane, x.lanes]), [["Tour", 0, 3], ["Breakfast", 1, 3]]);
            const more = four[2];
            compare(more.more, 2);
            compare(more.lane, 2);
            compare(more.lanes, 3);
            compare(more.event.title, "+2");
            compare(more.event.start, "11:15");
            compare(more.event.end, "12:00");
            compare(more.events.map(e => e.title), ["Photo", "Gift shop"]);

            const five = Week.lanes([ev("11:00", "12:00"), ev("11:00", "12:00"), ev("11:00", "12:00"),
                                     ev("11:00", "12:00"), ev("11:00", "12:00")]);
            compare(five.length, 3);
            compare(five[2].more, 3);
            // One long event links unrelated overlaps into one group: only the
            // 9\u202fam overlap overflows; 3\u202fpm still fits lane 2 and the "+N" spans 9-10 only.
            const chain = Week.lanes([ev("09:00", "17:00", "Work"), ev("09:00", "10:00", "A"), ev("09:00", "10:00", "B"),
                                      ev("09:00", "10:00", "C"), ev("15:00", "16:00", "D"), ev("15:00", "16:00", "E")]);
            compare(chain.map(x => [x.event.title, x.lane, x.lanes]),
                    [["Work", 0, 3], ["A", 1, 3], ["D", 1, 3], ["E", 2, 3], ["+2", 2, 3]]);
            compare([chain[4].event.start, chain[4].event.end], ["09:00", "10:00"]);
            compare(chain[4].events.map(e => e.title), ["B", "C"]);
            // Exactly three: no "+N".
            compare(Week.lanes([ev("11:00", "12:00"), ev("11:00", "12:00"), ev("11:00", "12:00")]).map(x => x.lane), [0, 1, 2]);
        }

        function test_lanes_pack_as_drawn() {
            // One line is 25 min here: an 8:00-8:05 event draws to 8:25, so the
            // 8:05 event goes beside it, not over its text...
            const short = Week.lanes([ev("08:00", "08:05", "Feed cat"), ev("08:05", "08:45", "School run"),
                                      ev("08:45", "09:30", "Later")], 8 * 60, 25);
            compare(short.map(x => [x.event.title, x.lane, x.lanes]),
                    [["Feed cat", 0, 2], ["School run", 1, 2], ["Later", 0, 1]]);
            // ...and back to back from a line on still stack.
            compare(Week.lanes([ev("09:00", "09:30", "A"), ev("09:30", "10:00", "B")], 8 * 60, 25).map(x => x.lanes), [1, 1]);
            // Two events with no length at the same time: side by side, with or without a line.
            for (const args of [[8 * 60, 25], []]) {
                const zero = Week.lanes.apply(null, [[ev("09:00", "09:00", "Pills"), ev("09:00", "09:00", "Plants")]].concat(args));
                compare(zero.map(x => [x.event.title, x.lane, x.lanes]), [["Pills", 0, 2], ["Plants", 1, 2]], args.length ? "line" : "none");
            }
            // A part from the day before that ends just under the grid's top
            // draws a line from the top: an event starting in that line goes beside it.
            const night = Week.lanes([ev("00:00", "08:10", "Night shift", { from: "2026-11-28 22:00" }),
                                      ev("08:15", "09:00", "Breakfast")], 8 * 60, 25);
            compare(night.map(x => [x.event.title, x.lane, x.lanes]), [["Night shift", 0, 2], ["Breakfast", 1, 2]]);
            // A "+N" keeps the real times.
            const more = Week.lanes([ev("09:00", "09:05"), ev("09:00", "09:05"), ev("09:00", "09:05"), ev("09:00", "09:05")], 8 * 60, 25);
            compare([more[2].event.title, more[2].event.start, more[2].event.end], ["+2", "09:00", "09:05"]);
        }

        function test_all_day_joined_and_more() {
            const r = Week.allDayRows(days3([allDay("Banana bread"), allDay("Recycling"), allDay("Birthday")],
                                            [allDay("Travel"), allDay("Travel")],
                                            [allDay("Tikka"), allDay("Travel")]), 2);
            compare(r.bars, [
                { title: "Banana bread", firstDay: 0, lastDay: 0, row: 0 },
                { title: "Travel", firstDay: 1, lastDay: 2, row: 0 },      // Mon and Tue joined (deduped on Mon)
                { title: "Tikka", firstDay: 2, lastDay: 2, row: 1 }
            ]);
            compare(r.more, [2, 0, 0]);                                    // Sunday's 2nd and 3rd behind "+2 more"
            compare(r.rows, 2);

            // Longest first; a row-2 bar is cut around a day that overflows.
            const cut = Week.allDayRows(days3([allDay("A"), allDay("B")], [allDay("C"), allDay("A"), allDay("B")],
                                              [allDay("A"), allDay("B")]), 2);
            compare(cut.bars, [
                { title: "A", firstDay: 0, lastDay: 2, row: 0 },
                { title: "B", firstDay: 0, lastDay: 0, row: 1 },
                { title: "B", firstDay: 2, lastDay: 2, row: 1 }
            ]);
            compare(cut.more, [0, 2, 0]);
            // The same title with a day between: two bars.
            compare(Week.allDayRows(days3([allDay("X")], [], [allDay("X")]), 2).bars.length, 2);
            compare(Week.allDayRows(days3([ev("09:00", "10:00")]), 2), { bars: [], more: [0, 0, 0], rows: 0 });

            // The view: Travel one bar across Mon and Tue, "+2 more" in Sunday's 2nd row.
            const v = view(days3([allDay("Banana bread"), allDay("Recycling"), allDay("Birthday")], [allDay("Travel")],
                                 [allDay("Tikka"), allDay("Travel")]));
            const travel = all(v, "allDay").find(b => b.bar.title === "Travel");
            near(leftOf(travel, v), v.colX(1), "travel starts Monday");
            near(rightOf(travel, v), v.colX(2) + v.colW, "travel ends Tuesday");
            const more = all(v, "allDayMore");
            compare(more.length, 1);
            compare(more[0].text, "+2 more");
            compare(more[0].color, Theme.grey);
            compare(more[0].font.pixelSize, Theme.label[0]);
            near(leftOf(more[0], v), v.colX(0) + Theme.px(5), "+2 more in Sunday's column");
            const tikka = all(v, "allDay").find(b => b.bar.title === "Tikka");
            verify(topOf(more[0], v) > topOf(travel, v) + travel.height / 2, "+2 more on the second row");
            compare(tikka.color, Theme.ground);
            verify(v.gridTop > bottomOf(tikka, v), "the grid starts under the band");
        }

        function test_time_text_forms() {
            compare(Week.timeText(ev("09:30", "10:00")), "9:30–10\u202fam");
            compare(Week.timeText(ev("13:00", "15:00")), "1–3\u202fpm");
            compare(Week.timeText(ev("12:00", "13:00")), "noon–1\u202fpm");
            compare(Week.timeText(ev("11:00", "13:30")), "11\u202fam–1:30\u202fpm");
            compare(Week.timeText(ev("11:30", "12:00")), "11:30\u202fam–noon");
            compare(Week.timeText(ev("22:00", "23:59")), "10\u202fpm–midnight");
            compare(Week.timeText(ev("22:00", "23:59", "", { until: "2026-12-01 01:00" }), "2026-11-30"), "10\u202fpm ↓ until 1\u202fam");
            compare(Week.timeText(ev("00:00", "01:00", "", { from: "2026-11-30 22:00" }), "2026-12-01"), "from 10\u202fpm");
            // Further than the next or previous day: the day's name.
            compare(Week.timeText(ev("09:00", "23:59", "", { until: "2026-12-02 17:00" }), "2026-11-29"), "9\u202fam ↓ until Wed 5\u202fpm");
            compare(Week.timeText(ev("00:00", "23:59", "", { from: "2026-11-29 09:00", until: "2026-12-01 17:00" }), "2026-11-30"),
                    "from 9\u202fam ↓ until 5\u202fpm");
            // The start alone, for when the range doesn't fit.
            compare(Week.startText(ev("13:30", "14:30")), "1:30");
            compare(Week.startText(ev("12:00", "13:00")), "noon");
            compare(Week.startText(ev("00:00", "01:00", "", { from: "2026-11-30 22:00" })), "");
        }

        // ---- the view

        function test_geometry() {
            const v = view(days3([ev("09:00", "10:00", "Standup")]));
            near(v.gridX, Theme.px(59), "gutter");
            near(v.colW, 237.6 * Theme.dp, "column width");
            for (let i = 1; i < 3; i++)
                near(v.colX(i) - v.colX(i - 1) - v.colW, Theme.px(6), "gap " + i);
            near(v.colX(2) + v.colW, v.width - Theme.pad, "right padding");

            const heads = [0, 1, 2].map(i => find(v, "dayHeader" + i));
            compare(heads.map(h => h.text), ["Sun 29", "Mon 30", "Tue 1 Dec"]);
            heads.forEach((h, i) => {
                near(leftOf(h, v), v.colX(i), "header " + i);
                near(capTop(h, v), Theme.pad + Theme.capTop(Theme.text[0], Theme.text[1], Theme.sansCap), "header caps " + i);
                compare(h.font.pixelSize, Theme.text[0]);
            });
            compare(heads[0].font.bold, true);
            compare(heads[0].color, Theme.ink);
            compare(heads[1].font.bold, false);
            compare(heads[1].color, Theme.grey);

            // The × at the far right of the header row, a 24 px icon in 54 x 44.
            const close = find(v, "close");
            compare(close.iconName, "close-grey");
            const icon = find(close, "icon");
            compare(close.width, Theme.px(54));
            compare(close.height, Theme.px(44));
            compare(icon.size, Theme.px(24));
            near(rightOf(icon, v), v.width - Theme.pad, "× right edge");
            const capMid = capTop(heads[0], v) + Theme.sansCap * Theme.text[0] / 2;
            near(topOf(icon, v) + icon.height / 2, capMid, "× on the header row");
            verify(rightOf(heads[2], v) <= leftOf(close, v), "the last header stops at the ×");
            closedSpy.target = v; closedSpy.clear();
            mouseClick(close);
            compare(closedSpy.count, 1);

            // Hour rules and labels: 8\u202fam to 8\u202fpm, "noon" at 12, the grid to the bottom padding.
            compare([v.startHour, v.endHour], [8, 20]);
            const labels = all(v, "hourLabel");
            compare(labels.length, 13);
            compare(labels[0].text, "8\u202fam");
            compare(labels[4].text, "noon");
            compare(labels[12].text, "8\u202fpm");
            labels.forEach(l => {
                compare(l.color, Theme.grey);
                compare(l.font.pixelSize, Theme.label[0]);
                verify(leftOf(l, v) >= Theme.pad && rightOf(l, v) <= v.gridX, l.text + " in the gutter");
            });
            const rules = all(v, "hourRule");
            compare(rules.length, 13);
            compare(rules[0].color, Theme.track);
            near(leftOf(rules[0], v), v.gridX, "rule start");
            near(rightOf(rules[0], v), v.width - Theme.pad, "rule end");
            near(topOf(rules[12], v) + rules[12].height / 2, v.gridBottom, "last rule at the grid's bottom");
            verify(v.height - Theme.pad - v.gridBottom < Theme.px(10), "grid to the bottom padding");

            // An event: its bar at the hour's true length, the title beside it, the time after.
            const box = eventBox(v, "Standup");
            const bar = find(box, "bar");
            near(leftOf(bar, v), v.colX(0), "bar at the column's left");
            compare(bar.width, Theme.px(3));
            near(topOf(bar, v), v.yOf(9 * 60), "bar top at 9");
            near(bottomOf(bar, v), v.yOf(10 * 60) - Theme.px(2), "bar to 10, 2 px clear");
            compare(find(box, "title").text, "Standup");
            compare(find(box, "title").font.pixelSize, Theme.label[0]);
            compare(find(box, "after").text, "9–10\u202fam");
            compare(find(box, "after").color, Theme.grey);
        }

        function test_short_event_min_height() {
            const v = view(days3([], [ev("09:00", "09:15", "Call Mum"), ev("09:15", "10:15", "Next"),
                                      ev("13:00", "13:15", "Alone")]));
            const call = eventBox(v, "Call Mum"), next = eventBox(v, "Next"), alone = eventBox(v, "Alone");
            // Short: one text line tall at least, the line inside the box…
            compare(v.oneLine, Theme.px(22));
            near(alone.height, v.oneLine, "one line");
            verify(alone.height > v.yOf(13 * 60 + 15) - v.yOf(13 * 60), "taller than its 15 minutes");
            const t = find(alone, "title"), fill = find(alone, "fill");
            verify(capTop(t, v) >= topOf(fill, v) + Theme.px(3), "capitals inside the top");
            verify(capTop(t, v) + v.lineInk <= bottomOf(fill, v), "descenders inside the bottom: "
                   + (capTop(t, v) + v.lineInk) + " vs " + bottomOf(fill, v));
            // …so the event starting within that line goes beside it, its text clear.
            near(call.height, v.oneLine, "call one line");
            verify(topOf(next, v) < bottomOf(call, v), "next starts within call's line");
            verify(leftOf(next, v) >= rightOf(call, v), "beside");
            // 25 minutes is under a line here too (about 44 px an hour), so it
            // is a line tall, and the lanes see it as one: the next event goes beside.
            const v3 = view(days3([ev("09:00", "09:25", "Quick"), ev("09:25", "10:00", "Then")]));
            near(eventBox(v3, "Quick").height, v3.oneLine, "25 min: a line");
            verify(leftOf(eventBox(v3, "Then"), v3) >= rightOf(eventBox(v3, "Quick"), v3), "beside it");
            // Longer than a line, the true length; back to back, stacked 2 px apart.
            const v2 = view(days3([ev("09:00", "09:30", "Half"), ev("09:30", "10:00", "After")]));
            const half = eventBox(v2, "Half"), after = eventBox(v2, "After");
            near(half.height, v2.yOf(9 * 60 + 30) - v2.yOf(9 * 60), "true length");
            near(bottomOf(half, v2), topOf(after, v2), "stacked");
            near(bottomOf(find(half, "bar"), v2), topOf(find(after, "bar"), v2) - Theme.px(2), "2 px between the bars");
            near(bottomOf(find(half, "fill"), v2), topOf(find(after, "fill"), v2) - Theme.px(2), "2 px between the boxes");
        }

        function test_boxes_filled() {
            const v = view(days3([ev("09:00", "10:30", "Standup"), ev("13:00", "14:00", "a"), ev("13:00", "14:00", "b"),
                                  ev("13:00", "14:00", "c"), ev("13:00", "14:00", "d")]));
            const box = eventBox(v, "Standup"), fill = find(box, "fill"), bar = find(box, "bar");
            // The lane's width, the box's length less the 2 px gap, the lightest grey.
            compare(fill.color, Theme.ground);
            near(leftOf(fill, v), v.colX(0), "fill from the column's left");
            near(rightOf(fill, v), v.colX(0) + v.colW, "fill across the lane");
            near(topOf(fill, v), v.yOf(9 * 60), "fill top");
            near(bottomOf(fill, v), v.yOf(10 * 60 + 30) - Theme.px(2), "fill bottom");
            // The bar on it at the left, the text on the fill: no white backing.
            verify(bar.z >= fill.z && box.children.indexOf(bar) > box.children.indexOf(fill), "bar over the fill");
            compare(bar.color, Theme.ink);
            for (const b of all(v, "event"))
                for (const c of b.children)
                    verify(!(c instanceof Rectangle) || c.color !== Theme.paper, b.entry.event.title + ": no white backing");
            const title = find(box, "title");
            verify(leftOf(title, v) >= rightOf(bar, v) && rightOf(title, v) <= rightOf(fill, v) - v.textEnd + 0.5, "title on the fill");
            // A "+N" is the same box.
            const more = eventBox(v, "+2");
            compare(find(more, "fill").color, Theme.ground);
            compare(find(more, "fill").width, more.width);
        }

        function test_hour_rule_hidden_under_a_box() {
            // 9 to 10:30 on Sunday covers the 10\u202fam rule in Sunday's column; Monday's shows.
            const v = view(days3([ev("09:00", "10:30", "Standup")]));
            const img = grabImage(v);
            const y = v.yOf(10 * 60);
            const under = img.pixel(Math.round(v.colX(0) + v.colW / 2), y);
            const open = img.pixel(Math.round(v.colX(1) + v.colW / 2), y);
            verify(Qt.colorEqual(under, Theme.ground), "rule hidden: " + under);
            verify(Qt.colorEqual(open, Theme.track), "rule shown: " + open);
        }

        function test_box_ends_on_the_last_rule() {
            // Seen on the tablet: two 6-10\u202fpm events, the grid ending at 10\u202fpm.
            const v = view(days3([], [], [ev("18:00", "22:00", "Eastra"), ev("18:00", "22:00", "Eastravaganza")]));
            compare(v.endHour, 22);
            const labels = all(v, "hourLabel");
            compare(labels[labels.length - 1].text, "10\u202fpm");
            for (const t of ["Eastra", "Eastravaganza"]) {
                const b = eventBox(v, t);
                verify(!b.openBottom, t + " ends on the grid");
                near(bottomOf(find(b, "fill"), v), v.gridBottom - Theme.px(2), t + " 2 px short of the last rule");
                verify(leftOf(b, v) >= v.gridX, t + " clear of the labels");
            }
            verify(bottomOf(labels[labels.length - 1], v) <= v.height, "the last label inside the view");
        }

        function test_continuation_just_into_the_grid_one_line() {
            // From yesterday until 8:10: 10 minutes on an 8\u202fam grid, so a line tall, not its sliver.
            const v = view(days3([ev("00:00", "08:10", "Night shift", { from: "2026-11-28 22:00" }), ev("08:15", "09:00", "Breakfast")]));
            compare(v.startHour, 8);
            const night = eventBox(v, "Night shift"), breakfast = eventBox(v, "Breakfast");
            near(topOf(night, v), v.gridTop, "at the grid's top");
            verify(night.height >= v.oneLine, "one line: " + night.height);
            verify(night.openTop);
            verify(leftOf(breakfast, v) >= rightOf(night, v), "breakfast beside it");
            // One that runs well into the grid keeps its length.
            const v2 = view(days3([ev("00:00", "10:00", "Night shift", { from: "2026-11-28 22:00" })]));
            near(eventBox(v2, "Night shift").height, v2.yOf(10 * 60) - v2.gridTop, "true length shown");
        }

        function test_past_events_grey() {
            // Now 10:15 on Sunday: what ended by then is grey, today only.
            const v = view(days3([ev("00:00", "01:00", "Late show", { from: "2026-11-28 23:00" }), ev("09:00", "10:15", "Done"),
                                  ev("10:00", "10:30", "Running"), ev("14:00", "15:00", "Later")],
                                 [ev("09:00", "09:30", "Tomorrow")]));
            for (const t of ["Late show", "Done"]) {
                const b = eventBox(v, t);
                verify(b.past, t);
                compare(find(b, "bar").color, Theme.grey, t + " bar");
                compare(find(b, "title").color, Theme.grey, t + " title");
            }
            for (const t of ["Running", "Later", "Tomorrow"]) {
                const b = eventBox(v, t);
                verify(!b.past, t);
                compare(find(b, "bar").color, Theme.ink, t + " bar");
                compare(find(b, "title").color, Theme.ink, t + " title");
            }
            // The now line moves on: at 10:30 "Running" is past too.
            v.nowQuarter = new Date(2026, 10, 29, 10, 30);
            verify(eventBox(v, "Running").past);
            // A "+N" box is past when everything in it is.
            const v2 = view(days3([ev("09:00", "10:00", "a"), ev("09:00", "10:00", "b"), ev("09:00", "10:00", "c"),
                                   ev("09:00", "10:00", "d")]));
            verify(eventBox(v2, "+2").past);
        }

        function test_now_line_only_today_at_quarter() {
            const v = view(days3([ev("09:00", "10:00")], [ev("09:00", "10:00")], [ev("09:00", "10:00")]));
            const line = find(v, "nowLine");
            verify(line.visible);
            near(leftOf(line, v), v.colX(0), "today's column");
            near(rightOf(line, v), v.colX(0) + v.colW, "today's column only");
            compare(line.height, Theme.px(2));
            near(topOf(line, v) + line.height / 2, v.yOf(10 * 60 + 15), "at 10:15");
            const dot = find(v, "nowDot");
            near(dot.mapToItem(v, dot.width / 2, 0).x, v.colX(0), "dot at the line's left");
            compare(line.color, Theme.ink);

            v.nowQuarter = new Date(2026, 10, 29, 16, 45);
            near(topOf(line, v) + line.height / 2, v.yOf(16 * 60 + 45), "at 4:45");
            // Today is the data's second day (data from yesterday): its column.
            v.todayDate = new Date(2026, 10, 30);
            near(leftOf(line, v), v.colX(1), "Monday's column");
            // No column for today, or now outside the hours: no line.
            v.todayDate = new Date(2026, 11, 5);
            verify(!line.visible, "no column is today");
            v.todayDate = new Date(2026, 10, 29);
            v.nowQuarter = new Date(2026, 10, 29, 6, 0);
            verify(!line.visible, "before the first hour");
            v.nowQuarter = new Date(2026, 10, 29, 22, 15);
            verify(!line.visible, "after the last hour");
        }

        function test_clipped_events_open_edged() {
            const v = view(days3([], [ev("22:00", "23:59", "Stargazing", { until: "2026-12-01 01:00" })],
                                     [ev("00:00", "01:00", "Stargazing", { from: "2026-11-30 22:00" }), ev("08:00", "08:15", "Sourdough")]));
            compare([v.startHour, v.endHour], [8, 23]);
            const boxes = all(v, "event").filter(b => b.entry.event.title === "Stargazing");
            compare(boxes.length, 2);
            const mon = boxes.find(b => leftOf(b, v) < v.colX(2)), tue = boxes.find(b => leftOf(b, v) >= v.colX(2));
            // Monday: from 10\u202fpm, the bar open to the grid's bottom edge.
            verify(mon.openBottom && !mon.openTop);
            near(topOf(find(mon, "bar"), v), v.yOf(22 * 60), "Monday's part starts at 10\u202fpm");
            near(bottomOf(find(mon, "bar"), v), v.gridBottom, "open to the bottom");
            compare(find(mon, "after").text, "10\u202fpm ↓ until 1\u202fam".replace(" ↓ ", "↓"));
            // Tuesday: all before the first hour, one line open at the grid's top.
            verify(tue.openTop && !tue.openBottom);
            near(topOf(find(tue, "bar"), v), v.gridTop, "open at the top");
            verify(tue.height >= v.oneLine);
            compare(tue.time, "from 10\u202fpm");
            // An event at the grid's top goes beside it, not under it.
            const sourdough = eventBox(v, "Sourdough");
            near(topOf(sourdough, v), v.gridTop, "sourdough at 8");
            verify(leftOf(sourdough, v) >= rightOf(tue, v), "beside");
        }

        function test_long_titles_wrap_or_elide() {
            const long = "Seahawks at 49ers in the late game";
            const v = view(days3([ev("13:00", "15:00", long), ev("13:30", "14:30", "Grandma video call"),
                                  ev("14:00", "14:45", "Bake banana bread")]));
            // Tall and narrow: the title wraps at spaces, the time on its own line.
            const tall = eventBox(v, long);
            const t = find(tall, "title");
            verify(t.lineCount >= 2, "wraps: " + t.lineCount);
            verify(t.truncated || t.lineCount * Theme.label[1] <= tall.height);
            verify(find(tall, "timeLine").visible);
            compare(find(tall, "timeLine").text, "1–3\u202fpm");
            // Short: one elided line, no time.
            const short = eventBox(v, "Bake banana bread");
            compare(find(short, "title").lineCount, 1);
            verify(find(short, "title").truncated);
            verify(!find(short, "after").visible && !find(short, "timeLine").visible);
            // The text keeps inside its lane.
            verify(rightOf(find(short, "title"), v) <= v.colX(0) + v.colW + 0.5);
        }

        function test_narrow_lane_title_by_its_bar() {
            // Seen on the tablet: two 6–10\u202fpm events side by side in the last
            // column, the second's title against the column's right edge. The
            // layout was right; the real title began with an emoji the tablet
            // can't draw (it keeps its width), which the add-on now trims.
            // In two lanes and in three, each title starts the inset after its
            // bar and ends inside its lane.
            const two = view(days3([], [], [ev("18:00", "22:00", "Eastra"), ev("18:00", "22:00", "Eastravaganza")]));
            const three = view(days3([], [], [ev("18:00", "22:00", "Eastra"), ev("18:00", "22:00", "Eastravaganza"),
                                              ev("18:00", "22:00", "Eastravaganza finale")]));
            for (const [v, t] of [[two, "Eastra"], [two, "Eastravaganza"], [three, "Eastravaganza"], [three, "Eastravaganza finale"]]) {
                const box = eventBox(v, t), bar = find(box, "bar"), title = find(box, "title");
                near(leftOf(title, v) - rightOf(bar, v), v.textInset - bar.width, t + " beside its bar");
                verify(leftOf(title, v) + title.contentWidth <= rightOf(box, v) + 0.5,
                       t + " inside its lane: " + (leftOf(title, v) + title.contentWidth) + " vs " + rightOf(box, v));
            }
            compare(find(eventBox(two, "Eastra"), "after").text, "6–10\u202fpm");
            const second = eventBox(two, "Eastravaganza");
            verify(!find(second, "after").visible);
            verify(find(second, "timeLine").visible, "the time on the next line");
            near(leftOf(find(second, "timeLine"), two), leftOf(find(second, "title"), two), "time under the title");
            // Too narrow for the word: one elided line.
            verify(find(eventBox(three, "Eastravaganza"), "title").truncated);
        }
    }

    // ---- the dashboard's side: opening and closing
    Component { id: spyC; SignalSpy { } }
    Component { id: policyC; QtObject { property int soon: 0; function refreshSoon() { soon++; } } }
    Component {
        id: dashC
        Dashboard {
            d: root.dashData()
            now: new Date(2026, 10, 29, 10, 7); art: undefined; artBase: ""
        }
    }
    function dashData(extra) {
        return Object.assign({
            summary: "Rain later.",
            calendar: { today: [ev("09:00", "10:00", "Standup")], days: days3([ev("09:00", "10:00", "Standup")], [ev("11:00", "12:00", "Dentist")]) },
            cards: [{ type: "actions", label: "Actions", buttons: [{ kind: "cook", name: "Cook" }] }]
        }, extra || {});
    }

    TestCase {
        name: "WeekDashboard"
        when: windowShown

        function init() { failOnWarning(/.?/); }
        function make(props, idleMs) {
            const policy = createTemporaryObject(policyC, root);
            const dash = createTemporaryObject(dashC, root, Object.assign({ policy: policy, artCount: 3 }, props || {}));
            verify(dash);
            if (idleMs)
                dash.pages.idleMs = idleMs;
            return dash;
        }
        function weekLayer(dash) { return find(dash, "weekLayer"); }
        function view(dash) { return find(dash, "weekView"); }
        function tapToday(dash) { const t = find(dash, "eventsTap"); mouseClick(t, t.width / 2, t.height / 2); }

        function test_tap_today_opens_and_refreshes() {
            const dash = make();
            verify(!weekLayer(dash).visible);
            tapToday(dash);
            verify(dash.pages.page === "calendar");
            verify(weekLayer(dash).visible);
            compare(dash.policy.soon, 1);
            compare(view(dash).shownDays.length, 3);
        }
        function test_taps_do_not_fall_through() {
            const control = make();
            const cart = find(control, "art");
            mouseClick(cart, cart.width / 2, cart.height / 2);
            compare(control.pages.page, "gallery", "control: the art takes taps while closed");
            const dash = make();
            const art = find(dash, "art");
            tapToday(dash);
            compare(dash.policy.soon, 1);
            mouseClick(art, art.width / 2, art.height / 2);
            tapToday(dash);
            compare(dash.pages.page, "calendar", "no tap reaches the dashboard under the view");
            compare(dash.policy.soon, 1);
        }
        function test_art_tap_opens_gallery_page() {
            const dash = make();
            const art = find(dash, "art");
            mouseClick(art, art.width / 2, art.height / 2);
            compare(dash.pages.page, "gallery");
            compare(dash.policy.soon, 1);
        }
        function test_covered_hides_cooking_view() {
            const dash = make({ d: dashData({ cooking: { view: "picker", planned: [], recent: [], categories: [] } }) });
            verify(dash.cooking);
            verify(find(dash, "cookingView").visible);
            verify(find(dash, "cookingHome").visible);
            dash.pages.open("calendar");
            verify(!find(dash, "cookingView").visible);
            verify(!find(dash, "cookingHome").visible);
            verify(weekLayer(dash).visible);
        }
        function test_opens_offline_and_empty() {
            const dash = make({ online: false, d: dashData({ calendar: { today: [], days: days3() } }) });
            tapToday(dash);
            verify(weekLayer(dash).visible);
            compare(dash.policy.soon, 1);
        }
        function test_close_button_and_refresh() {
            const dash = make();
            tapToday(dash);
            const x = find(view(dash), "close");
            compare(x.iconName, "close-grey");
            mouseClick(x, x.width / 2, x.height / 2);
            verify(dash.pages.page !== "calendar");
            verify(!weekLayer(dash).visible);
            compare(dash.policy.soon, 2);
        }
        function test_idle_close_after_15_min() {
            const dash = make({}, 400);
            tapToday(dash);
            tryVerify(() => dash.pages.page !== "calendar", 2000);
            compare(dash.policy.soon, 2);
            verify(!weekLayer(dash).visible);
        }
        function test_tap_restarts_idle() {
            const dash = make({}, 600);
            tapToday(dash);
            wait(400);
            mouseClick(weekLayer(dash), 300, 300);     // a tap in the view
            wait(400);
            verify(dash.pages.page === "calendar", "restarted");
            compare(dash.policy.soon, 1);
            tryVerify(() => dash.pages.page !== "calendar", 2000);
            compare(dash.policy.soon, 2);
        }
        function test_default_idle_is_15_min() {
            compare(make().pages.idleMs, 15 * 60000);
        }
        function test_now_quarter_steps() {
            const dash = make();
            const at = (h, m) => new Date(2026, 10, 29, h, m);
            dash.now = at(10, 14);
            compare(dash.nowQuarter.getTime(), at(10, 0).getTime());
            tapToday(dash);
            let changes = 0;
            const before = view(dash).nowQuarter.getTime();
            view(dash).nowQuarterChanged.connect(() => changes++);
            dash.now = at(10, 1); dash.now = at(10, 8); dash.now = at(10, 14);
            compare(changes, 0);
            compare(view(dash).nowQuarter.getTime(), before);
            dash.now = at(10, 15);
            compare(changes, 1);
            compare(view(dash).nowQuarter.getTime(), at(10, 15).getTime());
            dash.now = at(10, 44);
            compare(view(dash).nowQuarter.getTime(), at(10, 30).getTime());
            dash.now = at(10, 45);
            compare(view(dash).nowQuarter.getTime(), at(10, 45).getTime());
        }
        function test_midnight_rolls_days() {
            const dash = make();
            tapToday(dash);
            const v = view(dash);
            compare(v.todayColumn, 0);
            dash.d = dashData({ calendar: { today: [], days: [{ date: "2026-11-30", events: [] }, { date: "2026-12-01", events: [] },
                                                              { date: "2026-12-02", events: [] }] } });
            dash.now = new Date(2026, 10, 30, 0, 0);
            compare(v.shownDays[0].date, "2026-11-30");
            compare(v.todayColumn, 0);
            compare(find(v, "dayHeader2").text, "Wed 2");
        }
        function test_fallback_without_days() {
            const dash = make({ d: dashData({ calendar: { today: [ev("09:00", "10:00", "Standup")] } }) });
            tapToday(dash);
            const v = view(dash);
            compare(v.shownDays.length, 1);
            compare(v.shownDays[0].date, "2026-11-29");
            compare(v.todayColumn, 0);
            verify(eventBox(v, "Standup"));
        }
        function test_finished_timer_closes_week() {
            const t = (id, status) => ({ entity: "timer_list.k", id: id, name: id, status: status,
                                         finishesAt: status === "active" ? "2026-11-29T18:20:00Z" : null, remaining: null });
            const dash = make({ d: dashData({ activity: { timers: [t("rice", "finished"), t("pasta", "active")], media: [] } }) });
            tapToday(dash);
            compare(dash.policy.soon, 1);
            // Already finished at opening, or another push of the same: it stays open.
            dash.d = dashData({ activity: { timers: [t("rice", "finished"), t("pasta", "active"), t("tea", "active")], media: [] } });
            verify(dash.pages.page === "calendar", "rice was finished before");
            compare(dash.policy.soon, 1);
            // Pasta finishes: closed, with the one refresh.
            dash.d = dashData({ activity: { timers: [t("rice", "finished"), t("pasta", "finished"), t("tea", "active")], media: [] } });
            verify(dash.pages.page !== "calendar");
            verify(!weekLayer(dash).visible);
            verify(find(dash, "activity").visible);
            compare(dash.policy.soon, 2);
            // Opened again with pasta finished: stays open until another finishes.
            tapToday(dash);
            dash.d = dashData({ activity: { timers: [t("pasta", "finished"), t("tea", "active")], media: [] } });
            verify(dash.pages.page === "calendar");
            dash.d = dashData({ activity: { timers: [t("pasta", "finished"), t("tea", "finished")], media: [] } });
            verify(dash.pages.page !== "calendar");
        }
        function test_dashboard_hidden_under_week() {
            const t = (id, status) => ({ entity: "timer_list.k", id: id, name: id, status: status,
                                         finishesAt: status === "active" ? "2026-11-29T18:20:00Z" : null, remaining: null });
            const two = { activity: { timers: [t("rice", "finished"), t("pasta", "finished")], media: [] } };
            const one = { activity: { timers: [t("pasta", "finished")], media: [] } };
            // Control: closed, a finished row going moves the black: a full refresh.
            const closed = make({ d: dashData(two) });
            closed.d = dashData(one);
            compare(closed.policy.soon, 1, "control");
            // Open: nothing under the view asks for one, and it is all hidden.
            const dash = make({ d: dashData(two) });
            tapToday(dash);
            compare(dash.policy.soon, 1);
            for (const name of ["masthead", "events", "eventsTap", "weather", "todo", "summary", "art", "activity", "slot0"])
                verify(!find(dash, name).visible, name + " hidden");
            dash.d = dashData(one);
            verify(dash.pages.page === "calendar");
            compare(dash.policy.soon, 1, "no refresh from the panel");
            // Closing shows it again.
            const x = find(view(dash), "close");
            mouseClick(x, x.width / 2, x.height / 2);
            compare(dash.policy.soon, 2);
            for (const name of ["masthead", "events", "weather", "todo", "summary", "activity", "slot0"])
                verify(find(dash, name).visible, name + " shown");
        }
        function test_cooking_closes_week() {
            const dash = make();
            tapToday(dash);
            compare(dash.policy.soon, 1);
            dash.d = dashData({ cooking: { view: "picker", planned: [], recent: [], categories: [] } });
            verify(dash.cooking);
            verify(dash.pages.page !== "calendar");
            verify(!weekLayer(dash).visible);
            verify(!find(dash, "eventsTap").visible);
            compare(dash.policy.soon, 2);          // the cooking view's refresh covers both
        }
    }
}
