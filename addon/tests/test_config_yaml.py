from dataclasses import fields
from pathlib import Path

import yaml

from inkdash_bridge.options import Options, parse_options

CONFIG = yaml.safe_load((Path(__file__).parent.parent / "config.yaml").read_text())


def test_config_yaml_metadata():
    assert CONFIG["name"] == "inkdash"
    assert CONFIG["version"] == "0.1.0"
    assert CONFIG["slug"] == "inkdash"
    assert CONFIG["arch"] == ["aarch64", "amd64"]
    assert CONFIG["init"] is False
    assert CONFIG["startup"] == "application"
    assert CONFIG["boot"] == "auto"
    assert CONFIG["homeassistant_api"] is True
    assert CONFIG["ports"] == {"8765/tcp": 8765}
    assert CONFIG["ports_description"]["8765/tcp"]


def test_every_option_has_a_schema_entry():
    assert set(CONFIG["options"]) <= {k.rstrip("?") for k in CONFIG["schema"]}


def test_option_keys_map_to_options_fields():
    names = {f.name for f in fields(Options)}
    assert set(CONFIG["options"]) <= names
    assert "port" not in CONFIG["options"]


def test_config_yaml_options_parse():
    opts = parse_options({**CONFIG["options"], "dashboard_token": "x", "weather": "weather.x"})
    assert opts.car is None and opts.power is None
    assert opts.garage is None and opts.printer is None
    assert opts.lights == () and opts.todoist_token is None
    assert opts.summary.at == ("05:30",)
