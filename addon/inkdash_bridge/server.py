"""Serves the contract as /dashboard.json behind a bearer token."""

import hmac
import json
import time
from collections import deque
from collections.abc import Callable

from aiohttp import web

from .options import Options

MAX_FAILURES = 5
WINDOW_S = 60.0
LOCKOUT_S = 60.0


def _json(status: int, body: dict) -> web.Response:
    return web.Response(status=status, text=json.dumps(body, ensure_ascii=False),
                        content_type="application/json", charset="utf-8",
                        headers={"Cache-Control": "no-store"})


def make_app(bridge, opts: Options, *, clock: Callable[[], float] = time.monotonic) -> web.Application:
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

    app = web.Application(middlewares=[auth])
    app.router.add_get("/dashboard.json", dashboard)
    return app
