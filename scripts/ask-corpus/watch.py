"""Everything observable about one running agent: screen, hooks, model requests, transcript, files."""

import glob
import hashlib
import json
import os
import re
import time

import agents
from tui import dialog_of, options_of

SQUASH = re.compile(r"[\s│|╭╮╰╯─━╌]+")
HOOKS = agents.HOOKS


def squash(text):
    return SQUASH.sub("", text)


def probes(tool, value):
    """Text of a tool call that its dialog is expected to show."""
    out = []
    if not isinstance(value, dict):
        value = {"input": str(value)}
    for key in ("command", "cmd", "url", "justification", "plan"):
        if isinstance(value.get(key), str):
            out += [value[key][:40], value[key][-30:]]
    for key in ("file_path", "notebook_path"):
        if key in value:
            out.append(os.path.basename(value[key]))
    for key in ("new_string", "content", "new_source", "input"):
        if isinstance(value.get(key), str):
            out += [line for line in value[key].split("\n") if len(line.strip()) > 8][:3]
    for q in value.get("questions", []) if isinstance(value.get("questions"), list) else []:
        out.append(q.get("question", ""))
    if tool.startswith("mcp__"):
        out += [str(v) for v in value.values()]
        out.append(tool.split("__")[-1])
    return [squash(p) for p in out if p and squash(p)]


class Watch:
    def __init__(self, agent, tui, requests, repo):
        self.agent, self.tui, self.requests, self.repo = agent, tui, requests, repo
        self.hooks, self.log_at, self.request_at = {}, 0, 0
        self.results, self.served = {}, set()
        self.screen = self.dialog = None
        self.since = self.dialog_since = 0
        self.on_result = lambda ident: None

    def poll(self):
        """One look at everything. Returns True when the screen has not changed since the last look."""
        self._hooks()
        screen = self.tui.capture()
        same = screen == self.screen
        if not same:
            dialog = dialog_of(screen)
            if dialog != self.dialog:
                self.dialog_since = time.time()
            self.screen, self.dialog, self.since = screen, dialog, time.time()
        for request in self.requests[self.request_at :]:
            self.request_at += 1
            if request["kind"] == "model":
                self.served.add((request["thread"], request["turn"]))
                for result in request["results"]:
                    ident = self.agent.result_id(result)
                    if ident not in self.results:
                        self.results[ident] = {"t": request["t"], "raw": result}
                        self.on_result(ident)
        return same

    def _hooks(self):
        for path in sorted(glob.glob(f"{HOOKS}/*.json")):
            ident = os.path.basename(path)[:-5]
            if ident not in self.hooks:
                with open(path) as f:
                    raw = f.read()
                try:
                    stdin = json.loads(raw)
                except ValueError:
                    stdin = {"unparsed": raw}
                self.hooks[ident] = {"id": ident, "stdin": stdin, "events": [], "ended": None, "how": None}
        try:
            with open(f"{HOOKS}/log") as f:
                f.seek(self.log_at)
                chunk = f.read()
                self.log_at = f.tell()
        except FileNotFoundError:
            return
        for line in chunk.splitlines():
            event = json.loads(line)
            hook = self.hooks.get(event.pop("hook"))
            if hook is None:
                continue
            hook["events"].append(event)
            if event["event"] == "start":
                hook.update(mode=event["mode"], pid=event["pid"], t=event["t"])
            else:
                hook.update(ended=event["t"], how=event["event"])
        for hook in self.hooks.values():
            if hook["ended"] is None and hook.get("pid") and not os.path.exists(f"/proc/{hook['pid']}"):
                hook.update(ended=time.time(), how="killed")

    def waiting(self):
        return [h for h in self.hooks.values() if h.get("mode") == "ask" and h["ended"] is None and "answer" not in h]

    def answer_hook(self, hook, stdout, code=0, delay=0):
        path = f"{HOOKS}/{hook['id']}"
        with open(path + ".part", "w") as f:
            json.dump({"stdout": stdout, "exit": code, "delay": delay}, f)
        os.rename(path + ".part", path + ".out")
        if hook["ended"] is not None:
            hook.setdefault("late_answers", []).append({"t": time.time(), "stdout": stdout, "exit": code})
            return
        hook["answer"] = {"t": time.time(), "stdout": stdout, "exit": code}

    def settle(self, limit=1.5, quiet=0.07):
        """Wait until the dialog, or without one the whole screen, stopped changing."""
        end = time.time() + limit
        self.poll()
        while time.time() < end and time.time() - (self.dialog_since if self.dialog else self.since) < quiet:
            time.sleep(0.02)
            self.poll()

    def options(self):
        return options_of(self.dialog)


def transcript_lines(agent):
    lines = []
    for path in agent.transcripts():
        with open(path, errors="replace") as f:
            for number, line in enumerate(f):
                lines.append((os.path.basename(path), number, line.rstrip("\n")))
    return lines


def files_state(repo):
    """{relative path: (size, mtime_ns)} of a small repository, without .git."""
    out = {}
    for top, folders, names in os.walk(repo):
        folders[:] = [f for f in folders if f not in (".git", "node_modules", "target")]
        for name in names:
            path = os.path.join(top, name)
            try:
                info = os.lstat(path)
            except OSError:
                continue
            out[os.path.relpath(path, repo)] = (info.st_size, info.st_mtime_ns)
    head = os.path.join(repo, ".git/logs/HEAD")
    if os.path.exists(head):
        out[".git/HEAD"] = (os.path.getsize(head), 0)
    return out


def files_changed(before, after):
    out = []
    for path in sorted(set(before) | set(after)):
        if before.get(path) != after.get(path):
            out.append(
                {
                    "path": path,
                    "change": "deleted" if path not in after else "created" if path not in before else "modified",
                }
            )
    return out[:40]


def digest(value):
    return hashlib.sha256(
        json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(",", ":")).encode()
    ).hexdigest()
