import QtQuick
import QtTest
import inkdash
import "../qml/Fmt.js" as Fmt

Item {
    id: root
    width: 1872; height: 1404

    Component { id: heatC; HeatCard { climate: ({ mode: "heat", action: "heating", current: 66, heatTo: 68, coolTo: 76 }) } }
    Component { id: dualC; HeatCard { climate: ({ mode: "heat_cool", action: "idle", current: 70, heatTo: 68, coolTo: 70 }) } }
    Component { id: rhC; HeatCard { climate: ({ mode: "heat", action: "heating", current: 66, heatTo: 68, coolTo: 76, humidity: 38 }) } }
    Component { id: nullC; HeatCard { climate: ({ mode: "off", action: "off", current: null, humidity: null, heatTo: null, coolTo: null }) } }
    Component { id: otherNullC; HeatCard { climate: ({ mode: "heat_cool", action: "idle", current: 70, heatTo: 68, coolTo: null }) } }
    Component { id: lightsC; ActionsCard { buttons: [{kind: "light", name: "A", on: true}, {kind: "light", name: "B", on: false}] } }
    Component { id: slotC; CardSlot { card: ({ type: "car", battery: 72, limit: 80, status: [{ text: "Locked", strong: false }, { text: "charging", strong: false }] }) } }
    Component { id: carC; CarCard { car: ({ battery: 72, limit: 80, status: [{ text: "Locked", strong: false }, { text: "charging", strong: false }] }) } }
    Component { id: homeC; HomeCard { status: ({ label: "Home", rows: [] }) } }

    Component { id: dashC; Dashboard { d: ({ cards: [{ type: "status", label: "Home", rows: [{icon: "check", text: "Everything locked", strong: false}] }] }); now: new Date(2026, 10, 26, 14, 47); art: undefined; artBase: "" } }

    function find(it, name) {
        if (it.objectName === name) return it;
        for (const c of it.children) {
            const f = find(c, name);
            if (f) return f;
        }
        return null;
    }

    function texts(root) {
        const out = [];
        (function walk(it) {
            if (it.text !== undefined && it.visible && it.text !== "") out.push(it.text);
            for (const c of it.children) walk(c);
        })(root);
        return out;
    }

    TestCase {
        name: "Cards"
        when: windowShown

        function test_canvas_and_card_geometry() {
            const dash = createTemporaryObject(dashC, root)
            compare(dash.height, 1404)
            compare(dash.col3, 549)                 // floor((1872 - 2 x 37 - 2 x 75) / 3)
            compare(dash.cardsTop, 1145)            // 1404 - 37 - 222
            compare(dash.topBottom, 1070)           // 1145 - 75
            for (let i = 0; i < 4; i++) {
                const slot = find(dash, "slot" + i)
                compare(slot.x, 37 + i * 487)           // 337 + 150
                compare(slot.width, 337)
            }
            compare(find(dash, "slot3").x + 337, 1835)   // 1872 - 37
        }

        function test_weather_tops_column_3() {
            const dash = createTemporaryObject(dashC, root)
            const wx = find(dash, "weather")
            verify(wx)
            compare(wx.x, 1285)                     // 37 + 2 x (549 + 75)
            compare(wx.y, 37)
            compare(wx.width, 549)
        }

        function test_cards_are_337_wide() {
            for (const c of [heatC, lightsC, carC, homeC])
                compare(createTemporaryObject(c, root).width, 337)
        }

        function namesOf(names) {
            const card = createTemporaryObject(lightsC, root, { buttons: names.map(n => ({kind: "light", name: n, on: true})) })
            return [0, 1, 2].map(i => find(card, "name" + i)).map(t => ({
                left: t.mapToItem(card, 0, 0).x, right: t.mapToItem(card, t.width, 0).x, t: t }))
        }

        function test_short_light_names_stay_whole() {
            for (const n of namesOf(["Living", "Kitchen", "Porch"]))
                verify(!n.t.truncated, n.t.text)
        }

        function test_light_names_do_not_overlap() {
            for (const names of [["Living", "Kitchen", "Porch"], ["Bedroom", "Kitchen", "Bathroom"],
                                 ["Living room", "Kitchen island", "Front porch"]]) {
                const n = namesOf(names)
                for (let i = 0; i < 2; i++)
                    verify(n[i + 1].left - n[i].right >= Theme.px(6) - 0.01, names[i] + " / " + names[i + 1])
            }
        }

        function test_long_light_names_are_elided() {
            const n = namesOf(["Living room", "Kitchen island", "Front porch"])
            for (const x of n) verify(x.t.truncated, x.t.text)
        }

        function test_heat() {
            const heat = createTemporaryObject(heatC, root)
            heat.step(1)
            compare(heat.target, 69)
            compare(heat.action, "Heating")
            heat.step(-4)
            compare(heat.target, 65)
            compare(heat.action, "Idle")
            for (let i = 0; i < 40; i++) heat.step(1)
            compare(heat.target, 80)
        }

        function test_heatResetsOnData() {
            const heat = createTemporaryObject(heatC, root)
            heat.step(3)
            heat.climate = ({ mode: "heat", action: "idle", current: 67, heatTo: 66, coolTo: 76 })
            compare(heat.target, 66)
            compare(heat.action, "Idle")
        }

        function test_heat_keeps_target_on_same_push() {
            const heat = createTemporaryObject(heatC, root)
            heat.step(1)
            heat.climate = ({ mode: "heat", action: "idle", current: 67, heatTo: 68, coolTo: 76 })
            compare(heat.target, 69)
        }

        function test_heat_resets_on_new_setpoint() {
            const heat = createTemporaryObject(heatC, root)
            heat.step(1)
            heat.climate = ({ mode: "heat", action: "idle", current: 67, heatTo: 70, coolTo: 76 })
            compare(heat.target, 70)
        }

        function test_light_keeps_toggle_on_same_push() {
            const lights = createTemporaryObject(lightsC, root)
            lights.toggle(1)
            lights.buttons = [{kind: "light", name: "A", on: true}, {kind: "light", name: "B", on: false}]
            compare(lights.on, [true, true])
        }

        function test_light_resets_only_changed_light() {
            const lights = createTemporaryObject(lightsC, root)
            lights.toggle(0)
            lights.toggle(1)
            compare(lights.on, [false, true])
            lights.buttons = [{kind: "light", name: "A", on: true}, {kind: "light", name: "B", on: true}]
            compare(lights.on, [false, true])
            lights.buttons = [{kind: "light", name: "A", on: false}, {kind: "light", name: "B", on: true}]
            compare(lights.on, [false, true])
            lights.toggle(0)
            lights.buttons = [{kind: "light", name: "A", on: false}, {kind: "light", name: "B", on: false}]
            compare(lights.on, [true, false])
        }

        function test_offline_row() {
            const dash = createTemporaryObject(dashC, root, { online: false, lastMessageAt: new Date(2026, 10, 26, 14, 47) })
            const home = find(dash, "status")
            verify(home)
            compare(home.rows.map(r => r.text), ["Everything locked"])
            compare(find(dash, "lastUpdated").text, "Last updated 2:47")
            compare(find(dash, "cookingHome").extraRows.length, 0)
            dash.lastMessageAt = undefined
            compare(find(dash, "status").rows.map(r => r.text), ["Everything locked"])
            compare(find(dash, "lastUpdated").text, "Not updated yet")
            dash.addFailure("Couldn't reach X")
            compare(find(dash, "status").rows.map(r => r.text), ["Couldn't reach X", "Everything locked"])
            dash.online = true
            compare(find(dash, "lastUpdated").text, "")
        }

        function test_dualHeatCappedBelowCool() {
            const dual = createTemporaryObject(dualC, root)
            dual.step(1)
            compare(dual.target, 68)
            dual.step(-1)
            compare(dual.target, 67)
            compare(dual.action, "Idle")
        }

        function test_humidity_in_the_grey_line() {
            const heat = createTemporaryObject(rhC, root)
            compare(find(heat, "line").text, "Heating · RH 38%")
            compare(find(heat, "rh"), null)        // the label row is just the title
        }

        function test_humidity_left_out_when_unknown() {
            const heat = createTemporaryObject(heatC, root)
            compare(find(heat, "line").text, "Heating")
        }

        function test_null_setpoint() {
            failOnWarning(/.*/)
            const card = createTemporaryObject(nullC, root)
            const t = texts(card)
            verify(t.indexOf("—") >= 0)
            verify(t.indexOf("Off") >= 0)
            compare(find(card, "line").text, "Off")
            card.step(1)
            compare(card.target, null)
        }

        function test_heat_cool_other_null() {
            failOnWarning(/.*/)
            const card = createTemporaryObject(otherNullC, root)
            card.step(1)
            compare(card.target, 69)
            for (let i = 0; i < 20; i++) card.step(1)
            compare(card.target, 80)
        }

        function test_lights() {
            const lights = createTemporaryObject(lightsC, root)
            lights.toggle(1)
            compare(lights.on, [true, true])
            lights.toggle(0)
            compare(lights.on, [false, true])
            lights.buttons = [{kind: "light", name: "A", on: false}, {kind: "light", name: "B", on: false}]
            compare(lights.on, [false, true])   // A reported changed; B kept its local toggle
        }

        function test_slot_picks_component() {
            const slot = createTemporaryObject(slotC, root)
            compare(slot.item.objectName, "car")
            slot.card = ({ type: "media" })
            compare(slot.item, null)
            slot.card = undefined
            compare(slot.item, null)
            const types = { climate: "climate", actions: "actions", status: "status" }
            for (const t in types) {
                slot.card = ({ type: t, buttons: [], rows: [], mode: "heat", action: "idle", current: 66, heatTo: 68, coolTo: 76 })
                compare(slot.item.objectName, types[t])
            }
        }

        function test_slot_keeps_item_when_type_same() {
            const slot = createTemporaryObject(slotC, root)
            const first = slot.item
            verify(first !== null)
            slot.card = ({ type: "car", battery: 50, limit: 80, status: [{ text: "Charging", strong: false }] })
            verify(slot.item === first)
            compare(first.car.battery, 50)
        }

        function status(car, parts) {
            car.car = ({ battery: 72, limit: 80, status: parts })
            return find(car, "status")
        }

        function test_car_status_lines() {
            const named = createTemporaryObject(carC, root, { car: { battery: 72, limit: 80, status: [], label: "Ioniq 5" } })
            compare(findChild(named, "label").text, "Ioniq 5")
            compare(findChild(createTemporaryObject(carC, root), "label").text, "EV")
            const car = createTemporaryObject(carC, root)
            compare(texts(car)[0], "EV")
            const cases = [
                [[], ""],
                [["Locked"], "Locked"],
                [["Locked", "plugged in"], "Locked, plugged in"],
                [["Locked", "charging"], "Locked, charging"],
                [["Locked", "charged"], "Locked, charged"],
                [["Unlocked"], "Unlocked"],
                [["Unlocked", "plugged in"], "Unlocked, plugged in"],
                [["Plugged in"], "Plugged in"],
                [["Charged"], "Charged"],
            ]
            for (const [parts, want] of cases) {
                const t = status(car, parts.map(x => ({ text: x, strong: x === "Unlocked" })))
                compare(t.text.replace(/<[^>]*>/g, ""), want)
            }
        }

        function test_car_unlocked_is_bold_ink_rest_grey() {
            const car = createTemporaryObject(carC, root)
            const t = status(car, [{ text: "Unlocked", strong: true }, { text: "charging", strong: false }])
            compare(t.textFormat, Text.StyledText)
            compare(t.color, Theme.grey)
            verify(t.text.indexOf("<b>Unlocked</b>") >= 0)
            verify(t.text.indexOf("" + Theme.ink) >= 0)
            verify(t.text.indexOf("<b>charging") < 0)
            verify(t.text.endsWith(", charging"))
            compare(status(car, [{ text: "Locked", strong: false }]).text.indexOf("<b>"), -1)
        }

        function test_car_status_text_is_escaped() {
            const car = createTemporaryObject(carC, root)
            const t = status(car, [{ text: "a<b>&c", strong: false }])
            compare(t.text, "a&lt;b&gt;&amp;c")
        }

        function test_car_unlocked_plugged_in_fits_the_card() {
            const car = createTemporaryObject(carC, root)
            const t = status(car, [{ text: "Unlocked", strong: true }, { text: "plugged in", strong: false }])
            verify(t.implicitWidth <= car.width, t.implicitWidth + " > " + car.width)
        }

        function test_home_rows() {
            const home = createTemporaryObject(homeC, root)
            const rows = [{icon: "printer", text: "Print done 3:50", strong: true},
                          {icon: "bolt", text: "Last hour 2 kW", strong: true},
                          {icon: "garage", text: "Garage open since 3:10", strong: true},
                          {icon: "check", text: "Everything locked", strong: false}]
            home.status = ({ label: "Home", rows: rows })
            compare(home.rows.map(r => r.text), ["Print done 3:50", "Last hour 2 kW", "+2 more"])
            home.status = ({ label: "Home", rows: rows.slice(0, 3) })
            compare(home.rows.map(r => r.text), ["Print done 3:50", "Last hour 2 kW", "Garage open since 3:10"])
            compare(texts(home).slice(0, 1), ["Home"])
            home.status = ({ rows: [] })
            compare(texts(home), ["Home"])
        }

        function test_deg_null() {
            compare(Fmt.deg(null), "—")
            compare(Fmt.deg(undefined), "—")
            compare(Fmt.deg(66.4), "66°")
        }

        function test_home_label_aligned_with_other_cards() {
            const home = createTemporaryObject(homeC, root)
            const label = findChild(home, "label")
            verify(label)
            for (const n of [1, 2, 3, 5]) {
                const rows = []
                for (let i = 0; i < n; i++)
                    rows.push({ icon: "check", text: "row " + i, strong: false })
                home.status = ({ label: "Home", rows: rows })
                compare(label.boxTop, 0, n + " rows")
            }
        }

        function test_forecast_stays_in_its_column() {
            // with the data from the start, as the app has it: the widths are measured
            // while the weather is built, before its font metrics have their font
            const dash = createTemporaryObject(dashC, root, { d: ({ cards: [], weather: {
                condition: "rainy", temperature: 52, high: 54, low: 41, daily: [
                    { day: "Fri", condition: "rainy", high: 50, low: 39 },
                    { day: "Sat", condition: "cloudy", high: 47, low: 36 },
                    { day: "Sun", condition: "partlycloudy", high: 49, low: 38 }] } }) })
            const wx = find(dash, "weather")
            const temps = []
            for (const row of wx.children) for (const c of row.children) if (c.objectName === "temps") temps.push(c)
            compare(temps.length, 3)
            for (const t of temps) {
                verify(t.x + t.implicitWidth <= wx.width + 0.5, t.text + " ends at " + (t.x + t.implicitWidth) + " of " + wx.width)
                verify(t.implicitWidth <= wx.tempsWidth + 0.5, t.text + " is wider than measured: " + t.implicitWidth + " > " + wx.tempsWidth)
            }
        }

        function test_lists_stay_put_whatever_the_summary() {
            const dash = createTemporaryObject(dashC, root)
            const todo = find(dash, "todo"), events = find(dash, "events")
            for (const s of ["", "A slow, wet Thanksgiving.", "word ".repeat(80)]) {
                dash.d = ({ summary: s, cards: [] })
                compare(events.y, 502);                 // 269 + 3 x 59 + 56
                compare(todo.y, events.y)
                compare(events.y + events.height, 1070); compare(todo.y + todo.height, 1070)
                verify(find(dash, "summary").lineCount <= 3)
            }
        }

        function test_summary_and_art_start_together() {
            const dash = createTemporaryObject(dashC, root)
            compare(dash.summaryTop, 269)            // 37 + 157 + 75
            fuzzyCompare(find(dash, "art").y, dash.summaryTop, 0.01)
            compare(find(dash, "art").y + find(dash, "art").height, 1070)
            compare(find(dash, "summary").width, 1173)   // 2 x 549 + 75
        }

        function test_home_detail_right_and_more_row_left() {
            const home = createTemporaryObject(homeC, root)
            home.status = ({ label: "Home", rows: [
                { icon: "printer", text: "Printing", detail: "3:50", strong: false },
                { icon: "bolt", text: "Last hour 2 kW", strong: false },
                { icon: "garage", text: "a", strong: true },
                { icon: "plant", text: "b", strong: true }] })
            const row0 = find(home, "row0")
            const text0 = findChild(row0, "text"), detail0 = findChild(row0, "detail")
            compare(detail0.text, "3:50")
            compare(detail0.x + detail0.width, home.width)              // the time at the right edge
            verify(text0.x + text0.width <= detail0.x - Theme.px(9) + 0.5)
            verify(!findChild(find(home, "row1"), "detail").visible)    // no detail: none shown
            const more = findChild(find(home, "row2"), "text")
            compare(more.text, "+2 more")
            compare(more.x, 0)                                           // text only, at the left edge
        }

        function test_home_print_row_with_am_pm_fits() {
            const home = createTemporaryObject(homeC, root)
            compare(home.width, Theme.cardWidth)
            home.status = ({ label: "Home", rows: [
                { icon: "printer", text: "Printing", detail: "12:50\u202fpm", strong: false }] })
            const row0 = find(home, "row0")
            const text0 = findChild(row0, "text"), detail0 = findChild(row0, "detail")
            compare(detail0.text, "12:50\u202fpm")
            compare(text0.x, Theme.px(18 + 6))                          // icon x 0, 6 design px gap
            verify(!text0.truncated, "Printing is not elided")
            verify(text0.x + text0.contentWidth <= detail0.x - Theme.px(9) + 0.5)
        }

        function test_home_rows_hang_from_the_label() {
            const home = createTemporaryObject(homeC, root)
            home.status = ({ label: "Home", rows: [{ icon: "garage", text: "Garage open since 3:10", strong: true }] })
            compare(find(home, "row0").y, home.firstRowTop)
            home.status = ({ label: "Home", rows: [{ icon: "garage", text: "a", strong: true },
                                                   { icon: "printer", text: "b", strong: true },
                                                   { icon: "bolt", text: "c", strong: true }] })
            compare(find(home, "row0").y, home.firstRowTop)
            compare(find(home, "row2").y, home.lastRowTop)
        }

        function test_home_hides_ev_row_with_car_card() {
            const home = createTemporaryObject(homeC, root)
            home.status = ({ label: "Home", rows: [{icon: "bolt", text: "EV 72%", strong: true, hideWith: "car"},
                                                  {icon: "check", text: "Locked", strong: false}] })
            home.shownCardTypes = ["climate", "actions", "car", "status"]
            compare(home.rows.map(r => r.text), ["Locked"])
            home.shownCardTypes = ["status"]
            compare(home.rows.map(r => r.text), ["EV 72%", "Locked"])
        }

        function test_home_more_counts_shown_rows() {
            const home = createTemporaryObject(homeC, root)
            home.status = ({ label: "Home", rows: [{icon: "bolt", text: "EV", strong: true, hideWith: "car"},
                                                  {icon: "a", text: "A"}, {icon: "b", text: "B"}, {icon: "c", text: "C"}] })
            compare(home.rows.map(r => r.text), ["EV", "A", "+2 more"])
            home.shownCardTypes = ["car"]
            compare(home.rows.map(r => r.text), ["A", "B", "C"])
        }
    }
}
