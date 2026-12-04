"""Serves the contract as /dashboard.json (and /live), the artwork under /art/, player covers
under /media/ and the open recipe's photo under /recipe/, all behind a bearer token."""

import asyncio
import contextlib
import hmac
import json
import logging
import math
import time
from collections import deque
from collections.abc import Callable

from aiohttp import web

from .art import ArtStore, BackingOff, FetchError, public_catalog
from .build import visible
from .covers import CoverStore
from .options import Options
from .photos import RecipePhotos
from .tablet import TabletSensors

MAX_FAILURES = 5
WINDOW_S = 60.0
LOCKOUT_S = 60.0
MAX_ACTIONS_IN_FLIGHT = 8

log = logging.getLogger(__name__)


def _json(status: int, body: dict) -> web.Response:
    return web.Response(status=status, text=json.dumps(body, ensure_ascii=False),
                        content_type="application/json", charset="utf-8",
                        headers={"Cache-Control": "no-store"})


class _Outbox:
    """Messages waiting for one client; a newer dashboard replaces a waiting one."""

    def __init__(self) -> None:
        self._items: list[dict] = []
        self._ready = asyncio.Event()

    def put(self, msg: dict) -> None:
        if msg.get("type") == "dashboard":
            self._items = [m for m in self._items if m.get("type") != "dashboard"]
        self._items.append(msg)
        self._ready.set()

    async def get(self) -> dict:
        while not self._items:
            self._ready.clear()
            await self._ready.wait()
        return self._items.pop(0)


def make_app(bridge, opts: Options, *, actions=None, art: ArtStore | None = None,
             covers: CoverStore | None = None, photos: RecipePhotos | None = None,
             tablet: TabletSensors | None = None,
             heartbeat_s: float = 60, clock: Callable[[], float] = time.monotonic) -> web.Application:
    expected = opts.dashboard_token.encode()
    failures: dict[str | None, deque[float]] = {}
    locked_until: dict[str | None, float] = {}

    @web.middleware
    async def auth(request: web.Request, handler):
        who, now = request.remote, clock()
        if locked_until.get(who, 0.0) > now:
            return _json(429, {"error": "too many attempts"})
        locked_until.pop(who, None)
        header = request.headers.get("Authorization", "")
        scheme, _, given = header.partition(" ")
        if scheme == "Bearer" and hmac.compare_digest(given.encode(), expected):
            return await handler(request)
        recent = failures.setdefault(who, deque())
        recent.append(now)
        while recent and now - recent[0] >= WINDOW_S:
            recent.popleft()
        if len(recent) >= MAX_FAILURES:
            locked_until[who] = now + LOCKOUT_S
            del failures[who]
        return _json(401, {"error": "unauthorized"})

    async def dashboard(request: web.Request) -> web.Response:
        contract = bridge.contract
        if contract is None:
            return _json(503, {"error": "starting"})
        return _json(200, contract)

    sockets: set[web.WebSocketResponse] = set()

    async def run_action(msg: dict, outbox: _Outbox) -> None:
        try:
            result = await actions.handle(msg)
        except Exception:
            log.exception("action failed")
            result = {"type": "result", "id": msg.get("id"), "ok": False,
                      "error": "internal error"}
        outbox.put(result)

    async def heartbeat(outbox: _Outbox, ws: web.WebSocketResponse, heard: list[float]) -> None:
        # One turn per heartbeat: the app-level heartbeat, the protocol ping behind it, and
        # the dead-peer check. A peer silent (no text, no pong) for 3 turns is closed.
        while True:
            await asyncio.sleep(heartbeat_s)
            outbox.put({"type": "heartbeat"})
            await ws.ping()
            if clock() - heard[0] > 3 * heartbeat_s:
                log.info("live: no frame for %.0fs, closing", clock() - heard[0])
                await ws.close()
                return

    async def sender(ws: web.WebSocketResponse, outbox: _Outbox) -> None:
        try:
            while True:
                await ws.send_json(await outbox.get(),
                                   dumps=lambda o: json.dumps(o, ensure_ascii=False))
        except asyncio.CancelledError:
            raise
        except Exception as e:
            log.warning("live: send failed (%s), closing", type(e).__name__)
            with contextlib.suppress(Exception):
                await ws.close()

    async def live(request: web.Request) -> web.WebSocketResponse:
        ws = web.WebSocketResponse(autoping=False)
        await ws.prepare(request)
        sockets.add(ws)
        heard = [clock()]
        outbox = _Outbox()
        sent = [None]

        def push(contract):
            # A redraw is costly: skip a contract that looks the same as the one this socket last got.
            shown = visible(contract)
            if shown != sent[0]:
                sent[0] = shown
                outbox.put({"type": "dashboard", "data": contract})
        unsubscribe = bridge.subscribe(push)
        tasks = [asyncio.create_task(sender(ws, outbox)), asyncio.create_task(heartbeat(outbox, ws, heard))]
        in_flight: set[asyncio.Task] = set()
        if tablet:
            tablet.socket_opened()
        try:
            if bridge.contract is not None:
                push(bridge.contract)
            async for frame in ws:
                if frame.type == web.WSMsgType.PING:
                    await ws.pong(frame.data)
                    continue
                if frame.type == web.WSMsgType.PONG:
                    heard[0] = clock()
                    continue
                if frame.type != web.WSMsgType.TEXT:
                    log.info("live: ignoring %s frame", frame.type.name.lower())
                    continue
                heard[0] = clock()
                try:
                    msg = json.loads(frame.data)
                except ValueError:
                    log.info("live: ignoring invalid JSON")
                    continue
                if isinstance(msg, dict) and msg.get("type") == "device":
                    if tablet:
                        tablet.report(msg)
                    else:
                        log.info("live: ignoring device report (no tablet sensors)")
                    continue
                if not isinstance(msg, dict) or msg.get("type") != "action":
                    log.info("live: ignoring unsupported message")
                    continue
                if actions is None:
                    outbox.put({"type": "result", "id": msg.get("id"), "ok": False,
                                "error": "actions not enabled"})
                elif len(in_flight) >= MAX_ACTIONS_IN_FLIGHT:
                    outbox.put({"type": "result", "id": msg.get("id"), "ok": False,
                                "error": "busy"})
                else:
                    task = asyncio.create_task(run_action(msg, outbox))
                    in_flight.add(task)
                    task.add_done_callback(in_flight.discard)
        finally:
            unsubscribe()
            sockets.discard(ws)
            if tablet:
                tablet.socket_closed()
            everything = [*tasks, *in_flight]
            for t in everything:
                t.cancel()
            await asyncio.gather(*everything, return_exceptions=True)
        return ws

    async def art_catalog(request: web.Request) -> web.Response:
        return _json(200, public_catalog(art.items, art.schedule))

    async def art_image(request: web.Request) -> web.StreamResponse:
        try:
            path = await art.get(request.match_info["id"], request.match_info["kind"])
        except FetchError as e:
            log.warning("art: %s", e)
            if not isinstance(e, BackingOff):
                # Refused for good: the display retries on its own schedule.
                return _json(502, {"error": "artwork could not be downloaded"})
            # Its museum is being left alone: ask again when the add-on will have tried.
            resp = _json(503, {"error": "artwork not available yet"})
            resp.headers["Retry-After"] = str(max(1, math.ceil(e.retry_after)))
            return resp
        if path is None:
            return _json(404, {"error": "no such artwork"})
        art.prefetch_around(request.match_info["id"])
        # A rendition never changes under its URL: the app asks for ?v=<rev>.
        return web.FileResponse(path, headers={"Content-Type": "image/png",
                                               "Cache-Control": "public, max-age=31536000, immutable"})

    async def media_image(request: web.Request) -> web.StreamResponse:
        key = request.match_info["key"]
        try:
            path = await covers.get(key, request.match_info["kind"])
        except FetchError as e:
            log.warning("media: cover %s: %s", key, e)
            resp = _json(503, {"error": "cover not available yet"})
            resp.headers["Retry-After"] = "60"
            return resp
        if path is None:
            return _json(404, {"error": "no such cover"})
        return web.FileResponse(path, headers={"Content-Type": "image/png",
                                               "Cache-Control": "public, max-age=31536000, immutable"})

    async def recipe_photo(request: web.Request) -> web.StreamResponse:
        key = request.match_info["key"]
        try:
            path = await photos.get(key)
        except FetchError as e:
            log.warning("recipe: photo %s: %s", key, e)
            resp = _json(503, {"error": "photo not available yet"})
            resp.headers["Retry-After"] = "60"
            return resp
        if path is None:
            return _json(404, {"error": "no such photo"})
        return web.FileResponse(path, headers={"Content-Type": "image/png",
                                               "Cache-Control": "public, max-age=31536000, immutable"})

    async def close_sockets(_app: web.Application) -> None:
        for ws in list(sockets):
            with contextlib.suppress(Exception):
                await ws.close()

    app = web.Application(middlewares=[auth])
    app.router.add_get("/dashboard.json", dashboard)
    app.router.add_get("/live", live)
    if art is not None:
        app.router.add_get("/art/catalog.json", art_catalog)
        app.router.add_get(r"/art/{id:[a-z0-9-]+}-{kind:panel|full}.png", art_image)
    if covers is not None:
        app.router.add_get(r"/media/{key:[a-z0-9_]+}-{kind:row|hero}.png", media_image)
    if photos is not None:
        app.router.add_get(r"/recipe/{key:[a-z0-9_-]+}-side.png", recipe_photo)
    app.on_shutdown.append(close_sockets)
    return app
