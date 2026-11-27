import argparse
import asyncio
import json
import os
import sys
from pathlib import Path

from .bridge import Bridge
from .build import Memo, build_contract, load_fixture
from .ha import HAClient, HAError, fetch_states, ws_url
from .model import EntityState
from .options import OptionsError, load_options
from .sources.calendar import calendar_ids
from .todoist import Todoist

ONCE_TIMEOUT_S = 60
DEV_OPTIONS = Path(__file__).resolve().parent.parent / "dev" / "options.json"

INVENTORY_DOMAINS = [
    "calendar", "weather", "climate", "light", "sensor",
    "binary_sensor", "number", "cover", "ai_task",
]


def format_inventory(states: list[dict]) -> str:
    by_domain: dict[str, list[dict]] = {d: [] for d in INVENTORY_DOMAINS}
    for s in states:
        domain = s["entity_id"].split(".", 1)[0]
        if domain in by_domain:
            by_domain[domain].append(s)
    lines: list[str] = []
    for domain, entities in by_domain.items():
        lines.append(domain)
        for s in sorted(entities, key=lambda s: s["entity_id"]):
            name = (s.get("attributes") or {}).get("friendly_name", "")
            lines.append(f'{s["entity_id"]}  {s["state"]}  "{name}"')
    return "\n".join(lines)


def _dump(contract: dict) -> str:
    return json.dumps(contract, indent=2, ensure_ascii=False)


async def _once_live(opts, ha_url: str, token: str) -> dict:
    states = await fetch_states(ws_url(ha_url), token)
    ids = calendar_ids({s["entity_id"]: EntityState.from_ha(s) for s in states}, opts.calendars_exclude)
    todoist = Todoist(opts.todoist_token, opts.todoist_filter) if opts.todoist_token else None
    bridge = Bridge(opts, HAClient(ha_url, token), todoist, calendar_ids=ids)
    first: asyncio.Future = asyncio.get_running_loop().create_future()
    bridge.subscribe(lambda c: first.done() or first.set_result(c))
    run = asyncio.create_task(bridge.run())
    try:
        async with asyncio.timeout(ONCE_TIMEOUT_S):
            done, _ = await asyncio.wait({run, first}, return_when=asyncio.FIRST_COMPLETED)
            if first not in done:
                run.result()  # the bridge stopped first: raises why
            return first.result()
    finally:
        run.cancel()
        await asyncio.gather(run, return_exceptions=True)
        if todoist:
            await todoist.aclose()


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="inkdash_bridge")
    sub = parser.add_subparsers(dest="command", required=True)
    inv = sub.add_parser("inventory", help="list candidate Home Assistant entities by domain")
    inv.add_argument("--ha-url", required=True, help="e.g. http://homeassistant.local:8123")
    once = sub.add_parser("once", help="print the contract once and exit")
    once.add_argument("--options", type=Path, help="options JSON (default: the fixture's options.json, or addon/dev/options.json with --ha-url)")
    source = once.add_mutually_exclusive_group(required=True)
    source.add_argument("--ha-url", help="read live from Home Assistant; token from HA_TOKEN")
    source.add_argument("--fixture", type=Path, help="build from a fixture directory, no network")
    args = parser.parse_args(argv)

    if args.command == "inventory":
        token = os.environ.get("HA_TOKEN")
        if not token:
            print("error: set the HA_TOKEN environment variable to a long-lived access token", file=sys.stderr)
            return 2
        try:
            states = asyncio.run(fetch_states(args.ha_url, token))
        except (HAError, OSError, TimeoutError) as e:
            print(f"error: {e}", file=sys.stderr)
            return 1
        print(format_inventory(states))
    elif args.command == "once":
        try:
            if args.fixture:
                inputs, opts, now = load_fixture(args.fixture)
                if args.options:
                    opts = load_options(args.options)
                contract = build_contract(inputs, opts, now, Memo())
            else:
                token = os.environ.get("HA_TOKEN")
                if not token:
                    print("error: set the HA_TOKEN environment variable to a long-lived access token",
                          file=sys.stderr)
                    return 2
                options_path = args.options or DEV_OPTIONS
                contract = asyncio.run(_once_live(load_options(options_path), args.ha_url, token))
        except OptionsError as e:
            print(f"error: {e}", file=sys.stderr)
            return 2
        except (HAError, OSError, TimeoutError) as e:
            print(f"error: {e or type(e).__name__}", file=sys.stderr)
            return 1
        print(_dump(contract))
    return 0


if __name__ == "__main__":
    sys.exit(main())
