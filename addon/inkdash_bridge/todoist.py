"""Todoist API v1 client: read the Today view in Todoist's order, close tasks."""

import asyncio
from dataclasses import dataclass
from datetime import date

import aiohttp

TIMEOUT = aiohttp.ClientTimeout(total=20)


@dataclass(frozen=True)
class TodoTask:
    id: str
    title: str
    due: date | None
    day_order: int
    child_order: int


class TodoistError(Exception):
    def __init__(self, status: int | None, message: str | None = None) -> None:
        super().__init__(message or (f"Todoist: {status}" if status is not None else "Todoist: network error"))
        self.status = status


def order_today(tasks: list[TodoTask], today: date) -> list[TodoTask]:
    overdue = [t for t in tasks if t.due is not None and t.due < today]
    rest = [t for t in tasks if t.due is None or t.due >= today]
    overdue.sort(key=lambda t: (t.due, t.day_order, t.child_order))
    rest.sort(key=lambda t: (t.day_order, t.child_order))
    return overdue + rest


def tasks_piece(tasks: list[TodoTask], today: date) -> list[dict]:
    """The contract's tasks; `due` is an ISO date or None, `overdue` is due < today."""
    return [{"id": t.id, "title": t.title, "done": False,
             "due": t.due.isoformat() if t.due else None,
             "overdue": t.due is not None and t.due < today} for t in tasks]


def _parse(raw: dict) -> TodoTask:
    due = raw.get("due")
    return TodoTask(
        id=str(raw["id"]),
        title=raw.get("content", ""),
        due=date.fromisoformat(due["date"][:10]) if due and due.get("date") else None,
        day_order=int(raw.get("day_order") or 0),
        child_order=int(raw.get("child_order") or 0),
    )


class Todoist:
    def __init__(
        self,
        token: str,
        query: str = "today | overdue",
        *,
        base: str = "https://api.todoist.com/api/v1",
        session: aiohttp.ClientSession | None = None,
    ) -> None:
        self._token = token
        self._query = query
        self._base = base.rstrip("/")
        self._session = session
        self._owns_session = session is None

    async def aclose(self) -> None:
        if self._owns_session and self._session is not None:
            await self._session.close()
            self._session = None

    def _get_session(self) -> aiohttp.ClientSession:
        if self._session is None:
            self._session = aiohttp.ClientSession()
        return self._session

    async def _request(self, method: str, path: str, params: dict | None, ok: tuple[int, ...]):
        try:
            async with self._get_session().request(
                method,
                self._base + path,
                params=params,
                headers={"Authorization": f"Bearer {self._token}"},
                timeout=TIMEOUT,
            ) as resp:
                if resp.status not in ok:
                    raise TodoistError(resp.status)
                return await resp.json() if resp.status == 200 else None
        except (aiohttp.ClientError, asyncio.TimeoutError, OSError, ValueError) as e:
            # Report the class only: some error text can echo request details.
            raise TodoistError(None, f"Todoist: {type(e).__name__}") from None

    async def fetch(self, today: date) -> list[TodoTask]:
        tasks: list[TodoTask] = []
        cursor: str | None = None
        while True:
            params = {"query": self._query, "limit": "200"}
            if cursor:
                params["cursor"] = cursor
            data = await self._request("GET", "/tasks/filter", params, (200,))
            tasks.extend(_parse(r) for r in data.get("results", []))
            cursor = data.get("next_cursor")
            if not cursor:
                return tasks

    async def close(self, task_id: str) -> None:
        await self._request("POST", f"/tasks/{task_id}/close", None, (204,))
