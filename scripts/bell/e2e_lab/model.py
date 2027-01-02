"""Scripted stand-in for the Anthropic Messages API.

It never forwards anything. A *script* is a named list of steps; one step is
the content of one assistant message. A prompt selects a script by containing
the marker ``lab:NAME``. The step to play is derived from the request alone
(number of assistant messages after the marker), so any number of sessions and
retries can share one server.

Every ``tool_result`` is recorded word for word, once per ``tool_use_id``: that
record says what the agent really received. Tool ids are made from the script:
``toolu_lab_<script>_<step>_<index>``.
"""

from __future__ import annotations

import json
import re
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import Any, Callable

MARKER = re.compile(r"lab:([A-Za-z0-9-]+)")
MAX_BODY = 32 * 1024 * 1024
Json = dict[str, Any]
Step = Any  # a block, a list of blocks, or a callable(request) that returns one


def text(value: str) -> Json:
    return {"type": "text", "text": value}


def tool(name: str, tool_input: Json) -> Json:
    return {"type": "tool_use", "name": name, "input": tool_input}


def write_plan(plan: str) -> Callable[[Json], Json]:
    """A step that writes the plan to the file which plan mode names in the request."""
    def step(body: Json) -> Json:
        found = re.findall(r"/[^\s\"\\`]+/plans/[\w.-]+?\.md", json.dumps(body, ensure_ascii=False))
        return tool("Write", {"file_path": found[-1] if found else "/nonexistent/plan.md", "content": plan})
    return step


def tool_id(script: str, step: int, index: int = 0) -> str:
    return f"toolu_lab_{script}_{step}_{index}"


def blocks_of(content: Any) -> list[Json]:
    if isinstance(content, str):
        return [text(content)]
    return [block for block in content or [] if isinstance(block, dict)]


def plain(content: Any) -> str:
    """The text of a tool result, which is a string or a list of blocks."""
    return "\n".join(block.get("text", "") for block in blocks_of(content) if block.get("type") == "text")


def locate(messages: list[Json]) -> tuple[str, int] | None:
    """Script name and step of a request; ``None`` when it carries no marker."""
    for at in range(len(messages) - 1, -1, -1):
        if messages[at].get("role") != "user":
            continue
        for block in reversed(blocks_of(messages[at].get("content"))):
            found = MARKER.findall(block.get("text", "")) if block.get("type") == "text" else None
            if found:
                return found[-1], sum(m.get("role") == "assistant" for m in messages[at + 1:])
    return None


class Model:
    """In-process server. It accepts the dummy key only: any other credential
    means that the isolation failed, and is recorded without its value."""

    def __init__(self, key: str, on_event: Callable[[Json], None] = lambda _: None):
        self.key, self.on_event = key, on_event
        self.scripts: dict[str, list[Step]] = {}
        self.results: dict[str, Json] = {}
        self.sent: dict[str, int] = {}
        self.foreign = 0
        self.changed = threading.Condition()
        handler = type("Handler", (_Handler,), {"model": self})
        self.httpd = ThreadingHTTPServer(("127.0.0.1", 0), handler)
        self.httpd.daemon_threads = True
        self.url = f"http://127.0.0.1:{self.httpd.server_address[1]}"
        threading.Thread(target=self.httpd.serve_forever, daemon=True).start()

    def close(self) -> None:
        self.httpd.shutdown()
        self.httpd.server_close()

    def script(self, name: str, *steps: Step) -> None:
        if name in self.scripts:
            raise ValueError(f"the script {name} exists: its tool ids would repeat")
        self.scripts[name] = list(steps)

    def wait(self, seen: dict[str, Any], ident: str, timeout: float) -> Any:
        with self.changed:
            self.changed.wait_for(lambda: ident in seen, timeout)
            return seen.get(ident)

    def wait_result(self, ident: str, timeout: float = 15.0) -> Json | None:
        """What the agent reported for one tool call: ``t`` (ns), ``text``, ``is_error``."""
        return self.wait(self.results, ident, timeout)

    def wait_sent(self, ident: str, timeout: float = 15.0) -> int | None:
        """When the message with this tool call had left completely (ns)."""
        return self.wait(self.sent, ident, timeout)

    def note(self, messages: list[Json], when: int) -> None:
        for message in messages:
            for block in blocks_of(message.get("content")) if message.get("role") == "user" else ():
                ident = block.get("tool_use_id", "")
                if block.get("type") != "tool_result" or ident in self.results:
                    continue
                result = {"t": when, "id": ident, "text": plain(block.get("content")),
                          "is_error": bool(block.get("is_error"))}
                with self.changed:
                    self.results[ident] = result
                    self.changed.notify_all()
                self.on_event({"ev": "tool_result", **result})

    def step(self, name: str, index: int, body: Json) -> list[Json]:
        steps = self.scripts.get(name, [])
        chosen = steps[index] if index < len(steps) else text(f"finished {name}")
        if callable(chosen):
            chosen = chosen(body)
        chosen = chosen if isinstance(chosen, list) else [chosen]
        return [{**block, "id": tool_id(name, index, at)} if block["type"] == "tool_use" else block
                for at, block in enumerate(chosen)]


class _Handler(BaseHTTPRequestHandler):
    model: Model
    protocol_version = "HTTP/1.1"
    disable_nagle_algorithm = True

    def log_message(self, *_: Any) -> None:
        return

    def _json(self, status: int, body: Json) -> None:
        data = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(data)

    def _refuse(self, status: int, kind: str) -> None:
        self._json(status, {"type": "error", "error": {"type": kind, "message": "mock"}})

    def do_HEAD(self) -> None:
        self._json(200, {})

    def do_GET(self) -> None:
        self._refuse(404, "not_found_error")

    def do_POST(self) -> None:
        arrived, model = time.time_ns(), self.model
        length = int(self.headers.get("content-length") or 0)
        if length > MAX_BODY:
            self.close_connection = True
            return self._refuse(413, "request_too_large")
        raw = self.rfile.read(length)
        path = self.path.split("?")[0]
        if self.headers.get("x-api-key") != model.key or self.headers.get("authorization"):
            model.foreign += 1
            model.on_event({"ev": "FOREIGN_CREDENTIAL", "t": arrived})
            return self._refuse(401, "authentication_error")
        if path.endswith("/count_tokens"):
            return self._json(200, {"input_tokens": 1000})
        if not path.endswith("/messages"):
            return self._refuse(404, "not_found_error")
        body = json.loads(raw)
        messages = body.get("messages", [])
        model.note(messages, arrived)
        where = locate(messages) if body.get("tools") else None
        blocks = model.step(*where, body) if where else [text("ok")]
        stop = "tool_use" if any(b["type"] == "tool_use" for b in blocks) else "end_turn"
        try:
            if body.get("stream"):
                self._stream(body.get("model", "mock"), blocks, stop)
            else:
                self._json(200, _message(body.get("model", "mock"), blocks, stop))
        except (BrokenPipeError, ConnectionResetError):
            return
        when = time.time_ns()
        with model.changed:
            model.sent.update((block["id"], when) for block in blocks if "id" in block)
            model.changed.notify_all()

    def _stream(self, name: str, blocks: list[Json], stop: str) -> None:
        self.send_response(200)
        for header, value in (("content-type", "text/event-stream"), ("cache-control", "no-cache"),
                              ("transfer-encoding", "chunked")):
            self.send_header(header, value)
        self.end_headers()
        self._event("message_start", {"message": _message(name, [], None)})
        for index, block in enumerate(blocks):
            if block["type"] == "text":
                empty, delta = text(""), {"type": "text_delta", "text": block["text"]}
            else:
                empty = {**block, "input": {}}
                delta = {"type": "input_json_delta", "partial_json": json.dumps(block["input"], ensure_ascii=False)}
            self._event("content_block_start", {"index": index, "content_block": empty})
            self._event("content_block_delta", {"index": index, "delta": delta})
            self._event("content_block_stop", {"index": index})
        self._event("message_delta", {"delta": {"stop_reason": stop, "stop_sequence": None},
                                      "usage": {"output_tokens": 20}})
        self._event("message_stop", {})
        self.wfile.write(b"0\r\n\r\n")
        self.wfile.flush()

    def _event(self, name: str, fields: Json) -> None:
        data = f"event: {name}\ndata: {json.dumps({'type': name, **fields}, ensure_ascii=False)}\n\n".encode()
        self.wfile.write(f"{len(data):x}\r\n".encode() + data + b"\r\n")
        self.wfile.flush()


def _message(name: str, blocks: list[Json], stop: str | None) -> Json:
    return {"id": f"msg_lab_{time.time_ns():x}", "type": "message", "role": "assistant", "model": name,
            "content": blocks, "stop_reason": stop, "stop_sequence": None,
            "usage": {"input_tokens": 100, "output_tokens": 1,
                      "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0}}
