"""Todoist API v1 client: read the Today view in Todoist's order, close tasks."""

import asyncio
from dataclasses import dataclass
from datetime import date, datetime

import aiohttp

TIMEOUT = aiohttp.ClientTimeout(total=20)


@dataclass(frozen=True)
class TodoTask:
    id: str
    title: str
    due: date | None
    day_order: int
    child_order: int
    # Context for the summary; the dashboard itself shows only the title and due date.
    project: str | None = None
    labels: tuple[str, ...] = ()
    priority: int = 1                  # Todoist's: 4 is "p1", the most urgent; 1 is none
    description: str = ""
    due_at: datetime | None = None     # a due time: naive is the user's local time, aware is fixed
    repeats: str | None = None         # the recurrence as written ("every day")
    deadline: date | None = None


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


def _parse(raw: dict, projects: dict[str, str] | None = None) -> TodoTask:
    due = raw.get("due") or {}
    when = due.get("date") or ""
    deadline = (raw.get("deadline") or {}).get("date")
    return TodoTask(
        id=str(raw["id"]),
        title=raw.get("content", ""),
        due=date.fromisoformat(when[:10]) if when else None,
        day_order=int(raw.get("day_order") or 0),
        child_order=int(raw.get("child_order") or 0),
        project=(projects or {}).get(str(raw.get("project_id"))) or None,
        labels=tuple(raw.get("labels") or ()),
        priority=int(raw.get("priority") or 1),
        description=" ".join(str(raw.get("description") or "").split()),
        due_at=datetime.fromisoformat(when) if "T" in when else None,
        repeats=due.get("string") if due.get("is_recurring") else None,
        deadline=date.fromisoformat(deadline[:10]) if deadline else None,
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
        self._projects: dict[str, str] = {}   # project id -> name, fetched when a task names a new one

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
        raw: list[dict] = []
        cursor: str | None = None
        while True:
            params = {"query": self._query, "limit": "200"}
            if cursor:
                params["cursor"] = cursor
            data = await self._request("GET", "/tasks/filter", params, (200,))
            raw.extend(data.get("results", []))
            cursor = data.get("next_cursor")
            if not cursor:
                break
        named = {str(r["project_id"]) for r in raw if r.get("project_id")}
        if named - self._projects.keys():
            # Ids the list doesn't name (another user's shared project) are remembered as
            # unnamed, so each fetch doesn't ask again.
            self._projects = {**dict.fromkeys(named, ""), **await self._project_names()}
        return [_parse(r, self._projects) for r in raw]

    async def _project_names(self) -> dict[str, str]:
        names: dict[str, str] = {}
        cursor: str | None = None
        while True:
            params = {"limit": "200", **({"cursor": cursor} if cursor else {})}
            data = await self._request("GET", "/projects", params, (200,))
            names.update({str(p["id"]): p.get("name", "") for p in data.get("results", [])})
            cursor = data.get("next_cursor")
            if not cursor:
                return names

    async def close(self, task_id: str) -> None:
        await self._request("POST", f"/tasks/{task_id}/close", None, (204,))
