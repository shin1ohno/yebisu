"""Claude Code's own record: what became of the call a request is about.

The hook's input names no call. So the calls with the same tool and input stand
for it together: the question is closed when one of them was decided after the
hook began and none of them is still open.
"""

import datetime
import glob
import json
import os
import re
import time

TAIL = 2 * 1024 * 1024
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


class Record:
    def __init__(self, path, tool, data, started, helper=None):
        self.path, self.tool, self.data, self.started = path or "", tool, data, started
        self.helper = re.sub(r"[^\w-]", "", str(helper)) if helper else None
        self.places, self.searched = {}, None
        self.asked, self.facts, self.said, self.version = {}, {}, "", ""

    def files(self):
        """The transcript of this agent. A subagent's is found by its id in any session of the project."""
        if not self.helper:
            return [self.path]
        if self.searched is None or time.monotonic() - self.searched > MOVED:
            self.searched = time.monotonic()
            project = glob.escape(os.path.dirname(self.path))
            for found in glob.glob(os.path.join(project, "*", "subagents", f"agent-{self.helper}.jsonl")):
                self.places.setdefault(found, None)
        return list(self.places) or [self.path]

    def poll(self):
        for path in self.files():
            lines, self.places[path] = lines_added(path, self.places.get(path))
            for line in lines:
                try:
                    value = json.loads(line)
                    if isinstance(value, dict):
                        self.line(value)
                except (ValueError, KeyError, TypeError, AttributeError):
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
            for block in value["message"]["content"]:
                if kind == "assistant" and block["type"] == "text" and block["text"].strip():
                    self.said = block["text"]
                elif block["type"] == "tool_use" and self.same(block):
                    self.asked[block["id"]] = at
                elif block["type"] == "tool_result":
                    self.result(block, value.get("toolDenialKind"), at)

    def same(self, block):
        # The hook sees defaults and a plan's text that the model's own input lacks.
        given = block["input"] if isinstance(block["input"], dict) else {}
        return block["name"] == self.tool and all(self.data.get(k) == v for k, v in given.items())

    def result(self, block, denial, at):
        if denial == "interrupted":
            return  # Another terminal on this session writes this for a question that still waits.
        text = block.get("content")
        if isinstance(text, list):
            text = "".join(part.get("text", "") for part in text if isinstance(part, dict))
        text = str(text)
        refused = denial in ("user-rejected", "permission-rule", "cancelled") or (
            block.get("is_error") and re.search(r"doesn't want to (proceed|take this action)|Tool call skipped", text[:400]))
        self.fact(block["tool_use_id"], "refused" if refused else "done", at, text)

    def matching(self):
        """The calls this request can be: asked before the hook began, or any if none was."""
        before = [call for call, at in self.asked.items() if at <= self.started]
        return before or list(self.asked)

    def waiting(self):
        return [call for call in self.matching() if not self.facts.get(call)]

    def since(self, begin):
        return [fact for call in self.matching() for fact in self.facts.get(call, ()) if fact[1] >= begin]

    def closed(self):
        """Whether the request was decided, by whomever."""
        return bool(self.since(self.started)) and not self.waiting()

    def verdict(self, behavior, words, given):
        """`applied`, `superseded`, or None while the record does not tell, for an answer given at `given`.
        `words` are texts of the answer that the call's own result repeats."""
        after = self.since(given)
        for kind, _, text in after:
            if kind == behavior:
                return "applied"
            if kind in ("done", "refused") and words and all(word in text for word in words):
                return "applied"
        if behavior == "allow" and not words and any(kind in ("started", "done") for kind, _, _ in after):
            return "applied"
        started = any(kind == "started" for kind, _, _ in self.since(self.started))
        if self.waiting() or not (after or started):
            return None
        if behavior == "allow" and words and not any(kind in ("done", "refused", "deny") for kind, _, _ in after):
            return None  # An answered question tells which answers it got only in its result.
        return "superseded"
