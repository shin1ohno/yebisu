"""The owner's task ledger as a source of questions: JSON files whose schema is
detected from field names this file lists, and always reported. When nothing
fits, the examiner refuses instead of guessing.

Without a ledger a list does as well: a text file that the owner writes before
seeing the report, one task in a line, such as `waits: choose the colours`."""

import datetime
import json
from dataclasses import dataclass
from pathlib import Path

from .say import LEDGER, Refusal

TITLES = LEDGER[:5]
STATES = LEDGER[5:10]
TIMES = LEDGER[10:]
WORDS = {
    "finished": ("done", "completed", "complete", "closed", "merged", "finished", "succeeded", "success", "shipped", "完了"),
    "failed": ("failed", "failure", "error", "crashed", "aborted", "失敗"),
    "waits": ("blocked", "waiting", "needs_input", "needs-input", "waiting_for_owner", "awaiting", "question", "on_hold",
              "待ち", "確認待ち"),
    "working": ("in_progress", "in-progress", "inprogress", "working", "running", "active", "started", "open", "todo",
                "pending", "queued", "作業中"),
}
MAX_FILES, MAX_FILE = 5000, 64 << 20


@dataclass
class Task:
    title: str
    state: str
    at: int


@dataclass
class Ledger:
    tasks: list
    files: int
    fields: dict
    given: bool
    written: bool = False  # the owner's own list, about the end of the night
    unknown: int = 0  # tasks whose state is a word outside WORDS
    untimed: int = 0


def _objects(value, depth=0):
    """Every object that could be a task: list items, and values of a map."""
    if depth > 4:
        return
    if isinstance(value, dict):
        yield value
        for item in value.values():
            yield from _objects(item, depth + 1)
    elif isinstance(value, list):
        for item in value:
            yield from _objects(item, depth + 1)


def moment(value):
    """Milliseconds from an epoch number or an ISO time; None for the rest."""
    if isinstance(value, bool):
        return None
    if isinstance(value, (int, float)):
        for scale in (1, 1000):
            if 1_500_000_000_000 < value * scale < 4_000_000_000_000:
                return int(value * scale)
        return None
    if isinstance(value, str):
        try:
            return int(datetime.datetime.fromisoformat(value.replace("Z", "+00:00")).timestamp() * 1000)
        except ValueError:
            return None
    return None


def _word(value):
    word = value.strip().casefold().replace(" ", "_") if isinstance(value, str) else ""
    return next((state for state, words in WORDS.items() if word in words), None)


def _detect(objects):
    """The field names that most objects share, one of each kind."""
    fields = {}
    for kind, names, fits in (
            ("title", TITLES, lambda value: isinstance(value, str) and value.strip()),
            ("state", STATES, lambda value: _word(value) is not None),
            ("time", TIMES, lambda value: moment(value) is not None)):
        counts = {name: sum(1 for thing in objects if fits(thing.get(name))) for name in names}
        best = max(counts.values(), default=0)
        # The order of LEDGER decides between equals: the plainer name first.
        fields[kind] = next((name for name in names if best and counts[name] == best), None)
    if None in fields.values():
        raise Refusal("ledger")
    return fields


def written(path):
    """The owner's own list. It is as old as the file."""
    ledger = Ledger([], 1, {}, True, written=True)
    at = int(path.stat().st_mtime * 1000)
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        state, _, title = line.replace("：", ":").partition(":")
        if not title.strip():
            continue
        state = state.strip() if state.strip() in WORDS else _word(state)
        if state is None:
            ledger.unknown += 1
        else:
            ledger.tasks.append(Task(title.strip(), state, at))
    if not ledger.tasks:
        raise Refusal("ledger")
    return ledger


def read(path, given=None):
    path = Path(path).expanduser()
    if path.suffix in (".txt", ".md") and path.is_file():
        return written(path)
    files = [path] if path.is_file() else sorted(path.rglob("*.json"))[:MAX_FILES]
    objects, read_files = [], 0
    for file in files:
        try:
            if file.stat().st_size > MAX_FILE:
                continue
            value = json.loads(file.read_bytes())
        except (OSError, ValueError, RecursionError):
            continue
        read_files += 1
        objects += [thing for thing in _objects(value) if thing]
    if given:
        try:
            fields = dict(part.split("=", 1) for part in given.split(","))
            fields = {kind: fields[kind] for kind in ("title", "state", "time")}
        except (KeyError, ValueError) as error:
            raise Refusal("ledger") from error
    else:
        fields = _detect(objects)
    ledger = Ledger([], read_files, fields, bool(given))
    for thing in objects:
        if not isinstance(thing.get(fields["title"]), str) or fields["state"] not in thing:
            continue
        state, at = _word(thing[fields["state"]]), moment(thing.get(fields["time"]))
        if state is None:
            ledger.unknown += 1
        elif at is None:
            ledger.untimed += 1
        else:
            ledger.tasks.append(Task(thing[fields["title"]].strip(), state, at))
    if not ledger.tasks:
        raise Refusal("ledger")
    return ledger
