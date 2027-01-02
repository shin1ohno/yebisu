"""Runs the whole hook against a stand-in core and a transcript written by the test."""

import datetime
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))

from fake_core import FakeCore  # noqa: E402
from support import HOST, HomeCase, real_locks  # noqa: E402

SECRET = "touch /tmp/private-name"


def stamp(moment=None):
    moment = time.time() if moment is None else moment
    return datetime.datetime.fromtimestamp(moment, datetime.timezone.utc).isoformat().replace("+00:00", "Z")


class HoldCase(HomeCase):
    def setUp(self):
        super().setUp()
        self.core = FakeCore(self.home / "run/herdr-core/default.sock", f"test-{os.urandom(8).hex()}").start()
        self.addCleanup(shutil.rmtree, real_locks() / self.core.identity, True)
        self.addCleanup(self.core.stop)
        self.program = self.home / "yebisu-ask"
        self.program.symlink_to(HOST / "yebisu-ask")
        self.transcript = self.home / "p/t.jsonl"
        self.transcript.parent.mkdir()
        self.transcript.touch()
        self.agent = subprocess.Popen(["sleep", "300"])
        self.hooks = []
        self.addCleanup(self.end)

    def end(self):
        self.agent.kill()
        self.agent.wait()
        for hook in self.hooks:
            hook.kill()
            hook.wait()
            if hook.stdout:
                hook.stdout.close()
            hook.stderr.close()
        self.until(lambda: not self.keepers(), "keepers to end")

    def keepers(self):
        """The hooks and keepers of this test: they run under a name in its own home."""
        shown = subprocess.run(["ps", "axww", "-o", "pid=", "-o", "command="], capture_output=True, text=True, errors="replace").stdout
        return [int(line.split()[0]) for line in shown.splitlines() if f"{self.program} hook claude" in line]

    def env(self, **more):
        return dict({"PATH": "/usr/bin:/bin:/usr/local/bin", "HOME": str(self.home), "XDG_RUNTIME_DIR": str(self.home / "run"),
                     "CLAUDE_PID": str(self.agent.pid)}, **more)

    def hook(self, command=SECRET, request=None, tool="Bash", data=None, more=None, stdout=subprocess.PIPE, **env):
        if request is None:
            request = json.dumps(dict({
                "hook_event_name": "PermissionRequest", "session_id": "s", "transcript_path": str(self.transcript),
                "cwd": str(self.home), "tool_name": tool, "tool_input": data or {"command": command}}, **(more or {})))
        hook = subprocess.Popen([sys.executable, "-B", str(self.program), "hook", "claude"], env=self.env(**env),
                                stdin=subprocess.PIPE, stdout=stdout, stderr=subprocess.PIPE, text=True)
        self.hooks.append(hook)
        hook.stdin.write(request)
        hook.stdin.close()
        return hook

    def record(self, moment=None, path=None, **line):
        with open(path or self.transcript, "a", encoding="utf-8") as out:
            out.write(json.dumps(dict(line, timestamp=stamp(moment))) + "\n")

    def use(self, identity, command=SECRET, moment=None, path=None):
        self.record(moment, path, type="assistant", version="9.9.9", message={"content": [
            {"type": "text", "text": "Before I ask."},
            {"type": "tool_use", "id": identity, "name": "Bash", "input": {"command": command}}]})

    def result(self, identity, text, moment=None, **more):
        self.record(moment, type="user", message={"content": [
            dict({"type": "tool_result", "tool_use_id": identity, "content": text}, is_error=bool(more))]}, **more)

    def until(self, check, what, seconds=15):
        limit = time.monotonic() + seconds
        while time.monotonic() < limit:
            found = check()
            if found:
                return found
            time.sleep(0.02)
        self.fail(f"not within {seconds} s: {what}; {self.core.documents}; {self.log()}")

    def log(self):
        path = self.home / ".local/state/yebisu-ask/log"
        return path.read_text() if path.exists() else ""

    def card(self, number=0, state="open", other_than=None):
        """(name, document, version) of a slot in this state."""
        name = f"yebisu-ask-{number:02d}"

        def look():
            value, version = self.core.get(name)
            found = isinstance(value, dict) and value["state"] == state and value["id"] != other_than
            return found and (name, value, version)
        return self.until(look, f"{name} {state}")

    def answer(self, card, choice="allow", over=None, **more):
        name, value, version = card
        return self.core.set(name, dict({
            "v": 2, "id": value["id"], "state": "answered", "answer": dict({"choice": choice}, **more), "answer_id": "a1",
            "shown_digest": hashlib.sha256(value["card"].encode()).hexdigest(), "from": "test"}, **(over or {})), version)

    def output(self, hook, seconds=10):
        hook.wait(seconds)
        self.assertEqual((hook.returncode, hook.stderr.read()), (0, ""))
        text = hook.stdout.read()
        return json.loads(text)["hookSpecificOutput"]["decision"] if text else None
