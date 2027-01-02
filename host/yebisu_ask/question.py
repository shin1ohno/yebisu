"""The question in full: the command, the diffs, the plan or what is asked."""

import difflib
import json
import os
import re
import stat
import time

DOCUMENT_LIMIT = 900 * 1024
FILE_LIMIT = 2 * 1024 * 1024
LINES = DOCUMENT_LIMIT // 12  # No document holds more lines than this.
COMPARE = 1  # Seconds for one comparison. Files of many equal lines take minutes.
STRAIGHT = str.maketrans("\u2018\u2019\u201c\u201d", "''\"\"")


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


class TooSlow(Exception):
    pass


class Matcher(difflib.SequenceMatcher):
    end = None

    def find_longest_match(self, *given):
        if self.end is None:
            self.end = time.monotonic() + COMPARE
        if time.monotonic() > self.end:
            raise TooSlow
        return super().find_longest_match(*given)


def codes_between(a, b):
    """difflib's codes, or one replacement of everything when finding better ones takes too long."""
    if len(a) * len(b) <= 4_000_000:
        try:
            return Matcher(None, a, b, autojunk=False).get_opcodes()
        except TooSlow:
            pass
    return [("replace", 0, len(a), 0, len(b))]


def hunks(old, new, room=None):
    """([{old_start, new_start, lines: [[mark, text]]}], number of lines left out for want of room).
    Only what lies between the equal ends is compared, which keeps large files quick."""
    (a, _), (b, _) = lines_of(old), lines_of(new)
    head = 0
    while head < min(len(a), len(b)) and a[head] == b[head]:
        head += 1
    tail = 0
    while tail < min(len(a), len(b)) - head and a[-1 - tail] == b[-1 - tail]:
        tail += 1
    inner = codes_between(a[head:len(a) - tail], b[head:len(b) - tail])
    codes = [("equal", 0, head, 0, head)] if head else []
    codes += [(tag, i + head, j + head, k + head, m + head) for tag, i, j, k, m in inner]
    if tail:
        codes.append(("equal", len(a) - tail, len(a), len(b) - tail, len(b)))
    matcher = difflib.SequenceMatcher(None, [], [])
    matcher.opcodes = codes
    found, cut, room = [], 0, len(a) + len(b) if room is None else room
    for group in matcher.get_grouped_opcodes(3):
        if all(tag == "equal" for tag, *_ in group):
            continue
        lines = []
        for tag, i, j, k, m in group:
            for mark, text, begin, end in ([(" ", a, i, j)] if tag == "equal" else [("-", a, i, j), ("+", b, k, m)]):
                stop = min(end, begin + room)
                lines += [[mark, line] for line in text[begin:stop]]
                room, cut = room - (stop - begin), cut + end - stop
        if lines:
            found.append({"old_start": group[0][1] + 1, "new_start": group[0][3] + 1, "lines": lines})
    return found, cut


def ends_note(old, new):
    """The one difference that lines cannot show."""
    if old and new and lines_of(old)[1] != lines_of(new)[1]:
        return f"The {'old' if lines_of(new)[1] else 'new'} text has no newline at its end."
    return ""


def shown_change(path, kind, notes, old, new):
    """A file on the card. `cut`, the number of lines left out, is for `fit` alone."""
    found, cut = hunks(old, new, LINES)
    return {"path": path, "change": kind, "note": " ".join(note for note in notes if note), "hunks": found, "cut": cut}


def link_note(path, project):
    """Names the real file when a link inside the project leads to it, in whatever part of the path the link is."""
    real, place, rest = os.path.realpath(path), path, []
    above = []
    while os.path.dirname(place) != place:
        place, last = os.path.split(place)
        rest.insert(0, last)
        if os.path.realpath(place) == project:
            above = list(rest)  # The outermost one counts: the project itself may be reached through a link.
    return f"This is a link to {real}." if above and os.path.join(project, *above) != real else ""


def file_change(path, project, change, new_file=False):
    """What `change(text or None) -> (old text, new text, remark)` does to the file as it is on disk now."""
    text, trouble = read_text(path)
    notes = [link_note(path, project)]
    if text is None and trouble != "missing":
        notes.append(f"The file on disk is {trouble}, so it is not compared.")
    old, new, remark = change("" if trouble == "missing" else text)
    notes += [remark, ends_note(old, new)]
    if text is not None and old == new:
        notes.append("The file already has this content.")
    if trouble == "missing" and not new_file:
        notes.append("The file does not exist.")
    return shown_change(path, "add" if trouble == "missing" else "edit", notes, old, new)


def replaced(edits):
    """Claude Code's edits in order, found the way it finds them: line ends count as one kind, and straight quotes
    match curly ones. A text that is not found is shown as asked, and the remark says so."""
    def change(text):
        if text is None:
            asked = [[str(edit.get(key, "")) for edit in edits] for key in ("old_string", "new_string")]
            return "\n".join(asked[0]), "\n".join(asked[1]), ""
        text = before = text.replace("\r\n", "\n")
        missing, curly = 0, False
        for edit in edits:
            old, new = (str(edit.get(key, "")).replace("\r\n", "\n") for key in ("old_string", "new_string"))
            if old and old not in text and old.translate(STRAIGHT) in text.translate(STRAIGHT):
                at, curly = text.translate(STRAIGHT).index(old.translate(STRAIGHT)), True
                old = text[at:at + len(old)]
            if old and old not in text:
                missing += 1
                text += f"\n[text to replace, not found in the file]\n{old}\n[new text]\n{new}\n"
            else:
                text = new + text if not old else text.replace(old, new, -1 if edit.get("replace_all") else 1)
        notes = [f"{missing} text(s) to replace were not found in the file; they are at the end."] if missing else []
        notes += ["The file has curly quotes there, and Claude Code writes the new text with curly quotes too."] if curly else []
        return before, text, " ".join(notes)
    return change


def cell_change(data, path, project):
    text, trouble = read_text(path)
    old, name, mode = "", str(data.get("cell_id") or ""), data.get("edit_mode") or "replace"
    try:
        cells = json.loads(text)["cells"] if text is not None else []
        place = next((n for n, cell in enumerate(cells) if cell.get("id") == name), None)  # As Claude Code finds it.
        if place is None and re.match(r"cell-\d+$", name):
            place = int(name[5:])
        if mode != "insert" and text is not None:
            if place is not None and place < len(cells):
                old = "".join(cells[place]["source"])
            else:
                trouble = "without such a cell"
    except (ValueError, KeyError, TypeError, AttributeError, RecursionError):
        trouble = "not a notebook"
    new = "" if mode == "delete" else str(data.get("new_source", ""))
    what = f"Cell {name}: {mode}." if mode != "insert" else f"Cell {name}: insert a new one after it." if name else "insert a new first cell."
    notes = [link_note(path, project), what, f"The notebook is {trouble}." if trouble else ""]
    return shown_change(path, "edit", notes, old, new)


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
    known, project = {"file_path", "notebook_path"} if tool != "Read" else set(), project_of(session_cwd)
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
        asked["files"] = [file_change(path, project, lambda text: (text or "", str(data.get("content", "")), ""), new_file=True)]
    elif tool in ("Edit", "MultiEdit") and path:
        edits = [e for e in data.get("edits") or [data] if isinstance(e, dict)]
        known.update(("old_string", "new_string", "edits"))
        known.update(["replace_all"] if tool == "Edit" and not data.get("replace_all") else [])
        asked["files"] = [file_change(path, project, replaced(edits), new_file=not edits[0].get("old_string") if edits else False)]
    elif tool == "NotebookEdit" and path:
        known.update(("new_source", "cell_id", "edit_mode"))
        asked["files"] = [cell_change(data, path, project)]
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
    """(the change with its first lines that fit in this many bytes, whether something was left out)."""
    left, kept, hidden = budget, [], change.get("cut", 0)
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
            hidden += sum(len(h["lines"]) for h in change["hunks"]) - sum(len(h["lines"]) for h in kept)
            break
    note = f"{change['note']} {hidden} more lines are not shown.".strip() if hidden else change["note"]
    return {"path": change["path"], "change": change["change"], "note": note, "hunks": kept}, bool(hidden)


def cut_text(text, budget):
    body = text.encode("utf-8")
    if len(body) <= budget:
        return text
    return body[:budget].decode("utf-8", "ignore") + f"\n[{len(body) - budget} more bytes are not shown]"


def fit(card, wrap):
    """Cut the card until `wrap(card)`, the bytes of its document, is within the limit: files first, a command never.
    False when it cannot be made to fit."""
    asked = card["question"]
    asked["context"], budget = cut_text(asked["context"], 16 * 1024), DOCUMENT_LIMIT
    whole = asked["files"]

    def show(budget):
        cut = [cut_lines(change, budget // len(whole)) for change in whole]
        asked["files"] = [change for change, _ in cut]
        asked["truncated"] |= any(missing for _, missing in cut)

    show(budget)
    while wrap(card) > DOCUMENT_LIMIT and budget > 1024:
        budget //= 2
        show(budget)
    budget = DOCUMENT_LIMIT
    texts = {key: asked[key] for key in ("body", "terminal_text", "context", "agent_note")}
    extra = asked["extra"]
    while wrap(card) > DOCUMENT_LIMIT and budget > 1024:
        budget //= 2
        asked["truncated"] = True
        asked.update({key: cut_text(text, budget) for key, text in texts.items()})
        asked["extra"] = [[name, cut_text(text, budget // len(extra))] for name, text in extra]
    return wrap(card) <= DOCUMENT_LIMIT
