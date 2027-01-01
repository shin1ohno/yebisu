"""Real herdr-core, real agent CLIs and scripted local model servers.

Nothing here reaches a network or an account: each CLI starts with an empty
environment, a private home and a dummy token that points at 127.0.0.1.
Opt in with YEBISU_HERDR_CORE_TEST_BINARY=/path/to/herdr-core.
"""

import hashlib
import http.server
import itertools
import json
import os
from pathlib import Path
import pwd
import secrets
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import unittest

BINARY = "YEBISU_HERDR_CORE_TEST_BINARY"
CODEX = "YEBISU_CODEX_TEST_BINARY"
CLAUDE = "YEBISU_CLAUDE_TEST_BINARY"
CODEX_MODEL = "YEBISU_CODEX_TEST_MODEL"  # One that calls its tools from a script; which ones do depends on the version.
HOST_DIR = Path(__file__).resolve().parents[2]
SYSTEM_PATH = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"


def core_binary():
    return os.environ.get(BINARY)


def claude_binary():
    return os.environ.get(CLAUDE) or shutil.which("claude")


def codex_binary():
    return os.environ.get(CODEX) or shutil.which("codex")


def eventually(check, seconds=20, what="condition", every=0.05):
    """The first true value of check(), or an error naming what was awaited."""
    deadline = time.monotonic() + seconds
    while True:
        value = check()
        if value:
            return value
        if time.monotonic() > deadline:
            raise AssertionError(f"not within {seconds} s: {what() if callable(what) else what}")
        time.sleep(every)


class Model:
    """A scripted model server. scripts: {marker: [turn, ...]}; a request is
    matched by the first marker found in its first user messages, else 'main'.
    """

    def __init__(self, scripts, first_port=8920, last_port=8939):
        self.scripts, self.requests, self.lock = scripts, [], threading.Lock()
        self.ids = itertools.count()
        model = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def do_GET(self):
                self.send_response(404)
                self.end_headers()

            do_HEAD = do_GET

            def do_POST(self):
                body = self.rfile.read(int(self.headers.get("content-length", 0)))
                try:
                    request = json.loads(body)
                except ValueError:
                    request = {}
                try:
                    model.answer(self, request)
                except (BrokenPipeError, ConnectionResetError):
                    pass

        for port in range(first_port, last_port + 1):
            try:
                self.server = http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler)
                break
            except OSError:
                continue
        else:
            raise RuntimeError("no free port for the model server")
        self.server.daemon_threads = True
        self.port = self.server.server_address[1]
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def close(self):
        self.server.shutdown()
        self.server.server_close()

    def json_reply(self, handler, code, value):
        body = json.dumps(value).encode()
        handler.send_response(code)
        handler.send_header("content-type", "application/json")
        handler.send_header("content-length", str(len(body)))
        handler.end_headers()
        handler.wfile.write(body)

    def stream(self, handler):
        handler.send_response(200)
        handler.send_header("content-type", "text/event-stream")
        handler.end_headers()

        def event(kind, data):
            text = json.dumps(dict(data, type=kind))
            handler.wfile.write(f"event: {kind}\ndata: {text}\n\n".encode())
            handler.wfile.flush()

        return event

    def pick(self, text):
        for marker in self.scripts:
            if marker != "main" and marker in text:
                return marker
        return "main"

    def answer(self, handler, request):
        if "count_tokens" in handler.path:
            return self.json_reply(handler, 200, {"input_tokens": 10})
        if "/responses" in handler.path:
            return self.openai(handler, request)
        if "/messages" in handler.path:
            return self.anthropic(handler, request)
        return self.json_reply(handler, 404, {})

    def anthropic(self, handler, request):
        messages = request.get("messages", [])
        users = [m for m in messages if m.get("role") == "user"][:1]
        name = self.pick(json.dumps(users, ensure_ascii=False))
        tools = [t.get("name") for t in request.get("tools", [])]
        turn = sum(1 for m in messages if m.get("role") == "assistant")
        with self.lock:
            self.requests.append({"script": name, "turn": turn, "tools": tools, "request": request, "at": time.time()})
        script = self.scripts.get(name, []) if tools else []
        blocks = script[turn] if turn < len(script) else [{"type": "text", "text": "done"}]
        if callable(blocks):
            blocks = blocks(request)
        event = self.stream(handler)
        event("message_start", {"message": {
            "id": f"msg_{next(self.ids)}", "type": "message", "role": "assistant",
            "model": request.get("model", "x"), "content": [], "stop_reason": None,
            "usage": {"input_tokens": 1, "output_tokens": 1}}})
        for i, block in enumerate(blocks):
            if block["type"] == "text":
                event("content_block_start", {"index": i, "content_block": {"type": "text", "text": ""}})
                event("content_block_delta", {"index": i, "delta": {"type": "text_delta", "text": block["text"]}})
            else:
                event("content_block_start", {"index": i, "content_block": {
                    "type": "tool_use", "id": block.get("id", f"toolu_{name}_{turn}_{i}"),
                    "name": block["name"], "input": {}}})
                event("content_block_delta", {"index": i, "delta": {
                    "type": "input_json_delta", "partial_json": json.dumps(block["input"], ensure_ascii=False)}})
            event("content_block_stop", {"index": i})
        used = any(b["type"] != "text" for b in blocks)
        event("message_delta", {"delta": {"stop_reason": "tool_use" if used else "end_turn"},
                                "usage": {"output_tokens": 5}})
        event("message_stop", {})

    def openai(self, handler, request):
        items = request.get("input", [])
        calls = [i for i in items if i.get("type", "").endswith("_call")]
        # Parallel calls of one turn come back together: count turns by output groups.
        turn, last = 0, None
        for item in items:
            kind = item.get("type", "")
            if kind.endswith("_call") and last != "call":
                turn += 1
            last = "call" if kind.endswith("_call") else None
        tools = [t.get("name") or t.get("type") for t in request.get("tools", [])]
        told = [i for i in items if i.get("type") == "agent_message"][:1]  # What a subagent was given to do.
        said = json.dumps(told) if told else "\n".join(
            p.get("text", "") for i in items if i.get("role") == "user" for p in i.get("content", []) if isinstance(p, dict))
        name = "title" if (request.get("text") or {}).get("format") else self.pick(said)
        with self.lock:
            self.requests.append({"script": name, "turn": turn, "tools": tools, "request": request,
                                  "calls": len(calls), "at": time.time()})
        script = self.scripts.get(name, [])
        done = {"type": "message", "role": "assistant", "id": "m",
                "content": [{"type": "output_text", "text": "done"}]}
        event = self.stream(handler)
        event("response.created", {"response": {"id": f"r{turn}"}})
        for i, item in enumerate(script[turn] if turn < len(script) else [done]):
            event("response.output_item.done", {"output_index": i, "item": item})
        event("response.completed", {"response": {"id": f"r{turn}", "usage": {
            "input_tokens": 1, "output_tokens": 1, "total_tokens": 2,
            "input_tokens_details": None, "output_tokens_details": None}}})

    def results(self):
        """{tool id: text the CLI returned to the model}, over every request so far."""
        found = {}
        with self.lock:
            requests = list(self.requests)
        for entry in requests:
            for message in entry["request"].get("messages", []):
                content = message.get("content")
                for block in content if isinstance(content, list) else []:
                    if block.get("type") == "tool_result":
                        text = block.get("content")
                        if isinstance(text, list):
                            text = "".join(p.get("text", "") for p in text)
                        found[block["tool_use_id"]] = text
            for item in entry["request"].get("input", []):
                if item.get("type", "").endswith("_output"):
                    out = item.get("output")
                    found[item["call_id"]] = out if isinstance(out, str) else json.dumps(out, ensure_ascii=False)
        return found


class Card:
    """A question as yebisu holds one: the string as it was, and its own digest of it."""

    def __init__(self, name, value, version):
        self.name, self.value, self.version, self.id, self.text = name, value, version, value["id"], value["card"]
        self.digest = hashlib.sha256(self.text.encode()).hexdigest()
        self.shown = json.loads(self.text)
        self.question, self.choices = self.shown["question"], self.shown["choices"]

    def keys(self):
        return [choice["key"] for choice in self.choices]


class Rpc:
    """One `hc connect` conversation, as yebisu holds one."""

    def __init__(self, host, session="default"):
        self.process = subprocess.Popen(
            [host.binary, "connect", "--session", session], env=host.env(),
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1)
        self.next = 0

    def call(self, method, **params):
        self.next += 1
        self.process.stdin.write(json.dumps(
            {"jsonrpc": "2.0", "id": self.next, "method": method, "params": params}) + "\n")
        self.process.stdin.flush()
        while True:
            line = self.process.stdout.readline()
            if not line:
                raise AssertionError(f"hc connect ended during {method}")
            reply = json.loads(line)
            if reply.get("id") == self.next:
                return reply

    def close(self):
        for stream in (self.process.stdin, self.process.stdout):
            stream.close()
        self.process.kill()
        self.process.wait()


class Host:
    """A private herdr-core with its own home, and yebisu's side of the deck."""

    def __init__(self):
        self.binary = core_binary()
        self.dir = Path(tempfile.mkdtemp(prefix="ya", dir="/tmp"))
        self.home, self.run_dir, self.work = self.dir / "home", self.dir / "run", self.dir / "w"
        for path in (self.home, self.run_dir, self.work):
            path.mkdir(mode=0o700)
        # Claude Code keeps "this project" permissions at the repository's root: that must be here.
        subprocess.run(["git", "init", "-q", str(self.work)], check=True)
        self.spaces = {"default"}
        self.bin = self.dir / "bin"
        self.bin.mkdir()
        os.symlink(self.binary, self.bin / "hc")
        self.program = self.bin / "yebisu-ask"  # The one file an owner installs, not the checkout.
        subprocess.run([sys.executable, "-I", str(HOST_DIR / "build.py"), str(self.program)], check=True, capture_output=True)
        self.hc("server", "start")
        self.rpc = Rpc(self)
        self.core_id = self.rpc.call("hello")["result"]["core"]["id"]
        os.symlink(Path(claude_binary()).resolve(), self.bin / "claude")

    def env(self, **more):
        return dict({"PATH": f"{self.bin}:{SYSTEM_PATH}", "HOME": str(self.home), "XDG_RUNTIME_DIR": str(self.run_dir),
                     "SHELL": "/bin/bash", "TERM": "xterm-256color", "LANG": "C.UTF-8"}, **more)

    def hc(self, *args, session=None, check=True):
        env = self.env(HC_SESSION=session) if session else self.env()
        result = subprocess.run([self.binary, *args], env=env, capture_output=True, text=True, timeout=30)
        if check and result.returncode != 0:
            raise AssertionError(f"hc {args}: {result.stdout}{result.stderr}")
        return result.stdout

    def close(self):
        for pid in self.watchers():
            os.kill(pid, 15)
        self.rpc.close()
        for space in self.spaces:
            self.hc("server", "stop", session=space, check=False)
        shutil.rmtree(self.dir, ignore_errors=True)
        # Locks are kept under the user's real home, in a folder of their own for each core.
        shutil.rmtree(Path(pwd.getpwuid(os.getuid()).pw_dir) / ".local/state/yebisu-ask/locks" / self.core_id, ignore_errors=True)

    def start(self, name, command, cwd=None, session=None, env=None):
        if session:
            self.spaces.add(session)
        line = ["env"] + [f"{k}={v}" for k, v in (env or {}).items()] + list(command)
        out = self.hc("run", "--bg", "--name", name, "--cwd", str(cwd or self.work), "--", *line, session=session)
        return json.loads(out)["address"]

    def screen(self, name, session=None):
        return self.hc("read", name, session=session, check=False)

    def keys(self, name, *keys, session=None):
        self.hc("keys", name, *keys, session=session)

    def reconnect(self):
        self.rpc.close()
        self.rpc = eventually(self.connected, 10, "herdr-core to answer again")

    def connected(self):
        rpc = Rpc(self)
        try:
            rpc.call("hello")
            return rpc
        except (AssertionError, OSError):
            rpc.close()
            return None

    # The deck's side.

    def doc(self, name):
        result = self.rpc.call("doc.get", name=name)["result"]
        return result["value"], result["version"]

    def write(self, name, value, version):
        return self.rpc.call("doc.set", name=name, value=value, version=version)

    def slots(self, state="open"):
        """The cards in this state, or with None (name, document, version) of every used slot."""
        found = []
        for number in range(64):
            name = f"yebisu-ask-{number:02d}"
            value, version = self.doc(name)
            if state is None and value is not None:
                found.append((name, value, version))
            elif isinstance(value, dict) and value.get("state") == state:
                found.append(Card(name, value, version))
        return found

    def card(self, contains="", seconds=45):
        """The open card that holds this text, once there is one."""
        return eventually(lambda: next((card for card in self.slots() if contains in card.text), None), seconds,
                          lambda: f"a card with {contains!r}; log: {self.log()}")

    def answer(self, card, choice, text=None, answers=None, **over):
        answer = {"choice": choice}
        if text is not None:
            answer["text"] = text
        if answers is not None:
            answer["answers"] = answers
        return self.write(card.name, dict({
            "v": 2, "id": card.id, "state": "answered", "answer": answer, "answer_id": secrets.token_hex(8),
            "shown_digest": card.digest, "from": "test"}, **over), card.version)

    def log(self):
        path = self.home / ".local/state/yebisu-ask/log"
        return path.read_text() if path.exists() else ""

    def watchers(self):
        return self.helpers(b"yebisu-ask\0watch")

    def helpers(self, line=b"yebisu-ask\0hook\0claude"):
        """Live processes of this helper on this host, by what their environment says."""
        found = []
        for entry in Path("/proc").iterdir():
            if entry.name.isdigit():
                try:
                    ran = (entry / "cmdline").read_bytes()
                    env = (entry / "environ").read_bytes()
                except OSError:
                    continue
                if line in ran and f"HOME={self.home}\0".encode() in env:
                    found.append(int(entry.name))
        return found

    def watch(self):
        self.helper("watch", "--detach")

    def helper(self, *args, **more):
        return subprocess.run([str(self.program), *args], env=self.env(**more), capture_output=True, text=True, timeout=30)


class Claude:
    """A real Claude Code in a terminal of the host, against a scripted model."""

    def __init__(self, host, scripts, name="c1", prompt="fix it", session=None, settings=None, args=(), env=None):
        self.host, self.name, self.session, self.model = host, name, session, Model(scripts)
        self.home = host.home
        config = self.home / ".claude.json"
        value = dict({
            "hasCompletedOnboarding": True, "theme": "dark", "numStartups": 5, "projects": {},
            "customApiKeyResponses": {"approved": [], "rejected": []}, "bypassPermissionsModeAccepted": False,
            "officialMarketplaceAutoInstallAttempted": True, "officialMarketplaceAutoInstalled": True,
            "hasSeenAutoDefaultNotice": True}, **(json.loads(config.read_text()) if config.exists() else {}))
        value["projects"][str(host.work)] = {"hasTrustDialogAccepted": True, "hasCompletedProjectOnboarding": True}
        config.write_text(json.dumps(value))
        if settings is not None:
            (self.home / ".claude").mkdir(exist_ok=True)
            (self.home / ".claude/settings.json").write_text(json.dumps(settings))
        binary = Path(claude_binary()).resolve()
        line = [str(binary), "--permission-mode", "default", *([prompt] if prompt else []), *args]
        self.terminal = host.start(name, line, session=session, env=dict({
            "ANTHROPIC_BASE_URL": f"http://127.0.0.1:{self.model.port}", "ANTHROPIC_AUTH_TOKEN": "dummy",
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1", "DISABLE_AUTOUPDATER": "1"}, **(env or {})))

    def screen(self):
        return self.host.screen(self.name, self.session)

    def shows(self, text, seconds=20):
        return eventually(lambda: text in self.screen() and self.screen(), seconds,
                          lambda: f"{text!r} on screen:\n{self.screen()}\n{self.host.log()}")

    def keys(self, *keys):
        self.host.keys(self.name, *keys, session=self.session)

    def result(self, tool_id, seconds=40):
        """What the CLI told the model about this call."""
        return eventually(lambda: tool_id in self.model.results() and (self.model.results()[tool_id] or " "), seconds,
                          lambda: f"a result for {tool_id}; screen:\n{self.screen()}\n{self.host.log()}")

    def transcripts(self):
        return sorted((self.home / ".claude/projects").rglob("*.jsonl"))

    def close(self):
        self.host.hc("kill", self.name, session=self.session, check=False)
        self.model.close()


class Codex:
    """A real Codex in a terminal of the host, against a scripted model."""

    CONFIG = """model = "{model}"
model_provider = "mock"
approval_policy = "on-request"
sandbox_mode = "read-only"
check_for_update_on_startup = false
[model_providers.mock]
name = "mock"
base_url = "http://127.0.0.1:{port}/v1"
wire_api = "responses"
[projects."{work}"]
trust_level = "trusted"
[tui]
screen_reader_detection_done = true
"""

    def __init__(self, host, script, name="x1", prompt="fix it", args=(), more_config="", model=None):
        self.host, self.name, self.session = host, name, None
        self.model = Model(script if isinstance(script, dict) else {"main": script})
        self.home = host.home / ".codex"
        self.home.mkdir(exist_ok=True)
        config = self.home / "config.toml"
        config.write_text(self.CONFIG.format(
            port=self.model.port, work=host.work, model=model or os.environ.get(CODEX_MODEL, "gpt-6.3-astra")) + more_config)
        self.terminal = host.start(name, [codex_binary(), *args, *([prompt] if prompt else [])])

    def close(self):
        """Its daemon outlives the terminal, and would fill the disk with one copy of itself for each home."""
        self.host.hc("kill", self.name, check=False)
        self.model.close()
        for entry in Path("/proc").iterdir():
            if entry.name.isdigit() and entry.name != str(os.getpid()):
                try:
                    if f"HOME={self.host.home}\0".encode() in (entry / "environ").read_bytes() and b"codex" in (entry / "cmdline").read_bytes():
                        os.kill(int(entry.name), 15)
                except OSError:
                    continue
        for place in ("packages/app-server-daemon", ".tmp/plugins"):
            shutil.rmtree(self.home / place, ignore_errors=True)

    screen, shows, keys, result = Claude.screen, Claude.shows, Claude.keys, Claude.result


def tool(name, **data):
    return {"type": "tool_use", "name": name, "input": data}


def say(text):
    return {"type": "text", "text": text}


def bash(command, description="Do it"):
    return tool("Bash", command=command, description=description)


class LiveCase(unittest.TestCase):
    """Each test has its own herdr-core and home."""

    def setUp(self):
        if not core_binary():
            self.skipTest(f"{BINARY} is not set")
        self.host = Host()
        self.addCleanup(self.host.close)
        self.work = self.host.work

    def agent(self, kind, *args, **more):
        agent = kind(self.host, *args, **more)
        self.addCleanup(agent.close)
        return agent

    def made(self):
        return sorted(path.name for path in self.work.iterdir() if path.is_file())

    def state(self, card, *wanted, seconds=20):
        """Wait until the slot of this card says one of these, still for this request. Its document."""
        def look():
            value, _ = self.host.doc(card.name)
            return value if isinstance(value, dict) and value["id"] == card.id and value["state"] in wanted else None
        return eventually(look, seconds, lambda: f"{card.name} {wanted}, is {self.host.doc(card.name)}\n{self.host.log()}")

    def outcome(self, card, seconds=20):
        return self.state(card, "applied", "superseded", seconds=seconds)["state"]

    def answered(self, card, *args, **more):
        """Answer a card; the write itself must be taken."""
        reply = self.host.answer(card, *args, **more)
        self.assertIn("result", reply)
        return reply["result"]["version"]

    def conflicts(self, card, *args, **more):
        reply = self.host.answer(card, *args, **more)
        self.assertEqual(reply.get("error", {}).get("data", {}).get("kind"), "conflict", reply)
