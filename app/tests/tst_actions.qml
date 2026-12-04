import QtQuick
import QtTest
import inkdash

Item {
    id: root
    width: 1872; height: 1404

    Component {
        id: fakeC
        QtObject {
            property bool live: true
            property var sent: []
            property int nextId: 1
            property bool refuse: false
            signal actionResult(int id, bool ok, string error)
            function send(a) {
                if (refuse) return -1;
                const id = nextId++;
                sent = sent.concat([{ id: id, a: a }]);
                return id;
            }
        }
    }
    Component {
        id: heatC
        HeatCard {
            debounceMs: 50; confirmTimeoutMs: 300
            climate: ({ entity: "climate.hallway", mode: "heat", action: "heating", current: 66, heatTo: 68, coolTo: 76 })
        }
    }
    Component {
        id: lightsC
        ActionsCard {
            confirmTimeoutMs: 300
            buttons: [{ kind: "light", entity: "light.porch", name: "Porch", on: false }, { kind: "light", entity: "light.den", name: "Den", on: true }]
        }
    }
    Component {
        id: vacuumC
        ActionsCard {
            confirmTimeoutMs: 300
            buttons: [{ kind: "light", entity: "light.porch", name: "Porch", on: false }, { kind: "vacuum", entity: "vacuum.ron", name: "Ron", on: false }]
        }
    }
    Component {
        id: cookC
        ActionsCard {
            confirmTimeoutMs: 300
            buttons: [{ kind: "light", entity: "light.porch", name: "Porch", on: false }, { kind: "cook", name: "Cook" }]
        }
    }
    Component {
        id: todayC
        TodoList {
            width: 232; height: 247
            leaveMs: 50; confirmTimeoutMs: 300
            tasks: [{ id: "a", title: "x", done: false }, { id: "b", title: "y", done: false }]
        }
    }
    Component {
        id: dashC
        Dashboard {
            failureMs: 200
            d: ({ cards: [{ type: "climate", entity: "climate.hallway", mode: "heat", action: "idle", current: 66, heatTo: 68, coolTo: 76 },
                          { type: "status", label: "Home", rows: [] }] })
            now: new Date(2026, 10, 26, 14, 47); art: undefined; artBase: ""
        }
    }
    Component { id: probeC; TextMetrics { text: "Cook failed"; font.family: Theme.sans; font.pixelSize: Theme.text[1]; font.weight: Font.Bold } }
    SignalSpy { id: failedSpy; signalName: "failed" }
    Component { id: spyC; SignalSpy {} }

    function find(it, name) {
        if (it.objectName === name) return it;
        for (const c of it.children) {
            const f = find(c, name);
            if (f) return f;
        }
        return null;
    }
    function texts(r) {
        const out = [];
        (function walk(it) {
            if (it.text !== undefined && it.visible && it.text !== "") out.push(it.text);
            for (const c of it.children) walk(c);
        })(r);
        return out;
    }

    TestCase {
        name: "Actions"
        when: windowShown

        function test_setpoint_debounced_single_send() {
            const fake = createTemporaryObject(fakeC, root);
            const card = createTemporaryObject(heatC, root, { actions: fake });
            card.step(1); card.step(1); card.step(1);
            compare(fake.sent.length, 0);
            tryVerify(() => fake.sent.length === 1, 1000);
            wait(120);
            compare(fake.sent.length, 1);
            compare(fake.sent[0].a, { action: "climate.set", entity: "climate.hallway", target: "heat", value: 71 });
            compare(card.target, 71);
        }

        function test_setpoint_confirmed_clears_pending() {
            const fake = createTemporaryObject(fakeC, root);
            const card = createTemporaryObject(heatC, root, { actions: fake, confirmTimeoutMs: 5000 });
            failedSpy.target = card; failedSpy.clear();
            card.step(1);
            tryVerify(() => fake.sent.length === 1, 1000);
            card.climate = { entity: "climate.hallway", mode: "heat", action: "heating", current: 66, heatTo: 69, coolTo: 76 };
            compare(card.target, 69);
            fake.actionResult(fake.sent[0].id, false, "x");   // late: pending is gone
            compare(card.target, 69);
            compare(failedSpy.count, 0);
        }

        function test_setpoint_tap_during_debounce_survives_confirming_push() {
            const fake = createTemporaryObject(fakeC, root);
            const card = createTemporaryObject(heatC, root, { actions: fake, debounceMs: 200, confirmTimeoutMs: 5000 });
            card.step(1);
            tryVerify(() => fake.sent.length === 1, 1000);
            compare(fake.sent[0].a.value, 69);
            card.step(1);
            compare(card.target, 70);
            card.climate = { entity: "climate.hallway", mode: "heat", action: "heating", current: 66, heatTo: 69, coolTo: 76 };
            compare(card.target, 70);
            tryVerify(() => fake.sent.length === 2, 1000);
            wait(300);
            compare(fake.sent.length, 2);
            compare(fake.sent[1].a.value, 70);
        }

        function test_setpoint_push_during_debounce_keeps_taps() {
            const fake = createTemporaryObject(fakeC, root);
            const card = createTemporaryObject(heatC, root, { actions: fake, debounceMs: 200 });
            card.step(1);
            card.climate = { entity: "climate.hallway", mode: "heat", action: "heating", current: 66, heatTo: 60, coolTo: 76 };
            compare(card.target, 69);
            tryVerify(() => fake.sent.length === 1, 1000);
            compare(fake.sent[0].a.value, 69);
        }

        function test_setpoint_other_change_while_pending_wins() {
            const fake = createTemporaryObject(fakeC, root);
            const card = createTemporaryObject(heatC, root, { actions: fake, confirmTimeoutMs: 5000 });
            card.step(1);
            tryVerify(() => fake.sent.length === 1, 1000);
            card.climate = { entity: "climate.hallway", mode: "heat", action: "heating", current: 66, heatTo: 72, coolTo: 76 };
            compare(card.target, 72);
            wait(150);
            compare(fake.sent.length, 1);
            // pending was cleared: a failure now is not ours
            failedSpy.target = card; failedSpy.clear();
            fake.actionResult(fake.sent[0].id, false, "x");
            compare(failedSpy.count, 0);
            compare(card.target, 72);
        }

        function test_setpoint_unrelated_push_while_pending_keeps_target() {
            const fake = createTemporaryObject(fakeC, root);
            const card = createTemporaryObject(heatC, root, { actions: fake, confirmTimeoutMs: 5000 });
            card.step(1);
            tryVerify(() => fake.sent.length === 1, 1000);
            card.climate = { entity: "climate.hallway", mode: "heat", action: "heating", current: 67, heatTo: 68, coolTo: 76 };
            compare(card.target, 69);
        }

        function test_heatcool_side_change_rederives_target() {
            const fake = createTemporaryObject(fakeC, root);
            const card = createTemporaryObject(heatC, root, { actions: fake });
            card.climate = { entity: "climate.hallway", mode: "heat_cool", action: "idle", current: 70, heatTo: 68, coolTo: 76 };
            compare(card.target, 68);
            card.climate = { entity: "climate.hallway", mode: "heat_cool", action: "cooling", current: 77, heatTo: 68, coolTo: 75 };
            compare(card.target, 75);
            verify(texts(card).indexOf("Cool") >= 0);
            card.climate = { entity: "climate.hallway", mode: "heat_cool", action: "idle", current: 74, heatTo: 68, coolTo: 75 };
            compare(card.target, 68);
            verify(texts(card).indexOf("Heat") >= 0);
            card.step(1);
            tryVerify(() => fake.sent.length === 1, 1000);
            compare(fake.sent[0].a.target, "heat");
            compare(fake.sent[0].a.value, 69);
        }

        function test_heatcool_side_locked_while_editing() {
            const fake = createTemporaryObject(fakeC, root);
            const card = createTemporaryObject(heatC, root, { actions: fake, debounceMs: 200, confirmTimeoutMs: 5000 });
            card.climate = { entity: "climate.hallway", mode: "heat_cool", action: "idle", current: 70, heatTo: 68, coolTo: 76 };
            card.step(1);
            compare(card.target, 69);
            card.climate = { entity: "climate.hallway", mode: "heat_cool", action: "cooling", current: 77, heatTo: 68, coolTo: 76 };
            compare(card.target, 69);
            verify(texts(card).indexOf("Heat") >= 0);
            verify(texts(card).indexOf("Cool") < 0);
            card.step(1);
            compare(card.target, 70);
            tryVerify(() => fake.sent.length === 1, 1000);
            compare(fake.sent[0].a.target, "heat");
            compare(fake.sent[0].a.value, 70);
            // confirmed: the lock is released and the card follows the system's side
            card.climate = { entity: "climate.hallway", mode: "heat_cool", action: "cooling", current: 77, heatTo: 70, coolTo: 76 };
            compare(card.target, 76);
            verify(texts(card).indexOf("Cool") >= 0);
        }

        function test_heatcool_caps_keep_two_degrees_and_limits() {
            const card = createTemporaryObject(heatC, root, {});
            card.climate = { entity: "climate.hallway", mode: "heat_cool", action: "idle", current: 70, heatTo: 79, coolTo: 90 };
            card.step(5);
            compare(card.target, 80);
            card.climate = { entity: "climate.hallway", mode: "heat_cool", action: "cooling", current: 70, heatTo: 50, coolTo: 62 };
            compare(card.target, 62);
            card.step(-5);
            compare(card.target, 60);
        }

        function test_setpoint_clamped_step_does_not_send() {
            const fake = createTemporaryObject(fakeC, root);
            const card = createTemporaryObject(heatC, root, { actions: fake, debounceMs: 50 });
            card.climate = { entity: "climate.hallway", mode: "heat", action: "heating", current: 66, heatTo: 80, coolTo: 90 };
            compare(card.target, 80);
            card.step(1);
            wait(300);
            compare(fake.sent.length, 0);
        }

        function test_setpoint_failure_reverts_and_reports() {
            const fake = createTemporaryObject(fakeC, root);
            const card = createTemporaryObject(heatC, root, { actions: fake });
            failedSpy.target = card; failedSpy.clear();
            card.step(1); card.step(1);
            tryVerify(() => fake.sent.length === 1, 1000);
            fake.actionResult(99, false, "x");          // someone else's id
            compare(card.target, 70);
            fake.actionResult(fake.sent[0].id, false, "boom");
            compare(card.target, 68);
            compare(failedSpy.count, 1);
            compare(failedSpy.signalArguments[0][0], "Couldn't reach the thermostat");
        }

        function test_setpoint_timeout_reverts() {
            const fake = createTemporaryObject(fakeC, root);
            const card = createTemporaryObject(heatC, root, { actions: fake });
            failedSpy.target = card; failedSpy.clear();
            card.step(1);
            tryVerify(() => fake.sent.length === 1, 1000);
            compare(card.target, 69);
            tryCompare(card, "target", 68, 1000);
            compare(failedSpy.count, 0);
        }

        function test_setpoint_send_refused_fails_at_once() {
            const fake = createTemporaryObject(fakeC, root, { refuse: true });
            const card = createTemporaryObject(heatC, root, { actions: fake });
            failedSpy.target = card; failedSpy.clear();
            card.step(1);
            tryCompare(failedSpy, "count", 1, 1000);
            compare(card.target, 68);
        }

        function test_vacuum_starts_and_goes_home() {
            const fake = createTemporaryObject(fakeC, root);
            const card = createTemporaryObject(vacuumC, root, { actions: fake, confirmTimeoutMs: 5000 });
            failedSpy.target = card; failedSpy.clear();
            const icons = [];
            (function walk(x) { if (x.iconName !== undefined) icons.push(x.iconName); for (const c of x.children) walk(c); })(card);
            compare(icons, ["bulb", "vacuum"]);
            card.toggle(1);
            compare(fake.sent[0].a, { action: "vacuum.set", entity: "vacuum.ron", on: true });
            compare(card.on[1], true);
            // Cleaning, says the data: solid, and the next tap sends it home.
            card.buttons = [{ kind: "light", entity: "light.porch", name: "Porch", on: false }, { kind: "vacuum", entity: "vacuum.ron", name: "Ron", on: true }];
            compare(card.on[1], true);
            card.toggle(1);
            compare(fake.sent[1].a, { action: "vacuum.set", entity: "vacuum.ron", on: false });
            compare(card.on[1], false);
            fake.actionResult(fake.sent[1].id, false, "no");
            compare(card.on[1], true);
            compare(failedSpy.signalArguments[0][0], "Couldn't reach Ron");
        }

        function test_light_send_and_revert() {
            const fake = createTemporaryObject(fakeC, root);
            const card = createTemporaryObject(lightsC, root, { actions: fake });
            failedSpy.target = card; failedSpy.clear();
            card.toggle(0);
            compare(fake.sent.length, 1);
            compare(fake.sent[0].a, { action: "light.set", entity: "light.porch", on: true });
            compare(card.on[0], true);
            fake.actionResult(fake.sent[0].id, false, "no");
            compare(card.on[0], false);
            compare(failedSpy.signalArguments[0][0], "Couldn't reach Porch");

            // confirmed by data: stays
            const card2 = createTemporaryObject(lightsC, root, { actions: fake, confirmTimeoutMs: 5000 });
            failedSpy.target = card2; failedSpy.clear();
            card2.toggle(0);
            const sentId = fake.sent[fake.sent.length - 1].id;
            card2.buttons = [{ kind: "light", entity: "light.porch", name: "Porch", on: true }, { kind: "light", entity: "light.den", name: "Den", on: true }];
            fake.actionResult(sentId, false, "x");     // late: pending is gone
            compare(card2.on[0], true);
            compare(failedSpy.count, 0);

            card.toggle(1);
            card.buttons = [{ kind: "light", entity: "light.porch", name: "Porch", on: false }, { kind: "light", entity: "light.den", name: "Den", on: false }];
            wait(450);
            compare(card.on[1], false);
            failedSpy.target = card; failedSpy.clear();
            card.toggle(1);                 // now on locally, never confirmed: silent revert
            compare(card.on[1], true);
            tryVerify(() => card.on[1] === false, 1000);
            compare(failedSpy.count, 0);
        }

        // Cook asks the dashboard (CookingNav sends cooking.picker: tst_cooking).
        function test_actions_card_cook_requests_picker() {
            const fake = createTemporaryObject(fakeC, root);
            const card = createTemporaryObject(cookC, root, { actions: fake });
            const spy = createTemporaryObject(spyC, root, { target: card, signalName: "cookRequested" });
            const circles = [];
            (function walk(x) { if (x.iconName === "cook") circles.push(x); for (const c of x.children) walk(c); })(card);
            compare(circles.length, 1);
            mouseClick(circles[0], circles[0].width / 2, circles[0].height / 2);
            compare(spy.count, 1);
            compare(fake.sent.length, 0);
            compare(card.on[1], false);
        }

        function test_actions_card_lights_unchanged() {
            const fake = createTemporaryObject(fakeC, root);
            const card = createTemporaryObject(cookC, root, { actions: fake });
            card.toggle(0);
            compare(fake.sent[0].a, { action: "light.set", entity: "light.porch", on: true });
            compare(card.on, [true, false]);
            card.toggle(1);                    // the cook button is not a light
            compare(fake.sent.length, 1);
            compare(card.on, [true, false]);
        }

        function test_cook_failed_fits_the_home_row() {
            const t = createTemporaryObject(probeC, root);
            // Home card row text: 337 px card, 26 px icon, bold
            verify(t.advanceWidth <= 337 - Theme.px(26), "width " + t.advanceWidth);
        }

        function test_todo_sent_after_leave_and_not_if_unticked() {
            const fake = createTemporaryObject(fakeC, root);
            const list = createTemporaryObject(todayC, root, { actions: fake });
            list.toggle("a");
            list.toggle("a");
            list.toggle("b");
            tryVerify(() => fake.sent.length === 1, 1000);
            compare(fake.sent[0].a, { action: "todo.complete", task: "b" });
            // leaving the list confirms: no revert after the timeout
            list.confirmTimeoutMs = 5000;
            list.tasks = [{ id: "a", title: "x", done: false }];
            failedSpy.target = list; failedSpy.clear();
            fake.actionResult(fake.sent[0].id, false, "x");   // late: pending is gone
            compare(failedSpy.count, 0);
            tryVerify(() => list.gone["b"] === undefined, 1000);   // cleaned up with the task
            compare(list.rows.filter(r => r.kind === "task").length, 1);
        }

        function test_todo_failure_unhides() {
            const fake = createTemporaryObject(fakeC, root);
            const list = createTemporaryObject(todayC, root, { actions: fake });
            failedSpy.target = list; failedSpy.clear();
            list.toggle("a");
            tryVerify(() => fake.sent.length === 1, 1000);
            compare(list.rows.filter(r => r.kind === "task").length, 1);
            fake.actionResult(fake.sent[0].id, false, "no");
            compare(list.rows.filter(r => r.kind === "task").length, 2);
            compare(!!list.ticked["a"], false);
            compare(failedSpy.signalArguments[0][0], "Couldn't reach Todoist");
        }

        function test_todo_timeout_unhides() {
            const fake = createTemporaryObject(fakeC, root);
            const list = createTemporaryObject(todayC, root, { actions: fake });
            failedSpy.target = list; failedSpy.clear();
            list.toggle("a");
            tryVerify(() => fake.sent.length === 1, 1000);
            tryVerify(() => list.rows.filter(r => r.kind === "task").length === 2, 1000);
            compare(!!list.ticked["a"], false);
            compare(failedSpy.count, 0);
        }

        function test_failure_row_expires() {
            const dash = createTemporaryObject(dashC, root);
            const heat = find(dash, "climate");
            const home = find(dash, "status");
            verify(heat && home);
            heat.failed("Couldn't reach the thermostat");
            heat.failed("Couldn't reach the thermostat");
            compare(texts(home).filter(t => t === "Couldn't reach the thermostat").length, 1);
            tryVerify(() => texts(home).indexOf("Couldn't reach the thermostat") < 0, 1500);
        }

        function test_local_only_when_not_live() {
            const fake = createTemporaryObject(fakeC, root, { live: false });
            const card = createTemporaryObject(heatC, root, { actions: fake });
            const lights = createTemporaryObject(lightsC, root, { actions: fake });
            const list = createTemporaryObject(todayC, root, { actions: fake });
            card.step(1); lights.toggle(0); list.toggle("a");
            wait(450);
            compare(fake.sent.length, 0);
            compare(card.target, 69);
            compare(lights.on[0], true);
            compare(!!list.ticked["a"], true);
        }
    }
}
