import argparse
import asyncio
import os
import sys

from .ha import HAError, fetch_states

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


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="inkdash_bridge")
    sub = parser.add_subparsers(dest="command", required=True)
    inv = sub.add_parser("inventory", help="list candidate Home Assistant entities by domain")
    inv.add_argument("--ha-url", required=True, help="e.g. http://homeassistant.local:8123")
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
    return 0


if __name__ == "__main__":
    sys.exit(main())
