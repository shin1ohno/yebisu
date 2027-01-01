"""Claude Code's own record: what became of the call a request is about.

The hook's input names no call. So the calls with the same tool and input stand
for it together: the question is closed when one of them was decided after the
hook began and none of them is still open. Another hook may have rewritten the
input. Then every call of the tool that waited when the hook began stands for it,
which can close the question late, but never while it waits.
"""

import datetime
import glob
import json
import os
import re
import time
import unicodedata

TAIL = 2 * 1024 * 1024
FAR = 32 * 1024 * 1024  # How far back the first look goes for the call. One screenshot is a line of over 1 MB.
MOVED = 2  # Seconds between two looks for a subagent's transcript, which /clear moves.


def moment(text):
    try:
        return datetime.datetime.fromisoformat(str(text).replace("Z", "+00:00")).timestamp()
    except ValueError:
        return time.time()


def lines_added(path, place):
    """(whole new lines, place to go on from) of a file that grows. place None: only its last part."""
    try:
        facts = os.stat(path)
        node, offset, partial = place or (facts.st_ino, None, b"")
        if offset is None or node != facts.st_ino or facts.st_size < offset:
            offset = max(0, facts.st_size - TAIL)
            partial = b"{cut" if offset else b""  # The first line is most likely not whole.
        if facts.st_size <= offset:
            return [], (facts.st_ino, offset, partial)
        with open(path, "rb") as source:
            source.seek(offset)
            piece = source.read(facts.st_size - offset)
    except OSError:
        return [], place
    *lines, partial = (partial + piece).split(b"\n")
    return lines, (facts.st_ino, offset + len(piece), partial)


def lines_before(path, end, size):
    """The whole lines in the last `size` bytes before this place of a file."""
    begin = max(0, end - size)
    try:
        with open(path, "rb") as source:
            source.seek(begin)
            lines = source.read(end - begin).split(b"\n")
    except OSError:
        return []
    return lines[1 if begin else 0:-1]


def alike(given, have):
    """Whether the hook's value is what the model gave. The hook also sees defaults filled in."""
    if isinstance(given, dict) and isinstance(have, dict):
        return all(key in have and alike(value, have[key]) for key, value in given.items())
    if isinstance(given, list) and isinstance(have, list):
        return len(given) == len(have) and all(map(alike, given, have))
    if isinstance(given, str) and isinstance(have, str):
        return unicodedata.normalize("NFC", given) == unicodedata.normalize("NFC", have)
    return given == have


class Record:
    def __init__(self, path, tool, data, started, helper=None, cwd="/"):
        self.path, self.tool, self.data, self.started, self.cwd = path or "", tool, data, started, cwd
        self.helper = re.sub(r"[^\w-]", "", str(helper)) if helper else None
        self.places, self.searched = {}, None
        self.forget_all()

    def forget_all(self):
        # Calls: those with this input, those of the same tool with another one, and the message that made each.
        self.asked, self.others, self.told, self.facts, self.said, self.version = {}, {}, {}, {}, "", ""

    def files(self):
        """The transcript of this agent. A subagent's is found by its id in any session of the project,
        and never replaced by the main agent's, which may hold the same call."""
        if not self.helper:
            return [self.path]
        if self.searched is None or time.monotonic() - self.searched > MOVED:
            self.searched = time.monotonic()
            project = glob.escape(os.path.dirname(self.path))
            for folder in ("subagents", os.path.join("subagents", "workflows", "*")):
                for found in glob.glob(os.path.join(project, "*", folder, f"agent-{self.helper}.jsonl")):
                    self.places.setdefault(found, None)
        return list(self.places)

    def poll(self):
        for path in self.files():
            before = self.places.get(path)
            lines, self.places[path] = lines_added(path, before)
            self.take(lines)
            if before is None and self.places[path] and not self.asked:
                _, offset, partial = self.places[path]
                if offset > TAIL:
                    self.forget_all()
                    self.take(lines_before(path, offset - len(partial), FAR))

    def take(self, lines):
        for line in lines:
            try:
                value = json.loads(line)
                if isinstance(value, dict):
                    self.line(value)
            except (ValueError, KeyError, TypeError, AttributeError, RecursionError):
                continue

    def fact(self, call, kind, at, text=""):
        self.facts.setdefault(call, []).append((kind, at, text))

    def line(self, value):
        kind, at = value.get("type"), moment(value.get("timestamp"))
        self.version = value.get("version") or self.version
        if kind == "call-started":
            self.fact(value["toolUseId"], "started", at)
        elif kind == "declined-call":
            self.fact(value["call"]["id"], "refused", moment(value["call"].get("at")), str(value["call"].get("message", "")))
        elif kind == "attachment":
            note = value["attachment"]
            if note.get("type") == "hook_permission_decision" and note.get("hookEvent") == "PermissionRequest":
                self.fact(note["toolUseID"], note["decision"], at)
        elif kind in ("assistant", "user") and isinstance(value["message"]["content"], list):
            if kind == "assistant" and at <= self.started:
                self.forget(value["message"].get("id"))
            for block in value["message"]["content"]:
                if kind == "assistant" and block["type"] == "text" and block["text"].strip():
                    self.said = block["text"]
                elif block["type"] == "tool_use" and block["name"] == self.tool:
                    (self.asked if self.same(block) else self.others)[block["id"]] = at
                    self.told[block["id"]] = value["message"].get("id")
                elif block["type"] == "tool_result":
                    self.result(block, value.get("toolDenialKind"), at)

    def forget(self, message):
        """Claude Code goes on to a new message only when every call of the one before has its result. An older call
        without one was cut off with its session, and must not count as still waiting."""
        for calls in (self.asked, self.others):
            for call in [call for call in calls if self.told[call] != message and not self.facts.get(call)]:
                del calls[call]

    def same(self, block):
        # The hook sees defaults and a plan's text that the model's own input lacks.
        given = dict(block["input"]) if isinstance(block["input"], dict) else {}
        for key in ("file_path", "notebook_path"):
            if isinstance(given.get(key), str) and isinstance(self.data.get(key), str):
                given[key] = os.path.normpath(os.path.join(self.cwd, os.path.expanduser(given[key].strip())))
                if given[key] == os.path.normpath(self.data[key]):
                    del given[key]
        return alike(given, self.data)

    def result(self, block, denial, at):
        if denial == "interrupted" and at >= self.started:
            return  # Another terminal on this session writes this for a question that still waits.
        text = block.get("content")
        if isinstance(text, list):
            text = "".join(part.get("text", "") for part in text if isinstance(part, dict))
        text = str(text)
        refused = denial in ("user-rejected", "permission-rule", "cancelled", "interrupted") or (
            block.get("is_error") and re.search(r"doesn't want to (proceed|take this action)|Tool call skipped", text[:400]))
        self.fact(block["tool_use_id"], "refused" if refused else "done", at, text)

    def matching(self):
        """The calls this request can be: asked before the hook began, or any with this input,
        or those of the tool that waited when the hook began."""
        before = [call for call, at in self.asked.items() if at <= self.started]
        return before or list(self.asked) or [
            call for call, at in self.others.items() if at <= self.started
            and not any(fact[1] < self.started for fact in self.facts.get(call, ()))]

    def waiting(self):
        return [call for call in self.matching() if not self.facts.get(call)]

    def since(self, begin):
        return [fact for call in self.matching() for fact in self.facts.get(call, ()) if fact[1] >= begin]

    def closed(self):
        """Whether the request was decided, by whomever."""
        return bool(self.since(self.started)) and not self.waiting()

    def verdict(self, behavior, words, given, lasting=False):
        """`applied`, `superseded`, or None while the record does not tell, for an answer given at `given`.
        `words` are texts of the answer that the call's own result repeats. `lasting`: the answer also stored a
        permission. That the call ran does not show it, only the row about the hook does, written as the call ends."""
        after, known = self.since(given), self.since(self.started)  # Known: also what was decided just before.
        if lasting:
            if any(kind == "allow" for kind, _, _ in after):
                return "applied"
            return "superseded" if any(kind != "started" for kind, _, _ in known) and not self.waiting() else None
        for kind, _, text in after:
            if kind == behavior:
                return "applied"
            if kind in ("done", "refused") and words and all(word in text for word in words):
                return "applied"
        if behavior == "allow" and not words and any(kind in ("started", "done") for kind, _, _ in after):
            return "applied"
        if self.waiting() or not known:
            return None
        if behavior == "allow" and words and not any(kind in ("done", "refused", "deny") for kind, _, _ in known):
            return None  # An answered question tells which answers it got only in its result.
        return "superseded"
