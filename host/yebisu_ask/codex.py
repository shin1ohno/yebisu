"""Codex's requests as cards, and yebisu's answers as Codex's replies."""

import json
import os
import re
import shlex

from .choices import TEXT_LIMIT, Refused
from .question import shown_change, title_of, warnings_of

LASTING = {"acceptForSession": "Yes, and don't ask again this session"}
SANDBOX = "May run outside Codex's sandbox: the request does not say"
# Fields that the card shows in a place of their own, or that say nothing about what is asked.
PLUMBING = {"threadId", "turnId", "itemId", "startedAtMs", "approvalId", "availableDecisions", "commandActions", "reason", "cwd",
            "proposedExecpolicyAmendment", "proposedNetworkPolicyAmendments"}


def text_of(value):
    return value if isinstance(value, str) else json.dumps(value, ensure_ascii=False)


def patch_hunks(diff):
    """The hunks of Codex's diff. Lines are counted, so content that looks like a header stays content."""
    lines, found, at = diff.split("\n"), [], 0
    while at < len(lines):
        head = re.match(r"@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@", lines[at])
        at += 1
        if not head:
            continue
        old, new = int(head.group(2) or 1), int(head.group(4) or 1)
        hunk = {"old_start": int(head.group(1)), "new_start": int(head.group(3)), "lines": []}
        while (old > 0 or new > 0) and at < len(lines):
            mark, text = lines[at][:1] or " ", lines[at][1:]
            if mark == "\\":
                at += 1
                continue
            old, new = old - (mark in " -"), new - (mark in " +")
            hunk["lines"].append([mark, text])
            at += 1
        found.append(hunk)
    return found


def file_of(change, cwd):
    kind = change.get("kind") or {}
    what, moved = kind.get("type"), kind.get("move_path")
    path, diff = os.path.join(cwd, str(change.get("path", ""))), str(change.get("diff", ""))
    if what == "add":
        return shown_change(path, "add", [], "", diff)
    if what == "delete":
        return shown_change(path, "delete", [], diff, "")
    return {"path": path, "change": "move" if moved else "edit", "note": f"Moves to {os.path.join(cwd, moved)}." if moved else "",
            "hunks": patch_hunks(diff)}


def choice(key, label, then, style="default", text="none", grants=()):
    return {"key": key, "n": None, "label": label, "then": then, "style": style, "grants": list(grants), "text": text}


ACCEPT = choice("accept", "Yes", "runs", "primary")
DECLINE = choice("decline", "No, carry on without it", "goes_on")
CANCEL = choice("cancel", "No, and stop", "stops")
TELL = choice("tell", "No, and say what to do instead", "goes_on", text="required")


class Request:
    """One request the daemon waits for. `item` is what Codex showed of the call, None when that never came."""

    def __init__(self, message, item):
        self.key, self.method, self.params, self.item = message["id"], message["method"], message["params"], item or {}
        self.thread, self.turn = self.params.get("threadId"), self.params.get("turnId")
        self.call = self.params.get("itemId")
        self.asked = {"kind": "permission", "tool": "", "title": "", "agent_note": str(self.params.get("reason") or ""),
                      "command": "", "body": "", "files": [], "asks": [], "grants": [], "extra": [], "warnings": [],
                      "context": "", "terminal_text": "", "truncated": False}
        self.choices, self.terminal_only, self.about = [], [], "this"
        self.questions = []

    # What is asked.

    KINDS = {  # Any other request of the daemon is not put to a person, and nothing is ever sent back to it.
        "item/commandExecution/requestApproval": "command", "item/fileChange/requestApproval": "change",
        "item/tool/requestUserInput": "question", "item/permissions/requestApproval": "permissions",
        "mcpServer/elicitation/request": "form"}

    @classmethod
    def of(cls, message, item, session_cwd):
        """The request behind a server message, or None when it is not a question to a person."""
        kind = cls.KINDS.get(message.get("method"))
        if kind is None or not isinstance(message.get("params"), dict):
            return None
        request = cls(message, item)
        request.cwd = str(request.params.get("cwd") or session_cwd)
        getattr(request, kind)()
        paths = [change["path"] for change in request.asked["files"]]
        request.asked["warnings"] = warnings_of(paths, request.cwd, session_cwd)
        return request

    def extras(self, *known):
        self.asked["extra"] += [[k, text_of(v)] for k, v in self.params.items()
                                if k not in PLUMBING and k not in known and v not in (None, "", [], {}, False)]

    def command(self):
        command = str(self.params.get("command") or self.item.get("command") or "")
        try:
            parts = shlex.split(command)
        except ValueError:
            parts = []
        if len(parts) == 3 and parts[1] in ("-c", "-lc"):  # What the shell runs, not how Codex wraps it.
            command = parts[2]
            self.asked["extra"].append(["shell", " ".join(parts[:2])])
        network = self.params.get("networkApprovalContext")
        self.asked.update(tool="command", title="Run a command", command=command, grants=[SANDBOX])
        if network:
            self.asked.update(title="Reach the network", grants=[f"Network: {text_of(network.get('protocol'))} {network.get('host')}"])
        if self.params.get("kind") == "writeStdin":
            self.asked["title"] = "Type into a running program"
        more = self.params.get("additionalPermissions") or {}
        self.asked["grants"] += [f"{name}: {text_of(value)}" for name, value in more.items() if value]
        self.extras("command", "networkApprovalContext", "additionalPermissions",
                    *(["kind"] if self.params.get("kind") == "command" else []),
                    *(["environmentId"] if self.params.get("environmentId") == "local" else []))
        self.about = f"the command `{command[:200]}`"
        self.decisions()

    def change(self):
        changes = self.item.get("changes") or []
        self.asked.update(tool="file change", title="Change files" if len(changes) != 1 else "Change a file",
                          files=[file_of(change, self.cwd) for change in changes])
        if self.params.get("grantRoot"):
            self.asked["grants"].append(f"Writes below {self.params['grantRoot']} for the rest of the session")
        self.extras("grantRoot")
        self.about = f"the change to {', '.join(os.path.basename(c['path']) for c in self.asked['files'][:3]) or 'files'}"
        self.terminal_only = [{"n": None, "label": "Yes, and don't ask again for these files"}]  # In every version's dialog.
        if changes:
            self.decisions()
        else:  # Nobody can judge a change that is not shown.
            self.asked["body"] = "Codex did not send the changes themselves."

    def decisions(self):
        """Yes and the ways to say no. Whatever lasts longer is only named: the terminal's dialog is open too."""
        self.choices = [ACCEPT, DECLINE, CANCEL, TELL]
        for offered in self.params.get("availableDecisions") or []:
            if isinstance(offered, dict):
                for name, detail in offered.items():
                    rule = detail.get("execpolicy_amendment") if isinstance(detail, dict) else None
                    label = f"Yes, and don't ask again for commands that start with `{' '.join(map(str, rule))}`" if rule else (
                        f"{name}: {text_of(detail)}")
                    self.terminal_only.append({"n": None, "label": label})
            elif offered in LASTING:
                self.terminal_only.append({"n": None, "label": LASTING[offered]})

    def permissions(self):
        wanted = self.params.get("permissions") or {}
        self.asked.update(tool="permissions", title="Give more permissions for this turn",
                          grants=[f"{name}: {text_of(value)}" for name, value in wanted.items() if value])
        self.extras("permissions", *(["environmentId"] if self.params.get("environmentId") == "local" else []))
        self.choices = [ACCEPT, DECLINE, TELL]
        self.about = "the permissions it asked for"

    def question(self):
        asks = [ask for ask in self.params.get("questions") or [] if isinstance(ask, dict)]
        for ask in asks:
            options = ask.get("options") or []
            self.asked["asks"].append({
                "question": str(ask.get("question", "")), "header": str(ask.get("header", "")), "multi": False,
                "own_words": bool(ask.get("isOther")) or not options,
                "options": [{"label": str(o.get("label", "")), "description": str(o.get("description", "")), "preview": ""}
                            for o in options]})
        self.asked.update(kind="question", tool="question", title="Answer a question" if len(asks) == 1 else f"Answer {len(asks)} questions")
        self.questions = [{"id": ask.get("id"), "labels": [str(o.get("label", "")) for o in ask.get("options") or []]} for ask in asks]
        self.extras("questions", "isBlocking", "autoResolutionMs")
        if self.params.get("autoResolutionMs"):
            self.asked["body"] = f"Codex goes on by itself after {int(self.params['autoResolutionMs']) // 1000} s."
        if any(ask.get("isSecret") for ask in asks):
            self.asked["body"] = "This asks for a secret. Answer it in the terminal."
        else:
            self.choices = [choice("answer", "Send these answers", "goes_on", "primary")]

    def form(self):
        """An MCP server's form. One made of choices, yes or no, and text can be filled in here."""
        self.asked.update(tool="form", title=f"Answer {self.params.get('serverName') or 'an MCP server'}",
                          agent_note=str(self.params.get("message") or ""))
        self.extras("message", "serverName", "mode", "requestedSchema", "_meta", "environmentId")
        meta = self.params.get("_meta") if isinstance(self.params.get("_meta"), dict) else {}
        if meta.get("codex_approval_kind") == "mcp_tool_call":
            return self.mcp_call(meta)
        schema = self.params.get("requestedSchema") if self.params.get("mode") == "form" else None
        fields = schema.get("properties") if isinstance(schema, dict) else None
        made = [form_field(name, one, name in (schema.get("required") or [])) for name, one in fields.items()] if isinstance(fields, dict) else [None]
        if meta:
            self.asked["extra"].append(["_meta", text_of(meta)])
        if None in made:
            self.asked["body"] = json.dumps(self.params, ensure_ascii=False, indent=2)
            return
        if not made:  # Nothing to fill in: a plain yes or no.
            self.choices = [ACCEPT, DECLINE, CANCEL]
            return
        self.asked.update(kind="question", asks=[ask for ask, _ in made])
        self.questions = [field for _, field in made]
        self.choices = [choice("answer", "Send these answers", "goes_on", "primary"), DECLINE, CANCEL]

    def mcp_call(self, meta):
        """Codex asks before it calls an MCP tool with a form that has no fields."""
        name = str(meta.get("tool_name") or "a tool")
        self.asked.update(tool=name, title=title_of(f"mcp__{self.params.get('serverName')}__{name}"),
                          body=json.dumps(meta.get("tool_params"), ensure_ascii=False, indent=2))
        self.asked["extra"] += [[k, text_of(v)] for k, v in meta.items() if v and k not in (
            "codex_approval_kind", "persist", "tool_name", "tool_params", "tool_params_display")]
        labels = {"session": "Allow for this session", "always": "Always allow"}
        self.terminal_only = [{"n": None, "label": labels.get(kept, str(kept))} for kept in meta.get("persist") or []]
        self.choices = [ACCEPT, DECLINE]

    # What is answered.

    def outcome(self, yes, item):
        """What the finished item says about an answer: applied, superseded, or None when it does not tell.
        A call that was stopped has failed without an exit code, whether it had begun or not."""
        status, kind = item.get("status"), item.get("type")
        if status == "failed" and kind != "mcpToolCall" and item.get("exitCode") is None:
            return None
        refused = status == "declined" or (status == "failed" and kind == "mcpToolCall" and "MCP tool call" in text_of(item.get("error") or ""))
        return "applied" if refused != yes else "superseded"

    def drop_yes(self):
        """A card that was cut offers nothing that lets the call run."""
        self.choices = [one for one in self.choices if one["key"] not in ("accept", "answer")]

    def reply(self, answer):
        """(reply to the daemon, text to add to the turn first or None). Refused when it does not fit."""
        if not isinstance(answer, dict):
            raise Refused("no answer")
        key, text = answer.get("choice"), answer.get("text") or ""
        found = next((one for one in self.choices if one["key"] == key), None)
        if found is None or not isinstance(text, str) or len(text) > TEXT_LIMIT or bool(text.strip()) != (found["text"] == "required"):
            raise Refused("does not fit the question")
        steer = f"About {self.about}: the owner said no to it and wrote:\n{text}" if key == "tell" else None
        key = "decline" if key == "tell" else key
        kind = self.KINDS[self.method]
        if kind in ("command", "change"):
            return {"decision": key}, steer
        if kind == "permissions":
            wanted = {name: value for name, value in (self.params.get("permissions") or {}).items() if value}
            return {"permissions": wanted if key == "accept" else {}, "scope": "turn"}, steer
        if kind == "question":
            return {"answers": {field["id"]: {"answers": [value]} for field, value in self.values(answer.get("answers"))}}, None
        if key in ("accept", "answer"):
            content = {field["id"]: field["value"](value) for field, value in self.values(answer.get("answers"))} if self.questions else {}
            return {"action": "accept", "content": content, "_meta": None}, None
        return {"action": key, "content": None, "_meta": None}, None

    def values(self, given):
        """(field, label or own words) for each question, in order."""
        if not isinstance(given, list) or len(given) != len(self.questions):
            raise Refused("one answer per question")
        for entry, field, ask in zip(given, self.questions, self.asked["asks"]):
            if not isinstance(entry, dict) or not isinstance(entry.get("options", []), list) or not isinstance(entry.get("text") or "", str):
                raise Refused("an entry is missing")
            places, text = entry.get("options", []), entry.get("text") or ""
            text = text if text.strip() else ""
            if len(places) + bool(text) != 1 or (text and not ask["own_words"]) or len(text) > TEXT_LIMIT:
                raise Refused("options do not fit the question")
            if places and (type(places[0]) is not int or not 0 <= places[0] < len(field["labels"])):
                raise Refused("an unknown option")
            yield field, field["labels"][places[0]] if places else text


class PlanNote(Request):
    """"Implement this plan?" is a question of Codex's terminal and no request, so its card can only be read."""

    def __init__(self, thread, turn, item, cwd):
        super().__init__({"id": ("plan", thread), "method": None, "params": {"threadId": thread, "turnId": turn, "itemId": item.get("id")}}, item)
        self.cwd = cwd
        self.asked.update(kind="plan", tool="plan", title="Implement this plan?", body=str(item.get("text") or ""))

    def reply(self, answer):
        raise Refused("answered in the terminal only")


def form_field(name, schema, required):
    """(the ask, how its answer becomes a value), or None for a field the deck does not offer."""
    if not isinstance(schema, dict) or not required:
        return None  # Leaving a field out is an answer the deck has no way to give.
    kind, labels, values = schema.get("type"), [], []
    if kind == "boolean":
        labels, values = ["Yes", "No"], [True, False]
    elif kind == "string" and isinstance(schema.get("oneOf"), list):
        labels, values = [str(o.get("title") or o.get("const")) for o in schema["oneOf"]], [o.get("const") for o in schema["oneOf"]]
    elif kind == "string" and isinstance(schema.get("enum"), list):
        values = schema["enum"]
        labels = [str(label) for label in schema.get("enumNames") or values]
    elif kind != "string" or set(schema) - {"type", "title", "description", "default"}:
        return None
    if len(labels) != len(values) or len(set(labels)) != len(labels):
        return None
    ask = {"question": str(schema.get("title") or name), "header": str(schema.get("description") or ""), "multi": False,
           "own_words": not labels, "options": [{"label": label, "description": "", "preview": ""} for label in labels]}
    table = dict(zip(labels, values))
    return ask, {"id": name, "labels": labels, "value": (lambda label: table[label]) if labels else (lambda text: text)}
