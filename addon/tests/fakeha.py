"""A fake Home Assistant WebSocket server for tests.

Usage:

    async with FakeHA() as ha:
        ha.states["light.porch"] = {"state": "off", "attributes": {"friendly_name": "Porch"}}
        client = HAClient(ha.url, ha.token)
        ...
        await ha.set_state("light.porch", "on")
        await ha.drop()

Attributes tests may read or set: states, calls, responses, errors,
subscribe_count, pings, config, notifications_supported, notifications, config_entries.
"""

import time
from datetime import datetime, timezone
from typing import Any

from aiohttp import WSMsgType, web
from aiohttp.test_utils import TestServer

TOKEN = "test-token"


def _iso(epoch: float) -> str:
    return datetime.fromtimestamp(epoch, tz=timezone.utc).isoformat()


class FakeHA:
    def __init__(self, token: str = TOKEN) -> None:
        self.token = token
        # entity_id -> {"state": str, "attributes": dict, "last_changed": float, "last_updated": float (optional)}
        self.states: dict[str, dict[str, Any]] = {}
        self.calls: list[dict[str, Any]] = []  # every call_service message received
        self.responses: dict[tuple[str, str], Any] = {}  # (domain, service) -> response
        self.errors: dict[tuple[str, str], dict[str, str]] = {}  # (domain, service) -> {"code", "message"}
        self.config: dict[str, Any] = {"time_zone": "America/Los_Angeles"}
        self.subscribe_count = 0
        self.pings = 0
        self.subscribe_error: dict[str, str] | None = None  # answer subscribe_entities with this error
        self.drop_subscribes = 0  # close the socket on the next N subscribes without answering
        self.silent_subscribes = 0  # ignore the next N subscribes
        self.notifications_supported = True  # False: answer persistent_notification/subscribe with unknown_command
        self.notifications: dict[str, dict[str, Any]] = {}
        self.silent_notification_subscribes = 0  # ignore the next N persistent_notification/subscribes
        self.timer_lists: dict[str, list[dict[str, Any]]] = {}  # entity id -> snapshot served on subscribe
        self.timer_lists_supported = True  # False: answer timer_list/item/subscribe with unknown_command
        self.silent_timer_subscribes = 0  # ignore the next N timer_list/item/subscribes
        self.entity_registry: list[dict[str, Any]] = []  # config/entity_registry/list
        self.device_registry: list[dict[str, Any]] = []  # config/device_registry/list
        self.config_entries: list[dict[str, Any]] = []  # config_entries/get (filtered by domain)
        self.registries_supported = True  # False: answer the registry lists with unknown_command
        self.url = ""
        self._sockets: list[web.WebSocketResponse] = []
        self._subs: dict[web.WebSocketResponse, int] = {}
        self._notif_subs: dict[web.WebSocketResponse, int] = {}
        self._timer_subs: dict[web.WebSocketResponse, dict[int, str]] = {}  # socket -> sub id -> entity id
        self._server: TestServer | None = None

    async def __aenter__(self) -> "FakeHA":
        await self.start()
        return self

    async def __aexit__(self, *exc: object) -> None:
        await self.stop()

    async def start(self) -> None:
        app = web.Application()
        app.router.add_get("/api/websocket", self._handle)
        self._server = TestServer(app, host="127.0.0.1", port=0)
        await self._server.start_server()
        self.url = f"ws://127.0.0.1:{self._server.port}/api/websocket"

    async def stop(self) -> None:
        await self.drop()
        if self._server is not None:
            await self._server.close()
            self._server = None

    # -- test helpers ------------------------------------------------------

    async def set_state(self, entity_id: str, state: str, attrs: dict | None = None) -> None:
        """Update a state and push a "c" event to every subscriber."""
        now = time.time()
        old = self.states.get(entity_id)
        changed = old is None or old["state"] != state
        entry = {
            "state": state,
            "attributes": {**(old["attributes"] if old else {}), **(attrs or {})},
            "last_changed": now if changed else old["last_changed"],
            "last_updated": now,
        }
        self.states[entity_id] = entry
        plus: dict[str, Any] = {"s": state, "lu": now, "a": dict(attrs or {})}
        if changed:
            plus["lc"] = now
        await self._broadcast({"c": {entity_id: {"+": plus}}})

    async def remove_state(self, entity_id: str) -> None:
        self.states.pop(entity_id, None)
        await self._broadcast({"r": [entity_id]})

    async def add_notification(
        self, notification_id: str, title: str | None, message: str, created_at: str
    ) -> None:
        """Add (or replace) a persistent notification and push it to subscribers."""
        n = {
            "notification_id": notification_id,
            "title": title,
            "message": message,
            "created_at": created_at,
        }
        kind = "updated" if notification_id in self.notifications else "added"
        self.notifications[notification_id] = n
        await self._broadcast_notifications({"type": kind, "notifications": {notification_id: n}})

    async def dismiss_notification(self, notification_id: str) -> None:
        n = self.notifications.pop(notification_id, None)
        if n is not None:
            await self._broadcast_notifications({"type": "removed", "notifications": {notification_id: n}})

    async def timer_change(self, entity_id: str, event_type: str, timer: dict[str, Any]) -> None:
        """Push a timer change to every socket subscribed to that list."""
        await self.timer_push(entity_id, {"type": "change", "event_type": event_type, "timer": timer})

    async def timer_push(self, entity_id: str, event: dict[str, Any]) -> None:
        """Push a raw timer_list event (possibly malformed) to every socket subscribed to that list."""
        for ws, subs in list(self._timer_subs.items()):
            for sub_id, eid in list(subs.items()):
                if eid == entity_id:
                    await ws.send_json({"id": sub_id, "type": "event", "event": event})

    async def drop(self) -> None:
        """Close every open socket (simulates HA restarting)."""
        for ws in list(self._sockets):
            await ws.close()

    # -- internals ---------------------------------------------------------

    async def _broadcast(self, event: dict) -> None:
        for ws, sub_id in list(self._subs.items()):
            await ws.send_json({"id": sub_id, "type": "event", "event": event})

    async def _broadcast_notifications(self, event: dict) -> None:
        for ws, sub_id in list(self._notif_subs.items()):
            await ws.send_json({"id": sub_id, "type": "event", "event": event})

    def _compressed(self, entity_ids: list[str] | None) -> dict[str, Any]:
        out = {}
        for eid, s in self.states.items():
            if entity_ids is not None and eid not in entity_ids:
                continue
            d: dict[str, Any] = {"s": s["state"], "a": s["attributes"], "lc": s["last_changed"]}
            lu = s.get("last_updated", s["last_changed"])
            if lu != s["last_changed"]:
                d["lu"] = lu
            out[eid] = d
        return out

    def _get_states(self) -> list[dict]:
        return [
            {
                "entity_id": eid,
                "state": s["state"],
                "attributes": s["attributes"],
                "last_changed": _iso(s["last_changed"]),
                "last_updated": _iso(s.get("last_updated", s["last_changed"])),
            }
            for eid, s in self.states.items()
        ]

    async def _handle(self, request: web.Request) -> web.WebSocketResponse:
        ws = web.WebSocketResponse()
        await ws.prepare(request)
        self._sockets.append(ws)
        try:
            await ws.send_json({"type": "auth_required", "ha_version": "2025.1.0"})
            msg = await ws.receive_json()
            if msg.get("type") != "auth" or msg.get("access_token") != self.token:
                await ws.send_json({"type": "auth_invalid", "message": "Invalid access token"})
                return ws
            await ws.send_json({"type": "auth_ok", "ha_version": "2025.1.0"})
            async for raw in ws:
                if raw.type != WSMsgType.TEXT:
                    break
                await self._command(ws, raw.json())
        finally:
            self._subs.pop(ws, None)
            self._notif_subs.pop(ws, None)
            self._timer_subs.pop(ws, None)
            if ws in self._sockets:
                self._sockets.remove(ws)
        return ws

    async def _command(self, ws: web.WebSocketResponse, msg: dict) -> None:
        mid, kind = msg["id"], msg["type"]

        async def ok(result: Any = None) -> None:
            await ws.send_json({"id": mid, "type": "result", "success": True, "result": result})

        if kind == "ping":
            self.pings += 1
            await ws.send_json({"id": mid, "type": "pong"})
        elif kind == "subscribe_entities":
            self.subscribe_count += 1
            if self.drop_subscribes > 0:
                self.drop_subscribes -= 1
                await ws.close()
                return
            if self.silent_subscribes > 0:
                self.silent_subscribes -= 1
                return
            if self.subscribe_error is not None:
                await ws.send_json(
                    {"id": mid, "type": "result", "success": False, "error": self.subscribe_error}
                )
                return
            self._subs[ws] = mid
            await ok()
            await ws.send_json(
                {"id": mid, "type": "event", "event": {"a": self._compressed(msg.get("entity_ids"))}}
            )
        elif kind == "persistent_notification/subscribe" and self.silent_notification_subscribes > 0:
            self.silent_notification_subscribes -= 1
        elif kind == "persistent_notification/subscribe" and self.notifications_supported:
            self._notif_subs[ws] = mid
            await ok()
            await ws.send_json(
                {
                    "id": mid,
                    "type": "event",
                    "event": {"type": "current", "notifications": dict(self.notifications)},
                }
            )
        elif kind == "timer_list/item/subscribe" and self.silent_timer_subscribes > 0:
            self.silent_timer_subscribes -= 1
        elif kind == "timer_list/item/subscribe" and self.timer_lists_supported:
            eid = msg.get("entity_id")
            if eid not in self.timer_lists:
                await ws.send_json(
                    {
                        "id": mid,
                        "type": "result",
                        "success": False,
                        "error": {"code": "not_found", "message": f"Entity {eid} not found"},
                    }
                )
                return
            self._timer_subs.setdefault(ws, {})[mid] = eid
            await ok()
            await ws.send_json(
                {
                    "id": mid,
                    "type": "event",
                    "event": {"type": "timers", "timers": list(self.timer_lists[eid])},
                }
            )
        elif kind == "call_service":
            self.calls.append(msg)
            key = (msg["domain"], msg["service"])
            if key in self.errors:
                await ws.send_json(
                    {"id": mid, "type": "result", "success": False, "error": self.errors[key]}
                )
            else:
                result: dict[str, Any] = {"context": {"id": "ctx"}}
                if msg.get("return_response"):
                    result["response"] = self.responses.get(key, {})
                await ok(result)
        elif kind == "get_config":
            await ok(self.config)
        elif kind == "get_states":
            await ok(self._get_states())
        elif kind == "config_entries/get":
            domain = msg.get("domain")
            await ok([e for e in self.config_entries if domain is None or e.get("domain") == domain])
        elif kind == "config/entity_registry/list" and self.registries_supported:
            await ok(self.entity_registry)
        elif kind == "config/device_registry/list" and self.registries_supported:
            await ok(self.device_registry)
        else:
            await ws.send_json(
                {
                    "id": mid,
                    "type": "result",
                    "success": False,
                    "error": {"code": "unknown_command", "message": f"Unknown command {kind}"},
                }
            )
