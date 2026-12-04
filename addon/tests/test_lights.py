from dataclasses import replace
from datetime import datetime, timezone

from inkdash_bridge.model import EntityState
from inkdash_bridge.options import ActionOpt, LightOpt, parse_options
from inkdash_bridge.sources.lights import actions_card

T = datetime(2026, 11, 26, tzinfo=timezone.utc)


def ent(entity_id: str, state: str, **attrs) -> EntityState:
    return EntityState(entity_id, state, attrs, T, T)


def opts(**kw):
    return replace(parse_options({"dashboard_token": "t", "weather": "weather.x"}), **kw)


def test_actions_card_order_and_cut_to_three():
    states = {"light.kitchen": ent("light.kitchen", "on"), "switch.plug": ent("switch.plug", "off")}
    o = opts(actions=(
        ActionOpt("switch.plug", "Backyard"), ActionOpt("cook", None),
        ActionOpt("light.kitchen", "Kitchen"), ActionOpt("light.extra", "Extra"),
    ))
    assert actions_card(states, o) == {
        "type": "actions", "label": "Actions",
        "buttons": [
            {"kind": "light", "entity": "switch.plug", "name": "Backyard", "on": False},
            {"kind": "cook", "name": "Cook"},
            {"kind": "light", "entity": "light.kitchen", "name": "Kitchen", "on": True},
        ],
    }


def test_cook_button_name_option():
    card = actions_card({}, opts(actions=(ActionOpt("cook", "Recipes"),)))
    assert card["buttons"] == [{"kind": "cook", "name": "Recipes"}]


def test_light_name_falls_back_to_friendly_name_then_object_id():
    states = {"light.den": ent("light.den", "on", friendly_name="Den Lamp")}
    o = opts(actions=(ActionOpt("light.den", None), ActionOpt("light.gone", None)))
    names = [b["name"] for b in actions_card(states, o)["buttons"]]
    assert names == ["Den Lamp", "gone"]


def test_actions_card_from_legacy_lights():
    states = {"light.kitchen": ent("light.kitchen", "on"), "light.porch": ent("light.porch", "off")}
    o = opts(lights=(LightOpt("light.porch", "Porch"), LightOpt("light.kitchen", "Kitchen")))
    assert actions_card(states, o) == {
        "type": "actions", "label": "Lights",
        "buttons": [
            {"kind": "light", "entity": "light.porch", "name": "Porch", "on": False},
            {"kind": "light", "entity": "light.kitchen", "name": "Kitchen", "on": True},
        ],
    }


def test_actions_win_over_legacy_lights():
    o = opts(actions=(ActionOpt("cook", None),), lights=(LightOpt("light.a", "A"),))
    assert actions_card({}, o)["label"] == "Actions"


def test_unavailable_or_missing_light_is_off():
    states = {"light.den": ent("light.den", "unavailable")}
    o = opts(lights=(LightOpt("light.den", "Den"), LightOpt("light.gone", "Gone")))
    assert [b["on"] for b in actions_card(states, o)["buttons"]] == [False, False]


def test_no_actions_no_lights_no_card():
    assert actions_card({}, opts()) is None


def test_vacuum_button_is_on_while_cleaning():
    o = opts(actions=(ActionOpt("vacuum.ron", None), ActionOpt("vacuum.max", "Upstairs")))
    for state, on in (("cleaning", True), ("docked", False), ("returning", False), ("paused", False),
                      ("error", False), ("unavailable", False)):
        states = {"vacuum.ron": ent("vacuum.ron", state, friendly_name="Ron")}
        assert actions_card(states, o)["buttons"] == [
            {"kind": "vacuum", "entity": "vacuum.ron", "name": "Vacuum", "on": on},
            {"kind": "vacuum", "entity": "vacuum.max", "name": "Upstairs", "on": False}]


def test_vacuum_button_option_is_accepted():
    o = parse_options({"dashboard_token": "t", "weather": "weather.x", "actions": [{"button": "vacuum.ron"}]})
    assert o.actions == (ActionOpt("vacuum.ron", None),)
