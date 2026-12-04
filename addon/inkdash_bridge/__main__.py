import argparse
import asyncio
import json
import logging
import os
import signal
import sys
from datetime import UTC, datetime
from pathlib import Path

import aiohttp
from aiohttp import web

from .actions import Actions
from .art import ArtStore, http_fetcher, load_catalog, load_schedule
from .bridge import Bridge
from .covers import CoverStore
from .tablet import TabletSensors
from .build import Memo, build_contract, load_fixture
from .cooking import Cooking
from .fmt import error_text
from .hints import entity_hints
from .ha import HAClient, HAError, fetch_states, ws_url
from .kitchen_timers import KitchenTimers
from .model import EntityState
from .options import OptionsError, load_options
from .photos import RecipePhotos
from .server import make_app
from .summary import SummaryRunner, facts, public_facts
from .textfit import TextFit
from .sources.calendar import calendar_ids
from .todoist import Todoist

ONCE_TIMEOUT_S = 60
DEV_OPTIONS = Path(__file__).resolve().parent.parent / "dev" / "options.json"
DEV_DATA = Path(__file__).resolve().parent.parent / "dev" / "data"
SUPERVISOR_URL = "ws://supervisor/core/websocket"
SUPERVISOR_HTTP_URL = "http://supervisor/core"
SUPERVISOR_OPTIONS = Path("/data/options.json")
SUPERVISOR_DATA = Path("/data")

log = logging.getLogger(__name__)

INVENTORY_DOMAINS = [
    "calendar", "weather", "climate", "light", "sensor",
    "binary_sensor", "number", "cover", "ai_task", "vacuum",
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


STARTUP_BACKOFF = (1.0, 60.0)


async def _fetch_states_retrying(ha_url: str, token: str) -> list[dict]:
    """Home Assistant may still be starting: retry with the client's backoff, unless the token is bad."""
    delay = STARTUP_BACKOFF[0]
    while True:
        try:
            return await fetch_states(ws_url(ha_url), token)
        except HAError as e:
            if str(e) == "auth_invalid":
                raise
            failure = error_text(e)
        except (OSError, TimeoutError, aiohttp.ClientError) as e:
            failure = error_text(e)
        log.warning("Home Assistant is not ready (%s); retrying in %gs", failure, delay)
        await asyncio.sleep(delay)
        delay = min(delay * 2, STARTUP_BACKOFF[1])


def tts_entity(states: list[dict]) -> str | None:
    """The text-to-speech entity timers are announced with: Piper's if there is one, else the first."""
    ids = sorted(s["entity_id"] for s in states if s["entity_id"].startswith("tts."))
    return "tts.piper" if "tts.piper" in ids else next(iter(ids), None)


async def _live_bridge(opts, ha_url: str, token: str, data_dir: Path | None = None,
                       covers: CoverStore | None = None, cooking_dir: Path | None = None,
                       photos: RecipePhotos | None = None) -> tuple[Bridge, Todoist | None, HAClient]:
    """With `cooking_dir`, the bridge also keeps the cooking view and the kitchen timers there."""
    states = await _fetch_states_retrying(ha_url, token)
    for line in entity_hints(opts, states):
        log.warning("%s", line)
    ids = calendar_ids({s["entity_id"]: EntityState.from_ha(s) for s in states}, opts.calendars_exclude)
    timer_lists = sorted(s["entity_id"] for s in states if s["entity_id"].startswith("timer_list."))
    players = sorted(s["entity_id"] for s in states
                     if s["entity_id"].startswith("media_player.") and s["entity_id"] not in opts.media_exclude)
    todoist = Todoist(opts.todoist_token, opts.todoist_filter) if opts.todoist_token else None
    ha = HAClient(ha_url, token)
    summary = None
    if data_dir is not None:
        # The runner learns the time zone from the bridge once Home Assistant reports it.
        summary = SummaryRunner(ha, opts.summary, TextFit(), data_dir / "summary-log.jsonl")

    def clock() -> datetime:
        return datetime.now(UTC)

    tts = tts_entity(states)
    if opts.timer_speaker and tts is None:
        log.warning("timer_speaker is set but Home Assistant has no tts.* entity; "
                    "kitchen timers won't be announced (add a text-to-speech integration such as Piper)")
    cooking = kitchen = None
    if cooking_dir is not None:
        cooking = Cooking(cooking_dir / "cooking.json", clock)
        # The timers call back into the bridge, made just below.
        kitchen = KitchenTimers(cooking_dir / "kitchen-timers.json", clock,
                                lambda text: bridge.announce(text), lambda: bridge.rebuild())
    bridge = Bridge(opts, ha, todoist, calendar_ids=ids, timer_lists=timer_lists,
                    media_players=players, summary=summary, covers=covers, clock=clock,
                    cooking=cooking, kitchen=kitchen, photos=photos, tts_entity=tts,
                    memo_path=data_dir / "home-memo.json" if data_dir is not None else None)
    return bridge, todoist, ha


async def _once_live(opts, ha_url: str, token: str, facts: bool = False) -> dict:
    """The first contract from live data, or with `facts` the summary model's facts."""
    bridge, todoist, _ = await _live_bridge(opts, ha_url, token)
    first: asyncio.Future = asyncio.get_running_loop().create_future()
    bridge.subscribe(lambda c: first.done() or first.set_result(c))
    run = asyncio.create_task(bridge.run())
    try:
        async with asyncio.timeout(ONCE_TIMEOUT_S):
            done, _ = await asyncio.wait({run, first}, return_when=asyncio.FIRST_COMPLETED)
            if first not in done:
                run.result()  # the bridge stopped first: raises why
            return bridge.summary_facts() if facts else first.result()
    finally:
        run.cancel()
        await asyncio.gather(run, return_exceptions=True)
        if todoist:
            await todoist.aclose()


class _FixtureBridge:
    """Stands in for a Bridge with one fixed contract, for serve --fixture."""

    def __init__(self, contract: dict):
        self.contract = contract

    def subscribe(self, callback):
        return lambda: None


async def _serve(opts, port: int, bridge, todoist: Todoist | None = None, run_bridge: bool = False,
                 actions: Actions | None = None, data_dir: Path | None = None,
                 covers: CoverStore | None = None, photos: RecipePhotos | None = None,
                 tablet: TabletSensors | None = None) -> None:
    stop = asyncio.Event()
    run = None
    stopper = asyncio.create_task(stop.wait())
    runner = None
    # The artwork: downloaded from the museums as the display asks for it (and its
    # neighbours ahead of time), rendered and cached under data_dir/art.
    art_session = aiohttp.ClientSession()
    art = ArtStore(load_catalog(), (data_dir or DEV_DATA) / "art", http_fetcher(art_session),
                   schedule=load_schedule())
    await asyncio.to_thread(art.trim)          # a cache from before a lower limit
    try:
        loop = asyncio.get_running_loop()
        for sig in (signal.SIGINT, signal.SIGTERM):
            loop.add_signal_handler(sig, stop.set)
        runner = web.AppRunner(make_app(bridge, opts, actions=actions, art=art, covers=covers, photos=photos,
                                         tablet=tablet),
                               access_log=None)
        run = asyncio.create_task(bridge.run()) if run_bridge else None
        await runner.setup()
        await web.TCPSite(runner, "0.0.0.0", port).start()
        print(f"inkdash: serving on 0.0.0.0:{port}", flush=True)
        done, _ = await asyncio.wait({stopper, *([run] if run else [])}, return_when=asyncio.FIRST_COMPLETED)
        if run in done:
            run.result()  # the bridge stopped on its own: raises why
    finally:
        if runner:
            await runner.cleanup()                 # no requests from here on, then the stores
        await art.aclose()
        if covers:
            await covers.aclose()
        if photos:
            await photos.aclose()
        await art_session.close()
        stopper.cancel()
        if run:
            run.cancel()
            await asyncio.gather(run, return_exceptions=True)
        if tablet:
            # Last: the sockets (runner) and the HA client (run) can no longer call into it.
            await tablet.aclose()
        if todoist:
            await todoist.aclose()


async def _serve_live(opts, ha_url: str, token: str, port: int, data_dir: Path | None = None) -> None:
    # Cover pictures come over HTTP: the websocket URL's base, or the Supervisor's proxy.
    data = data_dir or DEV_DATA
    http_base = SUPERVISOR_HTTP_URL if ha_url == SUPERVISOR_URL else ha_url
    covers = CoverStore(data / "covers", http_base, token)
    tablet = TabletSensors.over_http(http_base, token)
    # Recipe photos come from Mealie's own web server (no photos without its address).
    photos = RecipePhotos(data / "recipe-photos", opts.mealie_url)
    bridge, todoist, ha = await _live_bridge(opts, ha_url, token, data_dir, covers,
                                             cooking_dir=data, photos=photos)
    ha.add_connected_listener(tablet.republish)
    await _serve(opts, port, bridge, todoist, run_bridge=True,
                 actions=Actions(opts, ha, bridge, todoist), data_dir=data_dir, covers=covers,
                 photos=photos, tablet=tablet)


def configure_logging() -> None:
    logging.basicConfig(level=logging.INFO, format="%(asctime)s %(levelname)s %(name)s: %(message)s")
    for name in ("aiohttp.access", "aiohttp.server"):
        logging.getLogger(name).setLevel(logging.WARNING)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="inkdash_bridge")
    sub = parser.add_subparsers(dest="command", required=True)
    inv = sub.add_parser("inventory", help="list candidate Home Assistant entities by domain")
    inv.add_argument("--ha-url", required=True, help="e.g. http://homeassistant.local:8123")
    once = sub.add_parser("once", help="print the contract once and exit")
    once.add_argument("--options", type=Path, help="options JSON (default: the fixture's options.json, or addon/dev/options.json with --ha-url)")
    once.add_argument("--facts", action="store_true", help="print the facts the summary model would get, not the contract")
    source = once.add_mutually_exclusive_group(required=True)
    source.add_argument("--ha-url", help="read live from Home Assistant; token from HA_TOKEN")
    source.add_argument("--fixture", type=Path, help="build from a fixture directory, no network")
    serve = sub.add_parser("serve", help="serve /dashboard.json behind the dashboard token")
    serve.add_argument("--options", type=Path, help="options JSON (as for once)")
    serve_source = serve.add_mutually_exclusive_group()
    serve_source.add_argument("--ha-url", help="read live from Home Assistant; token from HA_TOKEN "
                              "(omit inside the add-on: SUPERVISOR_TOKEN is used)")
    serve_source.add_argument("--fixture", type=Path, help="serve one contract built from a fixture directory")
    serve.add_argument("--data-dir", type=Path, help="where the bridge keeps its files (default: /data in the add-on, else addon/dev/data)")
    serve.add_argument("--port", type=int, help="listen port (default: the options' port, 8765)")
    args = parser.parse_args(argv)
    configure_logging()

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
                if args.facts:
                    contract = public_facts(facts(contract, inputs, opts, now))
            else:
                token = os.environ.get("HA_TOKEN")
                if not token:
                    print("error: set the HA_TOKEN environment variable to a long-lived access token",
                          file=sys.stderr)
                    return 2
                options_path = args.options or DEV_OPTIONS
                contract = asyncio.run(_once_live(load_options(options_path), args.ha_url, token, facts=args.facts))
        except OptionsError as e:
            print(f"error: {e}", file=sys.stderr)
            return 2
        except (HAError, OSError, TimeoutError) as e:
            print(f"error: {e or type(e).__name__}", file=sys.stderr)
            return 1
        print(_dump(contract))
    elif args.command == "serve":
        try:
            if args.fixture:
                inputs, opts, now = load_fixture(args.fixture)
                if args.options:
                    opts = load_options(args.options)
                bridge = _FixtureBridge(build_contract(inputs, opts, now, Memo()))
                asyncio.run(_serve(opts, args.port or opts.port, bridge))
            else:
                supervisor_token = os.environ.get("SUPERVISOR_TOKEN")
                if args.ha_url:
                    token = os.environ.get("HA_TOKEN")
                    if not token:
                        print("error: set the HA_TOKEN environment variable to a long-lived access token",
                              file=sys.stderr)
                        return 2
                    ha_url, options_path, data_dir = args.ha_url, DEV_OPTIONS, DEV_DATA
                elif supervisor_token:
                    token, ha_url = supervisor_token, SUPERVISOR_URL
                    options_path, data_dir = SUPERVISOR_OPTIONS, SUPERVISOR_DATA
                else:
                    print("error: give --ha-url or --fixture (inside the add-on SUPERVISOR_TOKEN is set)",
                          file=sys.stderr)
                    return 2
                opts = load_options(args.options or options_path)
                asyncio.run(_serve_live(opts, ha_url, token, args.port or opts.port,
                                        args.data_dir or data_dir))
        except OptionsError as e:
            print(f"error: {e}", file=sys.stderr)
            return 2
        except (HAError, OSError, TimeoutError) as e:
            print(f"error: {e or type(e).__name__}", file=sys.stderr)
            return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
