#!/usr/bin/env python3
"""A model endpoint that is not a model.

One loopback server speaks the parts of the Anthropic Messages API and of the
OpenAI Responses API that Claude Code and Codex use, and streams a fixed text
slowly, so that output arrives while somebody types. It never calls anything
else. It also accepts HTTP proxy requests only to refuse and log them: the
programs get it as HTTPS_PROXY, so the log shows every host they tried.

Settings (environment):
  MOCK_HOST=127.0.0.1  MOCK_PORT=0 (0: any free port)
  MOCK_PORT_FILE=path  file that receives the URL once it listens
  MOCK_LOG=path        one JSON line per request: no headers, no bodies, and of the
                       key only whether it was the dummy one
  MOCK_TPS=30          tokens per second (0: as fast as possible)
  MOCK_TOKENS=320      tokens per answer
  MOCK_DELAY_MS=600    silence before the first token
  MOCK_JITTER=0.4      each gap varies by this share, from MOCK_SEED
  MOCK_SEED=1
  MOCK_MODE=normal     or "long": 4,000 tokens whatever MOCK_TOKENS says
  MOCK_LANG=mixed      en, ja or mixed
  MOCK_TOOL=command    ends every answer to a person by asking to run this shell
                       command, so that the program asks for permission
"""

import itertools
import json
import os
import random
import re
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

EN = [
    "The renderer keeps two copies of the screen: the one the server confirmed "
    "and the one the person sees. Every key press changes only the second copy, "
    "and every message from the server changes the first and then rebuilds the "
    "second from it.\n\n",
    "There are three cases worth separating:\n\n"
    "- the guess was right, so nothing on the screen moves;\n"
    "- the guess was wrong, so exactly the wrong cells are drawn again;\n"
    "- the guess was never answered, so it expires and is taken back.\n\n",
    "```python\ndef confirm(screen, guess):\n    for cell in guess.cells:\n"
    "        if screen[cell.row][cell.column] != cell.text:\n"
    "            return False\n    return True\n```\n\n",
    "Keep the check cheap. It runs once for each frame, on the thread that also "
    "draws, and a slow check would cost more than the guess can win back.\n\n",
    "A narrow window is the hard case. The input box wraps at a different column "
    "from the terminal, and a word that no longer fits moves to the next line as "
    "a whole.\n\n",
]
JA = [
    "画面は二枚あります。一枚はサーバーが確定した画面で、もう一枚は利用者が見ている"
    "画面です。打鍵は二枚目だけを変え、サーバーからの通知は一枚目を変えます。\n\n",
    "確認する点は次の三つです。\n\n- 予測が当たった場合、画面は動きません。\n"
    "- 外れた場合、違う文字だけを描き直します。\n- 返事が来ない場合、予測を取り消します。\n\n",
    "全角文字は二桁を使います。右端に一桁しか残っていないとき、文字は次の行へ移り、"
    "右端の一桁は空白のまま残ります。\n\n",
]
SHORT_TITLE = "Typing lab session"
SUGGESTION = "run the tests and show me the failures"


def setting(name, default, kind=str):
    value = os.environ.get(name, "")
    return kind(value) if value else default


TPS = setting("MOCK_TPS", 30.0, float)
TOKENS = setting("MOCK_TOKENS", 320, int)
DELAY = setting("MOCK_DELAY_MS", 600.0, float) / 1000
JITTER = setting("MOCK_JITTER", 0.4, float)
SEED = setting("MOCK_SEED", 1, int)
LANG = setting("MOCK_LANG", "mixed")
if setting("MOCK_MODE", "normal") == "long":
    TOKENS = 4000
LOG = setting("MOCK_LOG", "")
TOOL = setting("MOCK_TOOL", "")

serial = itertools.count(1)
log_lock = threading.Lock()


def note(**fields):
    if not LOG:
        return
    line = json.dumps({"t": round(time.time(), 3), **fields}, ensure_ascii=False)
    with log_lock, open(LOG, "a", encoding="utf-8") as out:
        out.write(line + "\n")


def tokens(turn):
    """The answer of one turn, cut the way a tokenizer would cut it."""
    parts = {"en": EN, "ja": JA}.get(LANG)
    if parts is None:
        parts = [EN[0], JA[0], EN[1], JA[2], EN[2], EN[3], JA[1], EN[4]]
    pieces = []
    for index in itertools.count(turn - 1):
        text = parts[index % len(parts)]
        pieces += re.findall(r"\n+|\s?[A-Za-z_]{1,7}|\s?[0-9]+|[぀-鿿]{1,2}|\s*\S|\s+", text)
        if len(pieces) >= TOKENS:
            return pieces[:TOKENS]


def paced(turn):
    random_gap = random.Random(SEED * 1000 + turn)
    time.sleep(DELAY)
    due = time.monotonic()
    for piece in tokens(turn):
        yield piece
        if TPS > 0:
            due += (1 + JITTER * random_gap.uniform(-1, 1)) / TPS
            time.sleep(max(0.0, due - time.monotonic()))


def shell_call(body):
    """Name and arguments of the program's own tool for shell commands."""
    if not TOOL:
        return None
    for tool in body.get("tools") or []:
        name = tool.get("name") or ""
        if name == "Bash":
            return name, {"command": TOOL, "description": "Run it"}
        if name in ("exec_command", "shell_command", "shell"):
            command = {"exec_command": "cmd"}.get(name, "command")
            value = ["bash", "-lc", TOOL] if name == "shell" else TOOL
            why = {"sandbox_permissions": "require_escalated", "justification": "Run it?"}
            return name, {command: value, **why}
    return None


def flat(value):
    """Every string inside a request body, to recognise side requests."""
    if isinstance(value, str):
        return value
    if isinstance(value, dict):
        return "\n".join(flat(item) for item in value.values())
    if isinstance(value, list):
        return "\n".join(flat(item) for item in value)
    return ""


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "typing-lab-mock"

    def log_message(self, *_):
        pass

    # Plumbing

    def body(self):
        length = int(self.headers.get("content-length") or 0)
        raw = self.rfile.read(length) if length else b""
        try:
            return json.loads(raw) if raw else {}
        except ValueError:
            return {}

    def auth(self):
        """Which kind of key arrived; never the key."""
        key = self.headers.get("x-api-key") or self.headers.get("authorization")
        if not key:
            return "none"
        return "dummy" if "typing-lab-not-a-real-key" in key else "UNEXPECTED"

    def reply(self, value, status=200):
        data = json.dumps(value, ensure_ascii=False).encode()
        self.send_response(status)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(data)

    def start_stream(self):
        self.send_response(200)
        self.send_header("content-type", "text/event-stream; charset=utf-8")
        self.send_header("cache-control", "no-cache")
        self.send_header("transfer-encoding", "chunked")
        self.end_headers()

    def event(self, kind, value):
        data = json.dumps({"type": kind, **value}, ensure_ascii=False)
        chunk = f"event: {kind}\ndata: {data}\n\n".encode()
        self.wfile.write(b"%x\r\n%s\r\n" % (len(chunk), chunk))
        self.wfile.flush()

    def end_stream(self):
        self.wfile.write(b"0\r\n\r\n")
        self.wfile.flush()

    def guarded(self, work):
        """A program that is interrupted or killed drops its connection."""
        try:
            work()
        except (BrokenPipeError, ConnectionResetError):
            self.close_connection = True

    def refused(self):
        """A proxy request: some program wanted the real network."""
        note(refused=self.command, target=self.path.split("?")[0])
        self.reply({"error": "typing-lab: no network here"}, 403)
        self.close_connection = True

    def ask_login(self):
        """What a private repository answers, so that git asks for a login."""
        self.send_response(401)
        self.send_header("www-authenticate", 'Basic realm="typing-lab"')
        self.send_header("content-length", "0")
        self.end_headers()

    # Routes

    def do_CONNECT(self):
        self.guarded(self.refused)

    def do_HEAD(self):
        self.do_GET()

    def do_PUT(self):
        self.do_POST()

    def do_GET(self):
        if self.path.startswith("http://"):
            return self.guarded(self.refused)
        path = self.path.split("?")[0]
        note(get=path)
        if path.startswith("/git/"):
            return self.guarded(self.ask_login)
        if path.endswith("/models"):
            names = ["claude-sonnet-4-5", "claude-opus-4-5", "gpt-5-codex"]
            models = [{"id": n, "object": "model", "type": "model"} for n in names]
            return self.guarded(lambda: self.reply({"object": "list", "data": models}))
        return self.guarded(lambda: self.reply({}))

    def do_POST(self):
        if self.path.startswith("http://"):
            return self.guarded(self.refused)
        path = self.path.split("?")[0]
        body = self.body()
        if path.endswith("/messages/count_tokens"):
            note(post=path)
            return self.guarded(lambda: self.reply({"input_tokens": 100}))
        if path.endswith("/messages"):
            return self.guarded(lambda: self.anthropic_messages(path, body))
        if path.endswith("/responses"):
            return self.guarded(lambda: self.openai_responses(path, body))
        note(post=path)
        return self.guarded(lambda: self.reply({}))

    # Anthropic Messages

    def anthropic_messages(self, path, body):
        config = body.get("output_config") or {}
        schema = config.get("format") or body.get("output_format")
        last = flat([item.get("content") for item in (body.get("messages") or [])[-2:]])
        short = None
        if schema:
            short = json.dumps({"title": SHORT_TITLE, "isNewTopic": False})
        elif re.search(r"^Warmup$", last, re.MULTILINE):
            short = "Ready."
        elif "[SUGGESTION MODE" in last:
            short = SUGGESTION
        elif not body.get("tools") or body.get("max_tokens", 2) <= 1:
            short = SHORT_TITLE
        turn = next(serial) if short is None else 0
        kind = "answer" if short is None else "side"
        note(post=path, kind=kind, auth=self.auth(), model=body.get("model"))
        message = {
            "id": f"msg_lab{time.time_ns()}",
            "type": "message",
            "role": "assistant",
            "model": body.get("model") or "mock",
            "content": [],
            "stop_reason": None,
            "stop_sequence": None,
            "usage": {"input_tokens": 100, "output_tokens": 1},
        }
        if not body.get("stream"):
            text = short if short is not None else "".join(tokens(turn))
            message["content"] = [{"type": "text", "text": text}]
            message["stop_reason"] = "end_turn"
            return self.reply(message)
        self.start_stream()
        self.event("message_start", {"message": message})
        block = {"index": 0, "content_block": {"type": "text", "text": ""}}
        self.event("content_block_start", block)
        self.event("ping", {})
        count = 0
        for piece in [short] if short is not None else paced(turn):
            count += 1
            delta = {"type": "text_delta", "text": piece}
            self.event("content_block_delta", {"index": 0, "delta": delta})
        self.event("content_block_stop", {"index": 0})
        end = {"stop_reason": "end_turn", "stop_sequence": None}
        content = ((body.get("messages") or [{}])[-1]).get("content")
        answered = isinstance(content, list) and any(
            isinstance(item, dict) and item.get("type") == "tool_result" for item in content)
        call = None if short is not None or answered else shell_call(body)
        if call:
            block = {"type": "tool_use", "id": f"toolu_lab{turn}", "name": call[0], "input": {}}
            self.event("content_block_start", {"index": 1, "content_block": block})
            delta = {"type": "input_json_delta", "partial_json": json.dumps(call[1])}
            self.event("content_block_delta", {"index": 1, "delta": delta})
            self.event("content_block_stop", {"index": 1})
            end["stop_reason"] = "tool_use"
        self.event("message_delta", {"delta": end, "usage": {"output_tokens": count}})
        self.event("message_stop", {})
        self.end_stream()
        note(done=path, kind=kind, tokens=count)

    # OpenAI Responses

    def openai_responses(self, path, body):
        short = None
        if (body.get("text") or {}).get("format"):
            short = json.dumps({"title": SHORT_TITLE})
        turn = next(serial) if short is None else 0
        kind = "answer" if short is None else "side"
        note(post=path, kind=kind, auth=self.auth(), model=body.get("model"))
        response = {"id": f"resp_lab{time.time_ns()}", "object": "response"}
        response |= {"model": body.get("model"), "status": "in_progress", "output": []}
        item = {"id": "msg_lab", "type": "message", "role": "assistant"}
        item |= {"status": "in_progress", "content": []}
        where = {"item_id": "msg_lab", "output_index": 0, "content_index": 0}
        pieces = [short] if short is not None else paced(turn)
        if not body.get("stream"):
            whole = "".join(pieces)
            item |= {"status": "completed", "content": [{"type": "output_text", "text": whole}]}
            return self.reply(response | {"status": "completed", "output": [item]})
        self.start_stream()
        self.event("response.created", {"response": response})
        self.event("response.output_item.added", {"output_index": 0, "item": item})
        part = {"type": "output_text", "text": "", "annotations": []}
        self.event("response.content_part.added", where | {"part": part})
        said = []
        for piece in pieces:
            said.append(piece)
            self.event("response.output_text.delta", where | {"delta": piece})
        part = part | {"text": "".join(said)}
        self.event("response.output_text.done", where | {"text": part["text"]})
        self.event("response.content_part.done", where | {"part": part})
        item |= {"status": "completed", "content": [part]}
        self.event("response.output_item.done", {"output_index": 0, "item": item})
        output = [item]
        last = (body.get("input") or [{}])[-1]
        answered = isinstance(last, dict) and last.get("type") == "function_call_output"
        call = None if short is not None or answered else shell_call(body)
        if call:
            asked = {"type": "function_call", "id": f"fc_lab{turn}", "call_id": f"call_lab{turn}"}
            asked |= {"name": call[0], "arguments": json.dumps(call[1]), "status": "completed"}
            self.event("response.output_item.added", {"output_index": 1, "item": asked})
            self.event("response.output_item.done", {"output_index": 1, "item": asked})
            output.append(asked)
        usage = {"input_tokens": 100, "output_tokens": len(said), "total_tokens": 100 + len(said)}
        usage |= {"input_tokens_details": {"cached_tokens": 0}}
        usage |= {"output_tokens_details": {"reasoning_tokens": 0}}
        response |= {"status": "completed", "output": output, "usage": usage}
        self.event("response.completed", {"response": response})
        self.end_stream()
        note(done=path, kind=kind, tokens=len(said))


class Server(ThreadingHTTPServer):
    daemon_threads = True
    request_queue_size = 64


def main():
    server = Server((setting("MOCK_HOST", "127.0.0.1"), setting("MOCK_PORT", 0, int)), Handler)
    url = f"http://127.0.0.1:{server.server_address[1]}"
    port_file = setting("MOCK_PORT_FILE", "")
    if port_file:
        with open(port_file + ".tmp", "w", encoding="utf-8") as out:
            out.write(url + "\n")
        os.replace(port_file + ".tmp", port_file)
    print(url, flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        sys.exit(0)


if __name__ == "__main__":
    main()
