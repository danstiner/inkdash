"""A fake Todoist API server for tests."""

from aiohttp import web
from aiohttp.test_utils import TestServer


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
        self.projects = []  # GET /projects, one page
        self.status = 200
        self.server = None

    async def _handle(self, request):
        self.requests.append((request.method, request.path, dict(request.query), dict(request.headers)))
        if self.status != 200 and not (request.method == "POST" and self.status == 204):
            return web.Response(status=self.status, text="nope")
        if request.method == "POST":
            return web.Response(status=204)
        if request.path == "/projects":
            return web.json_response({"results": self.projects, "next_cursor": None})
        return web.json_response(self.pages[request.query.get("cursor")])

    async def __aenter__(self):
        app = web.Application()
        app.router.add_get("/tasks/filter", self._handle)
        app.router.add_get("/projects", self._handle)
        app.router.add_post("/tasks/{id}/close", self._handle)
        self.server = TestServer(app, host="127.0.0.1", port=0)
        await self.server.start_server()
        self.base = f"http://127.0.0.1:{self.server.port}"
        return self

    async def __aexit__(self, *exc):
        await self.server.close()
