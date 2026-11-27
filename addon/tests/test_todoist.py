"""Todoist client tests against an aiohttp server standing in for Todoist."""

from datetime import date, datetime

import aiohttp
import pytest

from faketodoist import FakeTodoist, _task
from inkdash_bridge.todoist import (
    TodoistError,
    Todoist,
    TodoTask,
    order_today,
    tasks_piece,
)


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
    today = date(2026, 11, 27)
    tasks = [TodoTask("1", "Milk", None, 0, 0),
             TodoTask("2", "Bread", date(2026, 11, 27), 0, 0),
             TodoTask("3", "Eggs", date(2026, 11, 12), 0, 0)]
    assert tasks_piece(tasks, today) == [
        {"id": "1", "title": "Milk", "done": False, "due": None, "overdue": False},
        {"id": "2", "title": "Bread", "done": False, "due": "2026-11-27", "overdue": False},
        {"id": "3", "title": "Eggs", "done": False, "due": "2026-11-12", "overdue": True},
    ]


async def test_tasks_carry_project_labels_priority_and_more():
    async with FakeTodoist() as fake:
        fake.projects = [{"id": "p1", "name": "Home"}, {"id": "p2", "name": "Errands"}]
        fake.pages = {None: {"results": [
            {**_task("1", "Chill the cider", "2026-11-26T15:30:00"), "project_id": "p1", "labels": ["party"],
             "priority": 4, "description": "  The cold\n one ", "deadline": {"date": "2026-11-27"}},
            {**_task("2", "Water plants"), "project_id": "p2", "priority": 1,
             "due": {"date": "2026-11-26", "string": "every day", "is_recurring": True}},
        ], "next_cursor": None}}
        todoist = Todoist("tok", base=fake.base)
        try:
            first = await todoist.fetch(date(2026, 11, 26))
            again = await todoist.fetch(date(2026, 11, 26))
        finally:
            await todoist.aclose()
    cider, water = first
    assert (cider.project, cider.labels, cider.priority) == ("Home", ("party",), 4)
    assert cider.description == "The cold one"
    assert cider.due_at == datetime(2026, 11, 26, 15, 30) and cider.deadline == date(2026, 11, 27)
    assert cider.repeats is None
    assert (water.project, water.repeats, water.due_at) == ("Errands", "every day", None)
    assert [r[1] for r in fake.requests].count("/projects") == 1        # names cached across fetches
    assert again == first
