"""Home Assistant WebSocket client: auth, live state map, service calls."""

import asyncio
import logging
from collections.abc import Callable, Iterable
from datetime import datetime, timezone
from typing import Any

import aiohttp

from .fmt import error_text
from .model import EntityState

log = logging.getLogger(__name__)

NOTIFICATIONS = "persistent_notification"  # change-callback key for notification changes
TIMER_LISTS = "timer_list"  # change-callback key for timer list changes

MAX_MSG_SIZE = 16 * 1024 * 1024  # get_states on a big install exceeds aiohttp's 4 MB default


class HAError(Exception):
    pass


def ws_url(ha_url: str) -> str:
    url = ha_url.rstrip("/")
    if url.endswith("/websocket"):  # /api/websocket, or the Supervisor proxy
        return url
    if url.startswith("https://"):
        url = "wss://" + url[len("https://"):]
    elif url.startswith("http://"):
        url = "ws://" + url[len("http://"):]
    return url + "/api/websocket"


def _dt(epoch: float) -> datetime:
    return datetime.fromtimestamp(epoch, tz=timezone.utc)


def apply_compressed(states: dict[str, EntityState], event: dict) -> set[str]:
    """Apply a subscribe_entities event to `states`; return the IDs that changed."""
    changed: set[str] = set()

    for eid, s in (event.get("a") or {}).items():
        last_changed = _dt(s["lc"])
        states[eid] = EntityState(
            entity_id=eid,
            state=str(s["s"]),
            attributes=dict(s.get("a") or {}),
            last_changed=last_changed,
            last_updated=_dt(s["lu"]) if "lu" in s else last_changed,
        )
        changed.add(eid)

    for eid, diff in (event.get("c") or {}).items():
        old = states.get(eid)
        if old is None:
            continue
        plus = diff.get("+") or {}
        attrs = {**old.attributes, **(plus.get("a") or {})}
        for key in (diff.get("-") or {}).get("a", []):
            attrs.pop(key, None)
        states[eid] = EntityState(
            entity_id=eid,
            state=str(plus["s"]) if "s" in plus else old.state,
            attributes=attrs,
            last_changed=_dt(plus["lc"]) if "lc" in plus else old.last_changed,
            last_updated=_dt(plus["lu"]) if "lu" in plus else old.last_updated,
        )
        changed.add(eid)

    for eid in event.get("r") or []:
        if states.pop(eid, None) is not None:
            changed.add(eid)

    return changed


def apply_notifications(store: dict[str, dict], event: dict) -> bool:
    """Apply a persistent_notification/subscribe event to `store`; return whether it changed."""
    incoming = event.get("notifications") or {}
    kind = event.get("type")
    if kind == "current":
        if store == incoming:
            return False
        store.clear()
        store.update(incoming)
        return True
    changed = False
    if kind in ("added", "updated"):
        for nid, n in incoming.items():
            if store.get(nid) != n:
                store[nid] = n
                changed = True
    elif kind == "removed":
        for nid in incoming:
            if store.pop(nid, None) is not None:
                changed = True
    return changed


async def _authenticate(ws: aiohttp.ClientWebSocketResponse, token: str) -> None:
    first = await ws.receive_json()
    if first.get("type") != "auth_required":
        raise HAError(f"unexpected greeting: {first.get('type')}")
    await ws.send_json({"type": "auth", "access_token": token})
    reply = await ws.receive_json()
    if reply.get("type") == "auth_invalid":
        raise HAError("auth_invalid")
    if reply.get("type") != "auth_ok":
        raise HAError(f"unexpected auth reply: {reply.get('type')}")


async def fetch_states(url: str, token: str, *, timeout: float = 30) -> list[dict]:
    """One-shot: connect, authenticate, return get_states, disconnect."""
    async with asyncio.timeout(timeout):
        async with aiohttp.ClientSession() as session:
            async with session.ws_connect(ws_url(url), max_msg_size=MAX_MSG_SIZE) as ws:
                await _authenticate(ws, token)
                await ws.send_json({"id": 1, "type": "get_states"})
                reply = await ws.receive_json()
                if not reply.get("success"):
                    raise HAError((reply.get("error") or {}).get("message", "get_states failed"))
                return reply["result"]


def apply_timer_list(store: dict[str, dict], event: dict) -> bool:
    """Apply a timer_list/item/subscribe event to `store` (timer id -> timer); return whether it changed."""
    kind = event.get("type")
    if kind == "timers":
        timers = event.get("timers")
        if not isinstance(timers, list):
            return False
        incoming = {t["timer_id"]: t for t in timers if isinstance(t, dict) and t.get("timer_id") is not None}
        if store == incoming:
            return False
        store.clear()
        store.update(incoming)
        return True
    if kind == "change":
        t = event.get("timer")
        if not isinstance(t, dict) or t.get("timer_id") is None:
            return False
        tid = t["timer_id"]
        if event.get("event_type") == "removed":
            return store.pop(tid, None) is not None
        if store.get(tid) != t:
            store[tid] = t
            return True
    return False


class HAClient:
    def __init__(
        self,
        url: str,
        token: str,
        *,
        ping_interval: float = 30,
        backoff: tuple[float, float] = (1, 60),
        handshake_timeout: float = 30,
    ) -> None:
        self._url = ws_url(url)
        self._token = token
        self._ping_interval = ping_interval
        self._backoff = backoff
        self._handshake_timeout = handshake_timeout
        self.states: dict[str, EntityState] = {}
        self.connected = asyncio.Event()
        self._ws: aiohttp.ClientWebSocketResponse | None = None
        self._next_id = 0
        self._pending: dict[int, asyncio.Future] = {}
        self.notifications: dict[str, dict] = {}
        self._sub_id: int | None = None
        self._notif_sub_id: int | None = None
        self.timer_lists: dict[str, dict[str, dict]] = {}
        self._timer_subs: dict[int, str] = {}
        self._on_change: Callable[[set[str]], None] = lambda ids: None
        self._connected_listeners: list[Callable[[], None]] = []

    def add_connected_listener(self, cb: Callable[[], None]) -> None:
        """Call cb after every (re)connect, once the entity subscription is in place."""
        self._connected_listeners.append(cb)

    async def run(
        self,
        entity_ids: Iterable[str],
        on_change: Callable[[set[str]], None],
        timer_lists: Iterable[str] = (),
    ) -> None:
        """Connect and stay connected until cancelled. Raises HAError on a bad token."""
        ids = list(entity_ids)
        self.timer_lists = {eid: {} for eid in timer_lists}
        self._on_change = on_change
        delay = self._backoff[0]

        def reset_delay() -> None:
            nonlocal delay
            delay = self._backoff[0]

        async with aiohttp.ClientSession() as session:
            while True:
                try:
                    await self._connection(session, ids, reset_delay)
                except HAError as e:
                    if str(e) == "auth_invalid":
                        raise
                    log.warning("Home Assistant connection failed: %s", error_text(e))
                except (aiohttp.ClientError, OSError, asyncio.TimeoutError) as e:
                    log.warning("Home Assistant connection failed: %s", error_text(e))
                except Exception:
                    log.exception("Home Assistant connection failed unexpectedly")
                else:
                    log.warning("Home Assistant connection closed")
                await asyncio.sleep(delay)
                delay = min(delay * 2, self._backoff[1])

    async def _connection(
        self, session: aiohttp.ClientSession, ids: list[str], on_connected: Callable[[], None]
    ) -> None:
        ping_task: asyncio.Task | None = None
        reader: asyncio.Task | None = None
        try:
            async with session.ws_connect(self._url, max_msg_size=MAX_MSG_SIZE) as ws:
                async with asyncio.timeout(self._handshake_timeout):
                    await _authenticate(ws, self._token)
                self._ws = ws
                self._next_id = 0
                reader = asyncio.create_task(self._read(ws))
                self._sub_id = self._next_id + 1
                async with asyncio.timeout(self._handshake_timeout):
                    reply = await self._request({"type": "subscribe_entities", "entity_ids": ids})
                if not reply.get("success"):
                    raise HAError((reply.get("error") or {}).get("message", "subscribe_entities failed"))
                self.connected.set()
                on_connected()
                for cb in self._connected_listeners:
                    try:
                        cb()
                    except Exception:
                        log.exception("connected listener failed")
                ping_task = asyncio.create_task(self._ping_loop())
                self._notif_sub_id = self._next_id + 1
                try:
                    async with asyncio.timeout(self._handshake_timeout):
                        reply = await self._request({"type": "persistent_notification/subscribe"})
                except TimeoutError:
                    self._notif_sub_id = None
                    self._forget_notifications()
                    log.warning(
                        "Home Assistant did not answer the notification subscription; "
                        "carrying on without notifications"
                    )
                else:
                    if not reply.get("success"):
                        self._notif_sub_id = None
                        self._forget_notifications()
                        log.warning(
                            "Home Assistant notifications unavailable: %s",
                            (reply.get("error") or {}).get("message", "subscribe failed"),
                        )
                for eid in list(self.timer_lists):
                    await self._subscribe_timer_list(eid)
                await reader
        finally:
            self.connected.clear()
            self._ws = None
            self._sub_id = None
            self._notif_sub_id = None
            self._timer_subs.clear()
            for task in (ping_task, reader):
                if task is not None:
                    task.cancel()
            for task in (ping_task, reader):
                if task is not None:
                    await asyncio.gather(task, return_exceptions=True)
            for fut in self._pending.values():
                if not fut.done():
                    fut.set_exception(HAError("connection lost"))
            self._pending.clear()

    async def _subscribe_timer_list(self, eid: str) -> None:
        sub_id = self._next_id + 1
        self._timer_subs[sub_id] = eid
        try:
            async with asyncio.timeout(self._handshake_timeout):
                reply = await self._request({"type": "timer_list/item/subscribe", "entity_id": eid})
        except TimeoutError:
            problem = "no answer"
        else:
            if reply.get("success"):
                return
            problem = (reply.get("error") or {}).get("message", "subscribe failed")
        self._timer_subs.pop(sub_id, None)
        self._forget_timer_list(eid)
        log.warning("Home Assistant timer list %s unavailable: %s", eid, problem)

    def _forget_timer_list(self, eid: str) -> None:
        """No feed for this list on this connection: drop what an earlier one left."""
        if self.timer_lists.get(eid):
            self.timer_lists[eid].clear()
            self._on_change({TIMER_LISTS})

    def _forget_notifications(self) -> None:
        """No notification feed on this connection: drop what an earlier one left."""
        if self.notifications:
            self.notifications.clear()
            self._on_change({NOTIFICATIONS})

    async def _read(self, ws: aiohttp.ClientWebSocketResponse) -> None:
        try:
            async for msg in ws:
                if msg.type != aiohttp.WSMsgType.TEXT:
                    break
                data = msg.json()
                kind = data.get("type")
                if kind in ("result", "pong"):
                    fut = self._pending.pop(data.get("id"), None)
                    if fut is not None and not fut.done():
                        fut.set_result(data)
                elif kind == "event" and data.get("id") == self._sub_id:
                    changed = apply_compressed(self.states, data["event"])
                    if changed:
                        self._on_change(changed)
                elif kind == "event" and data.get("id") == self._notif_sub_id:
                    if apply_notifications(self.notifications, data["event"]):
                        self._on_change({NOTIFICATIONS})
                elif kind == "event" and data.get("id") in self._timer_subs:
                    store = self.timer_lists.setdefault(self._timer_subs[data["id"]], {})
                    try:
                        changed = apply_timer_list(store, data["event"])
                    except Exception:
                        log.warning("ignoring a malformed timer_list message (%s)",
                                    (data.get("event") or {}).get("type") if isinstance(data.get("event"), dict) else None)
                        changed = False
                    if changed:
                        self._on_change({TIMER_LISTS})
        finally:
            # Whatever ended the reader, nobody is left to answer these.
            for fut in self._pending.values():
                if not fut.done():
                    fut.set_exception(HAError("connection lost"))
            self._pending.clear()

    async def _ping_loop(self) -> None:
        while True:
            await asyncio.sleep(self._ping_interval)
            try:
                async with asyncio.timeout(max(self._ping_interval, 5)):
                    await self._request({"type": "ping"})
            except (TimeoutError, HAError):
                log.warning("Home Assistant ping failed; reconnecting")
                if self._ws is not None:
                    await self._ws.close()
                return

    async def _request(self, message: dict) -> dict:
        ws = self._ws
        if ws is None:
            raise HAError("not connected")
        self._next_id += 1
        mid = self._next_id
        fut: asyncio.Future = asyncio.get_running_loop().create_future()
        self._pending[mid] = fut
        try:
            await ws.send_json({"id": mid, **message})
            return await fut
        finally:
            self._pending.pop(mid, None)

    async def _command(self, message: dict, timeout: float) -> Any:
        try:
            async with asyncio.timeout(timeout):
                await self.connected.wait()
                reply = await self._request(message)
        except TimeoutError:
            raise HAError(f"timeout waiting for {message['type']}") from None
        if reply.get("type") == "result" and not reply.get("success"):
            raise HAError((reply.get("error") or {}).get("message", "command failed"))
        return reply.get("result")

    async def call_service(
        self,
        domain: str,
        service: str,
        data: dict | None = None,
        *,
        target: dict | None = None,
        return_response: bool = False,
        timeout: float = 30,
    ) -> dict | None:
        message: dict[str, Any] = {
            "type": "call_service",
            "domain": domain,
            "service": service,
            "service_data": data or {},
            "return_response": return_response,
        }
        if target:
            message["target"] = target
        result = await self._command(message, timeout)
        if not return_response:
            return None
        return (result or {}).get("response")

    async def get_config(self) -> dict:
        return await self._command({"type": "get_config"}, 30)

    async def get_states(self) -> list[dict]:
        return await self._command({"type": "get_states"}, 30)

    async def config_entries(self, domain: str) -> list[dict]:
        return await self._command({"type": "config_entries/get", "domain": domain}, 30) or []

    async def device_registry(self) -> tuple[dict[str, str], dict[str, str]]:
        """(each entity's device name, each entity's platform), from one read of the registries.

        The device name is the user's own name for it first; only entities on a device have one."""
        entities = await self._command({"type": "config/entity_registry/list"}, 30)
        devices = await self._command({"type": "config/device_registry/list"}, 30)
        names = {d["id"]: d.get("name_by_user") or d.get("name") for d in devices or []}
        by_device = {e["entity_id"]: names[e["device_id"]] for e in entities or [] if names.get(e.get("device_id"))}
        platforms = {e["entity_id"]: e["platform"] for e in entities or [] if e.get("platform")}
        return by_device, platforms
