import QtQuick
import QtTest
import inkdash

Item {
    width: 800; height: 480

    HeatCard {
        id: heat
        climate: ({ mode: "heat", action: "heating", current: 66, heatTo: 68, coolTo: 76 })
    }
    HeatCard {
        id: dual
        climate: ({ mode: "heat_cool", action: "idle", current: 70, heatTo: 68, coolTo: 70 })
    }
    LightsCard {
        id: lights
        lights: [{name: "A", on: true}, {name: "B", on: false}]
    }
    HomeCard {
        id: calm
        home: ({ power: {value: 0.4, unit: "kW", notifyAbove: 1.5}, garage: "closed",
                 locks: [{name: "Front door", state: "locked"}] })
    }
    HomeCard {
        id: busy
        home: ({ printer: {state: "printing", finishesAt: "15:50"},
                 power: {value: 2, unit: "kW", notifyAbove: 1.5}, garage: "open",
                 locks: [{name: "Back door", state: "unlocked"}] })
    }

    TestCase {
        name: "Cards"
        when: windowShown

        function test_heat() {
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
            heat.climate = ({ mode: "heat", action: "idle", current: 67, heatTo: 66, coolTo: 76 })
            compare(heat.target, 66)
            compare(heat.action, "Idle")
        }

        function test_dualHeatCappedBelowCool() {
            dual.step(1)
            compare(dual.target, 68)
            dual.step(-1)
            compare(dual.target, 67)
            compare(dual.action, "Idle")
        }

        function test_lights() {
            lights.toggle(1)
            compare(lights.on, [true, true])
            lights.toggle(0)
            compare(lights.on, [false, true])
            lights.lights = [{name: "A", on: true}, {name: "B", on: false}]
            compare(lights.on, [true, false])
        }

        function test_homeCalm() {
            compare(calm.rows.map(r => r.text), ["Everything locked"])
        }

        function test_homeBusy() {
            compare(busy.rows.map(r => r.text), ["Garage open", "Back door unlocked", "+2 more"])
        }
    }
}
