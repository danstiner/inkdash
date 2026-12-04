from dataclasses import fields
from pathlib import Path

import yaml

from inkdash_bridge.options import Options, parse_options

CONFIG = yaml.safe_load((Path(__file__).parent.parent / "config.yaml").read_text())


def test_config_yaml_metadata():
    assert CONFIG["name"] == "inkdash"
    assert CONFIG["version"] == "0.3.20"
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


def _walk(v):
    yield v
    if isinstance(v, dict):
        for x in v.values():
            yield from _walk(x)
    elif isinstance(v, list):
        for x in v:
            yield from _walk(x)


def test_no_option_default_is_null():
    # Supervisor rejects a null default as a missing option, whatever the schema's "?".
    assert not [v for v in _walk(CONFIG["options"]) if v is None]


def test_options_omitted_by_the_user_still_validate():
    for key, typ in CONFIG["schema"].items():
        if key in CONFIG["options"]:
            continue
        assert key.endswith("?") or isinstance(typ, (list, dict)) or str(typ).endswith("?"), key


def test_dockerfile_runs_serve_with_the_containers_environment():
    # The base image starts the command under s6-overlay, which hides the container's
    # environment from it: without with-contenv, serve never sees SUPERVISOR_TOKEN.
    cmd = [line for line in (Path(__file__).parent.parent / "Dockerfile").read_text().splitlines()
           if line.startswith("CMD")]
    assert cmd == ['CMD ["/usr/bin/with-contenv", "python3", "-m", "inkdash_bridge", "serve"]']
