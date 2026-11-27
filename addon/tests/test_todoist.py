"""Todoist client tests against an aiohttp server standing in for Todoist."""

from datetime import date

import aiohttp
import pytest
from aiohttp import web
from aiohttp.test_utils import TestServer

from inkdash_bridge.todoist import (
    TodoistError,
    Todoist,
    TodoTask,
    order_today,
    tasks_piece,
)


def _task(id, content="t", due=None, day_order=0, child_order=0):
    return {
        "id": id,
        "content": content,
        "due": None if due is None else {"date": due},
        "day_order": day_order,
        "child_order": child_order,
    }


class FakeTodoist:
    def __init__(self):
        self.requests = []  # (method, path, query dict, headers)
        self.pages = {None: {"results": [], "next_cursor": None}}
        self.status = 200
        self.server = None

    async def _handle(self, request):
        self.requests.append((request.method, request.path, dict(request.query), dict(request.headers)))
        if self.status != 200 and not (request.method == "POST" and self.status == 204):
            return web.Response(status=self.status, text="nope")
        if request.method == "POST":
            return web.Response(status=204)
        return web.json_response(self.pages[request.query.get("cursor")])

    async def __aenter__(self):
        app = web.Application()
        app.router.add_get("/tasks/filter", self._handle)
        app.router.add_post("/tasks/{id}/close", self._handle)
        self.server = TestServer(app, host="127.0.0.1", port=0)
        await self.server.start_server()
        self.base = f"http://127.0.0.1:{self.server.port}"
        return self

    async def __aexit__(self, *exc):
        await self.server.close()


async def test_fetch_follows_cursor():
    async with FakeTodoist() as fake:
        fake.pages = {
            None: {"results": [_task("1", "a", "2026-11-26")], "next_cursor": "abc"},
            "abc": {"results": [_task("2", "b")], "next_cursor": None},
        }
        async with aiohttp.ClientSession() as session:
            tasks = await Todoist("tok", base=fake.base, session=session).fetch(date(2026, 11, 26))
        assert [t.id for t in tasks] == ["1", "2"]
        assert tasks[0].title == "a"
        assert tasks[0].due == date(2026, 11, 26)
        assert tasks[1].due is None
        assert len(fake.requests) == 2
        assert fake.requests[0][2] == {"query": "today | overdue", "limit": "200"}
        assert fake.requests[1][2]["cursor"] == "abc"


async def test_bearer_header():
    async with FakeTodoist() as fake:
        todoist = Todoist("sekret", base=fake.base)
        try:
            await todoist.fetch(date(2026, 11, 26))
        finally:
            await todoist.aclose()
        assert fake.requests[0][3]["Authorization"] == "Bearer sekret"


def test_order_overdue_first():
    today = date(2026, 11, 26)
    mk = lambda id, due, d, c: TodoTask(id, id, due, d, c)  # noqa: E731
    tasks = [
        mk("today2", today, 2, 0),
        mk("none1", None, 1, 5),
        mk("old_b", date(2026, 11, 25), 0, 0),
        mk("old_a", date(2026, 11, 20), 9, 9),
        mk("today1", today, 1, 0),
        mk("old_b2", date(2026, 11, 25), 0, 1),
    ]
    got = [t.id for t in order_today(tasks, today)]
    assert got == ["old_a", "old_b", "old_b2", "today1", "none1", "today2"]


async def test_close_posts():
    async with FakeTodoist() as fake:
        fake.status = 204
        todoist = Todoist("tok", base=fake.base)
        try:
            await todoist.close("6Xg2")
        finally:
            await todoist.aclose()
        method, path, _, headers = fake.requests[0]
        assert (method, path) == ("POST", "/tasks/6Xg2/close")
        assert headers["Authorization"] == "Bearer tok"


@pytest.mark.parametrize("status", [401, 429, 500])
async def test_errors_raise(status):
    async with FakeTodoist() as fake:
        fake.status = status
        todoist = Todoist("tok", base=fake.base)
        try:
            with pytest.raises(TodoistError) as e:
                await todoist.fetch(date(2026, 11, 26))
            assert e.value.status == status
            assert str(e.value) == f"Todoist: {status}"
            with pytest.raises(TodoistError) as e:
                await todoist.close("1")
            assert e.value.status == status
        finally:
            await todoist.aclose()


async def test_network_error_has_no_status():
    todoist = Todoist("tok", base="http://127.0.0.1:1")
    try:
        with pytest.raises(TodoistError) as e:
            await todoist.fetch(date(2026, 11, 26))
        assert e.value.status is None
        assert "tok" not in str(e.value)
    finally:
        await todoist.aclose()


async def test_due_datetime_parsed():
    async with FakeTodoist() as fake:
        fake.pages = {
            None: {
                "results": [
                    _task("1", due="2026-11-25T09:30:00"),
                    _task("2", due="2026-11-24T09:30:00Z"),
                ],
                "next_cursor": None,
            }
        }
        todoist = Todoist("tok", base=fake.base)
        try:
            tasks = await todoist.fetch(date(2026, 11, 26))
        finally:
            await todoist.aclose()
        assert [t.due for t in tasks] == [date(2026, 11, 25), date(2026, 11, 24)]


async def test_missing_orders_default_zero():
    async with FakeTodoist() as fake:
        fake.pages = {None: {"results": [{"id": "1", "content": "x", "due": None}], "next_cursor": None}}
        todoist = Todoist("tok", base=fake.base)
        try:
            (t,) = await todoist.fetch(date(2026, 11, 26))
        finally:
            await todoist.aclose()
        assert (t.day_order, t.child_order) == (0, 0)


def test_tasks_piece():
    t = TodoTask("1", "Milk", None, 0, 0)
    assert tasks_piece([t]) == [{"id": "1", "title": "Milk", "done": False}]
