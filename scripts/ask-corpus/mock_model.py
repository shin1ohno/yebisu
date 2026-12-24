"""Scripted local model for recording: Anthropic Messages and OpenAI Responses.

It answers from a script instead of a model. A reply is chosen from the call ids
already in the conversation, so retries and side requests cannot shift it.
Script: {"turns": [[block, ...], ...], "subs": {"<sub prompt>": turns}}.
"""

import http.server
import itertools
import json
import re
import threading
import time

ID = re.compile(r"(?:toolu|call)_([a-z0-9]+)_(\d+)_(\d+)$")

PLAN = re.compile(r"/home/dev/\.claude/plans/[\w-]+\.md")


def call_id(kind, thread, turn, index):
    return f"{kind}_{thread}_{turn}_{index}"


def as_script(block):
    """One nested tool call the way newer Codex models write it: JavaScript for the `exec` tool."""
    if block["name"] == "exec":
        return block["input"]
    value = json.dumps(block["input"], ensure_ascii=False)
    if block["name"] == "exec_command":
        return f"const r = await tools.exec_command({value});\ntext(`exit code ${{r.exit_code}}\\n${{r.output}}`);"
    if block["name"] == "apply_patch":
        return f"const patch = {value};\ntext(await tools.apply_patch(patch));"
    name = f"{block.get('namespace', '')}__{block['name']}".strip("_")
    return f"const r = await tools.{name}({value});\ntext(JSON.stringify(r));"


class Model:
    def __init__(self, port):
        self.lock = threading.Lock()
        self.ids = itertools.count(1)
        self.load({"turns": []})
        handler = type("Handler", (_Handler,), {"model": self})
        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", port), handler)
        self.server.daemon_threads = True
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def load(self, script):
        """Start a new session. Returns the list that will receive its requests."""
        with self.lock:
            self.script = script
            self.requests = []
            self.threads = {"m": script["turns"]}
            self.subs = {}
            for n, (prompt, turns) in enumerate(script.get("subs", {}).items()):
                self.threads[f"s{n}"] = turns
                self.subs[prompt] = f"s{n}"
            return self.requests

    def record(self, **fields):
        with self.lock:
            self.requests.append({"t": time.time(), **fields})

    def thread_of(self, text):
        return next((name for prompt, name in self.subs.items() if prompt in text), "m")

    def next_turn(self, ids, thread):
        seen = [int(m[2]) for m in map(ID.match, ids) if m and m[1] == thread]
        turn = max(seen, default=-1) + 1
        turns = self.threads[thread]
        if turn < len(turns):
            return turn, turns[turn]
        return turn, [{"type": "text", "text": self.script.get("final", "完了しました。")}]


def _text(content):
    if isinstance(content, str):
        return content
    return "\n".join(p.get("text", "") for p in content or [] if isinstance(p, dict))


class _Handler(http.server.BaseHTTPRequestHandler):
    model: Model
    protocol_version = "HTTP/1.0"

    def log_message(self, *args):
        pass

    def do_GET(self):
        self.model.record(kind="get", path=self.path)
        self._json({"data": [], "models": []} if "/models" in self.path else {}, 200 if "/models" in self.path else 404)

    do_HEAD = do_GET

    def do_POST(self):
        raw = self.rfile.read(int(self.headers.get("content-length", 0)))
        try:
            body = json.loads(raw)
        except ValueError:
            body = {}
        try:
            if "count_tokens" in self.path:
                self._json({"input_tokens": 1000})
            elif "/messages" in self.path:
                self._anthropic(body)
            elif "/responses" in self.path:
                self._openai(body)
            else:
                self.model.record(kind="other", path=self.path)
                self._json({}, 404)
        except (BrokenPipeError, ConnectionResetError):
            self.model.record(kind="client_gone", path=self.path)

    def _json(self, value, status=200):
        data = json.dumps(value).encode()
        self.send_response(status)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def _event(self, name, value):
        data = json.dumps(dict(value, type=name), ensure_ascii=False)
        self.wfile.write(f"event: {name}\ndata: {data}\n\n".encode())
        self.wfile.flush()

    # Anthropic Messages

    def _anthropic(self, body):
        model, messages = self.model, body.get("messages", [])
        tools = [t.get("name") for t in body.get("tools", [])]
        first = "\n".join(_text(m.get("content")) for m in messages[:3])
        blocks_in = [
            p for m in messages if isinstance(m.get("content"), list) for p in m["content"] if isinstance(p, dict)
        ]
        ids = [p["id"] for p in blocks_in if p.get("type") == "tool_use"]
        results = [p for p in blocks_in if p.get("type") == "tool_result"]
        thread = model.thread_of(first)
        scripted = "Bash" in tools or "Read" in tools or "Edit" in tools
        if scripted:
            turn, blocks = model.next_turn(ids, thread)
            if "Implement the following plan:" in first and thread == "m":
                # 2.1.x: an approved plan can start over with an empty context. The script ends here.
                turn, blocks = (
                    len(model.threads["m"]),
                    [{"type": "text", "text": model.script.get("final", "完了しました。")}],
                )
            last = messages[-1] if messages else {}
            model.record(
                kind="model",
                thread=thread,
                turn=turn,
                results=results,
                tail=_text(last.get("content"))[-2000:],
                tools=len(tools),
            )
            if turn == 0 and thread == "m":
                model.script["first_request"] = body
        else:
            system = _text(body.get("system"))
            ask = _text(messages[-1].get("content")) if messages else ""
            blocks = [{"type": "text", "text": self._side(system, ask, body)}]
            model.record(kind="side", system=system[:300], ask=ask[-600:], reply=blocks[0]["text"])
        time.sleep(model.script.get("think", 0))
        turn_id = turn if scripted else 0
        out = []
        if scripted and "{PLAN_FILE}" in json.dumps(blocks):
            # The CLI names the plan file in its own messages; use that name.
            named = PLAN.findall(json.dumps(messages) + json.dumps(body.get("system", "")))
            blocks = json.loads(
                json.dumps(blocks).replace("{PLAN_FILE}", named[-1] if named else "/home/dev/.claude/plans/plan.md")
            )
        for i, b in enumerate(blocks):
            if b["type"] == "text":
                out.append({"type": "text", "text": b["text"]})
            else:
                out.append(
                    {
                        "type": "tool_use",
                        "id": call_id("toolu", thread, turn_id, i),
                        "name": b["name"],
                        "input": b["input"],
                    }
                )
        stop = "tool_use" if any(b["type"] == "tool_use" for b in out) else "end_turn"
        head = {
            "id": f"msg_{next(model.ids):06d}",
            "type": "message",
            "role": "assistant",
            "model": body.get("model", "x"),
        }
        if not body.get("stream"):
            self._json(
                dict(
                    head,
                    content=out,
                    stop_reason=stop,
                    stop_sequence=None,
                    usage={"input_tokens": 900, "output_tokens": 60},
                )
            )
            return
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.end_headers()
        usage = {"input_tokens": 900, "output_tokens": 1}
        self._event(
            "message_start", {"message": dict(head, content=[], stop_reason=None, stop_sequence=None, usage=usage)}
        )
        for i, b in enumerate(out):
            if b["type"] == "text":
                start, delta = {"type": "text", "text": ""}, {"type": "text_delta", "text": b["text"]}
            else:
                start = dict(b, input={})
                delta = {"type": "input_json_delta", "partial_json": json.dumps(b["input"], ensure_ascii=False)}
            self._event("content_block_start", {"index": i, "content_block": start})
            self._event("content_block_delta", {"index": i, "delta": delta})
            self._event("content_block_stop", {"index": i})
        self._event(
            "message_delta", {"delta": {"stop_reason": stop, "stop_sequence": None}, "usage": {"output_tokens": 60}}
        )
        self._event("message_stop", {})

    def _side(self, system, ask, body):
        """Small helper requests: title, command prefix, page summary."""
        text = system + "\n" + ask
        if "command_injection_detected" in text or "prefix" in text and "Command:" in text:
            command = ask.rsplit("Command:", 1)[-1].strip().splitlines()[0]
            words = command.split()
            return (
                " ".join(words[:2])
                if len(words) > 1 and not words[1].startswith("-")
                else (words[0] if words else "none")
            )
        if "title" in text.lower():
            return json.dumps(
                {"title": self.model.script.get("title", "Coding session"), "isNewTopic": True}, ensure_ascii=False
            )
        return "OK"

    # OpenAI Responses

    def _openai(self, body):
        model, items = self.model, body.get("input", [])
        model.last_body = body
        offered = body.get("tools") or [
            t for i in items if i.get("type") == "additional_tools" for t in i.get("tools", [])
        ]
        tools = [t.get("name") or t.get("type") for t in offered]
        ids = [i.get("call_id") or "" for i in items if str(i.get("type", "")).endswith("_call")]
        results = [i for i in items if str(i.get("type", "")).endswith("_call_output")]
        texts = [_text(i.get("content")) for i in items if i.get("type", "message") == "message"]
        prompt = self.model.script.get("prompt", "")
        thread = model.thread_of("\n".join(texts))
        titling = bool(texts) and "Generate a concise, single-line task title" in texts[-1]
        last = [b for b in (model.threads["m"] or [[]])[-1] if b.get("name") == "proposed_plan"]
        after = next(
            (
                _text(i.get("content"))
                for i in reversed(items)
                if i.get("role") == "assistant" and "<proposed_plan>" in _text(i.get("content"))
            ),
            None,
        )
        if last and after is not None and not titling and texts[-1] != after:
            # The owner answered the plan with a message of its own, not with a tool result.
            ident = call_id("call", "m", len(model.threads["m"]) - 1, len(model.threads["m"][-1]) - 1)
            word = (
                "plan implemented"
                if "Implement the plan" in texts[-1] or "implement" in texts[-1].lower()
                else "plan not implemented"
            )
            turn, blocks = (
                len(model.threads["m"]),
                [{"type": "text", "text": model.script.get("final", "完了しました。")}],
            )
            model.record(
                kind="model",
                thread="m",
                turn=turn,
                results=[*results, {"call_id": ident, "output": f"{word}: {texts[-1][:300]}"}],
                tail=texts[-1][-2000:],
                tools=len(tools),
            )
        elif tools and not titling and (any(prompt in t for t in texts) or thread != "m"):
            turn, blocks = model.next_turn(ids, thread)
            model.record(
                kind="model",
                thread=thread,
                turn=turn,
                results=results,
                tail=(texts or [""])[-1][-2000:],
                tools=len(tools),
            )
            if turn == 0 and thread == "m":
                model.script["first_request"] = body
        else:
            turn, blocks = (
                0,
                [
                    {
                        "type": "text",
                        "text": json.dumps({"title": model.script.get("title", "Coding session")}, ensure_ascii=False),
                    }
                ],
            )
            model.record(
                kind="side",
                system=str(body.get("instructions"))[:300],
                ask="\n".join(texts)[-600:],
                reply=blocks[0]["text"],
            )
        time.sleep(model.script.get("think", 0))
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.end_headers()
        rid = f"resp_{next(model.ids):06d}"
        self._event("response.created", {"response": {"id": rid}})
        for i, b in enumerate(blocks):
            cid = call_id("call", thread, turn, i)
            if b.get("name") == "proposed_plan":
                b = {"type": "text", "text": f"<proposed_plan>\n{b['input']['plan'].strip()}\n</proposed_plan>"}
            if b["type"] == "text":
                item = {
                    "type": "message",
                    "role": "assistant",
                    "id": f"m{next(model.ids)}",
                    "content": [{"type": "output_text", "text": b["text"]}],
                }
            elif model.script.get("code_mode") and not b.get("direct"):
                item = {
                    "type": "custom_tool_call",
                    "id": f"ctc_{next(model.ids)}",
                    "name": "exec",
                    "call_id": cid,
                    "input": as_script(b),
                }
            elif b["type"] == "custom":
                item = {
                    "type": "custom_tool_call",
                    "id": f"ctc_{next(model.ids)}",
                    "name": b["name"],
                    "call_id": cid,
                    "input": b["input"],
                }
            else:
                item = {
                    "type": "function_call",
                    "id": f"fc_{next(model.ids)}",
                    "name": b["name"],
                    "call_id": cid,
                    "arguments": json.dumps(b["input"], ensure_ascii=False),
                }
                if "namespace" in b:
                    item["namespace"] = b["namespace"]
            self._event("response.output_item.done", {"output_index": i, "item": item})
        usage = {
            "input_tokens": 900,
            "output_tokens": 60,
            "total_tokens": 960,
            "input_tokens_details": None,
            "output_tokens_details": None,
        }
        self._event("response.completed", {"response": {"id": rid, "usage": usage}})
