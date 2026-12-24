"""The question in full: the command, the diffs, the plan or what is asked."""

import difflib
import json
import os
import stat

DOCUMENT_LIMIT = 900 * 1024
FILE_LIMIT = 2 * 1024 * 1024


def clean(value):
    """Text that every JSON reader takes: no lone surrogates."""
    if isinstance(value, str):
        return value.encode("utf-8", "replace").decode("utf-8")
    if isinstance(value, dict):
        return {clean(str(k)): clean(v) for k, v in value.items()}
    return [clean(v) for v in value] if isinstance(value, list) else value


def read_text(path):
    """(text, None) of a regular file of bounded size, else (None, why not). Never waits on a pipe or device."""
    try:
        handle = os.open(path, os.O_RDONLY | os.O_NONBLOCK | os.O_NOCTTY | os.O_CLOEXEC)
    except FileNotFoundError:
        return None, "missing"
    except (OSError, ValueError):
        return None, "cannot be read"
    try:
        facts = os.fstat(handle)
        if not stat.S_ISREG(facts.st_mode):
            return None, "not a regular file"
        if facts.st_size > FILE_LIMIT:
            return None, f"too large to compare, {facts.st_size} bytes"
        body = b""
        while len(body) <= FILE_LIMIT:
            piece = os.read(handle, FILE_LIMIT)
            if not piece:
                break
            body += piece
    except OSError:
        return None, "cannot be read"
    finally:
        os.close(handle)
    return (None, "a binary file") if b"\0" in body else (body.decode("utf-8", "replace"), None)


def lines_of(text):
    """(lines, whether the last one ends). Only a newline ends a line."""
    lines = text.split("\n")
    return (lines[:-1], True) if lines[-1] == "" else (lines, False)


def hunks(old, new):
    """[{old_start, new_start, lines: [[mark, text]]}]. Only what lies between the equal ends is compared,
    which keeps large files quick."""
    (a, _), (b, _) = lines_of(old), lines_of(new)
    head = 0
    while head < min(len(a), len(b)) and a[head] == b[head]:
        head += 1
    tail = 0
    while tail < min(len(a), len(b)) - head and a[-1 - tail] == b[-1 - tail]:
        tail += 1
    inner_a, inner_b = a[head:len(a) - tail], b[head:len(b) - tail]
    if len(inner_a) * len(inner_b) <= 4_000_000:
        inner = difflib.SequenceMatcher(None, inner_a, inner_b, autojunk=False).get_opcodes()
    else:
        inner = [("replace", 0, len(inner_a), 0, len(inner_b))]
    codes = [("equal", 0, head, 0, head)] if head else []
    codes += [(tag, i + head, j + head, k + head, m + head) for tag, i, j, k, m in inner]
    if tail:
        codes.append(("equal", len(a) - tail, len(a), len(b) - tail, len(b)))
    matcher = difflib.SequenceMatcher(None, [], [])
    matcher.opcodes = codes
    found = []
    for group in matcher.get_grouped_opcodes(3):
        lines = []
        for tag, i, j, k, m in group:
            if tag == "equal":
                lines += [[" ", line] for line in a[i:j]]
            else:
                lines += [["-", line] for line in a[i:j]] + [["+", line] for line in b[k:m]]
        if any(mark != " " for mark, _ in lines):
            found.append({"old_start": group[0][1] + 1, "new_start": group[0][3] + 1, "lines": lines})
    return found


def ends_note(old, new):
    """The one difference that lines cannot show."""
    if old and new and lines_of(old)[1] != lines_of(new)[1]:
        return f"The {'old' if lines_of(new)[1] else 'new'} text has no newline at its end."
    return ""


def file_change(path, change, new_file=False):
    """What `change(text) -> (new text, remark)` does to the file as it is on disk now."""
    text, trouble = read_text(path)
    real = os.path.realpath(path)
    notes = [f"This is a link to {real}."] if os.path.islink(path) else []
    if text is None and trouble != "missing":
        notes.append(f"The file on disk is {trouble}, so only the new text is shown.")
    new, remark = change(text or "")
    notes += [note for note in (remark, ends_note(text or "", new)) if note]
    if text is not None and text == new:
        notes.append("The file already has this content.")
    if trouble == "missing" and not new_file:
        notes.append("The file does not exist.")
    kind = "add" if trouble == "missing" else "edit"
    return {"path": path, "change": kind, "note": " ".join(notes), "hunks": hunks(text or "", new)}


def replaced(edits):
    """Claude Code's edits in order. A text that is not found is shown as asked, and the remark says so."""
    def change(text):
        missing = 0
        for edit in edits:
            old, new = str(edit.get("old_string", "")), str(edit.get("new_string", ""))
            if old and old not in text:
                missing += 1
                text += f"\n[text to replace, not found in the file]\n{old}\n[new text]\n{new}\n"
            else:
                text = new + text if not old else text.replace(old, new, -1 if edit.get("replace_all") else 1)
        return text, f"{missing} text(s) to replace were not found in the file; they are at the end." if missing else ""
    return change


def cell_change(data, path):
    text, trouble = read_text(path)
    old, name, mode = "", str(data.get("cell_id") or data.get("cell_number") or "first"), data.get("edit_mode") or "replace"
    try:
        if text is not None and mode != "insert":
            for number, cell in enumerate(json.loads(text)["cells"]):
                if name in (cell.get("id"), f"cell-{number}", str(number)):
                    old = "".join(cell["source"])
    except (ValueError, KeyError, TypeError):
        trouble = "not a notebook"
    new = "" if mode == "delete" else str(data.get("new_source", ""))
    note = f"Cell {name}: {mode}." + (f" The notebook is {trouble}." if trouble else "")
    return {"path": path, "change": "edit", "note": note, "hunks": hunks(old, new)}


TITLES = {
    "Bash": "Run a command", "PowerShell": "Run a command", "Write": "Write a file", "Edit": "Edit a file",
    "MultiEdit": "Edit a file", "NotebookEdit": "Edit a notebook", "Read": "Read a file", "WebFetch": "Fetch a web page",
    "WebSearch": "Search the web", "AskUserQuestion": "Answer a question", "ExitPlanMode": "Approve a plan",
    "Agent": "Start a subagent", "Task": "Start a subagent", "Skill": "Use a skill", "Glob": "Look for files",
    "Grep": "Search in files",
}
LITERAL = {"Bash": "command", "PowerShell": "command", "WebFetch": "url", "WebSearch": "query", "Read": "file_path"}


def title_of(tool):
    parts = tool.split("__", 2)
    if len(parts) == 3 and parts[0] == "mcp":
        return f"Use {parts[2]} of {parts[1]}"
    return TITLES.get(tool, f"Use {tool}")


def rest_of(data, known):
    """Every input the card does not show elsewhere, as it came."""
    return [[str(k), v if isinstance(v, str) else json.dumps(v, ensure_ascii=False)] for k, v in data.items() if k not in known]


def project_of(folder):
    """The repository that holds this folder, else the folder."""
    place = folder = os.path.realpath(folder)
    while os.path.dirname(place) != place:
        if os.path.exists(os.path.join(place, ".git")):
            return place
        place = os.path.dirname(place)
    return folder


def inside(path, folder):
    path, folder = os.path.realpath(path), os.path.realpath(folder)
    return os.path.commonpath([path, folder]) == folder


def warnings_of(paths, cwd, session_cwd):
    """What neither dialog shows reliably: a file outside the project, a call that runs outside it."""
    project = project_of(session_cwd)
    found = [{"code": "outside_project", "path": os.path.realpath(path)} for path in paths if not inside(path, project)]
    if not inside(cwd, project):
        found.append({"code": "other_directory", "path": os.path.realpath(cwd)})
    return found


def describe(tool, data, cwd, session_cwd):
    """The whole question, before its size is bounded."""
    asked = {"kind": "permission", "tool": tool, "title": title_of(tool), "agent_note": "", "command": "", "body": "",
             "files": [], "asks": [], "grants": [], "extra": [], "warnings": [], "context": "", "terminal_text": "",
             "truncated": False}
    given = data.get("file_path") or data.get("notebook_path")
    path = os.path.join(cwd, os.path.expanduser(str(given))) if given else None
    known = {"file_path", "notebook_path"} if tool != "Read" else set()
    if tool in LITERAL:
        asked["command"] = str(data.get(LITERAL[tool], ""))
        known.add(LITERAL[tool])
        if tool in ("Bash", "PowerShell"):
            known.add("description")
            asked["agent_note"] = str(data.get("description") or "")
            if data.get("dangerouslyDisableSandbox"):
                asked["grants"].append("Runs outside Claude Code's sandbox")
    elif tool == "Write" and path:
        known.add("content")
        asked["files"] = [file_change(path, lambda _: (str(data.get("content", "")), ""), new_file=True)]
    elif tool in ("Edit", "MultiEdit") and path:
        edits = [e for e in data.get("edits") or [data] if isinstance(e, dict)]
        known.update(("old_string", "new_string", "edits"))
        known.update(["replace_all"] if tool == "Edit" and not data.get("replace_all") else [])
        asked["files"] = [file_change(path, replaced(edits), new_file=not edits[0].get("old_string") if edits else False)]
    elif tool == "NotebookEdit" and path:
        known.update(("new_source", "cell_id", "edit_mode"))
        asked["files"] = [cell_change(data, path)]
    elif tool == "AskUserQuestion":
        asked["kind"] = "question"
        known.add("questions")
        for ask in data.get("questions") or []:
            asked["asks"].append({
                "question": str(ask.get("question", "")), "header": str(ask.get("header", "")),
                "multi": bool(ask.get("multiSelect")), "own_words": True,
                "options": [{key: str(option.get(key) or "") for key in ("label", "description", "preview")}
                            for option in ask.get("options") or []]})
        if len(asked["asks"]) != 1:
            asked["title"] = f"Answer {len(asked['asks'])} questions"
    elif tool == "ExitPlanMode":
        asked.update(kind="plan", body=str(data.get("plan", "")))
        known.update(("plan", "planFilePath", "allowedPrompts"))
        for allowed in data.get("allowedPrompts") or []:
            asked["grants"].append(" ".join(str(v) for v in allowed.values()) if isinstance(allowed, dict) else str(allowed))
    else:
        known = set()
        asked["body"] = json.dumps(data, ensure_ascii=False, indent=2)
        asked["extra"], data = [], {}
    asked["extra"] = rest_of(data, known)
    asked["warnings"] = warnings_of([path] if path and asked["kind"] == "permission" else [], cwd, session_cwd)
    return asked


def cut_lines(change, budget):
    """The first lines of a file's change that fit in this many bytes. Whether something was left out."""
    left, kept = budget, []
    for hunk in change["hunks"]:
        lines = []
        for mark, text in hunk["lines"]:
            left -= len(text.encode("utf-8")) + 12
            if left < 0:
                break
            lines.append([mark, text])
        if lines:
            kept.append(dict(hunk, lines=lines))
        if left < 0:
            hidden = sum(len(h["lines"]) for h in change["hunks"]) - sum(len(h["lines"]) for h in kept)
            change["note"] = (change["note"] + f" {hidden} more lines are not shown.").strip()
            change["hunks"] = kept
            return True
    return False


def cut_text(text, budget):
    body = text.encode("utf-8")
    if len(body) <= budget:
        return text
    return body[:budget].decode("utf-8", "ignore") + f"\n[{len(body) - budget} more bytes are not shown]"


def fit(card, wrap):
    """Cut the card until `wrap(card)`, its whole document, is within the limit: files first, a command never.
    False when it cannot be made to fit."""
    asked = card["question"]
    asked["context"], budget = cut_text(asked["context"], 16 * 1024), DOCUMENT_LIMIT
    whole = json.loads(json.dumps(asked["files"]))
    while len(wrap(card)) > DOCUMENT_LIMIT and budget > 1024:
        budget //= 2
        asked["files"] = json.loads(json.dumps(whole))
        for change in asked["files"]:
            asked["truncated"] |= cut_lines(change, budget // len(whole))
    budget = DOCUMENT_LIMIT
    texts = {key: asked[key] for key in ("body", "terminal_text", "context", "agent_note")}
    extra = asked["extra"]
    while len(wrap(card)) > DOCUMENT_LIMIT and budget > 1024:
        budget //= 2
        asked["truncated"] = True
        asked.update({key: cut_text(text, budget) for key, text in texts.items()})
        asked["extra"] = [[name, cut_text(text, budget // len(extra))] for name, text in extra]
    return len(wrap(card)) <= DOCUMENT_LIMIT
