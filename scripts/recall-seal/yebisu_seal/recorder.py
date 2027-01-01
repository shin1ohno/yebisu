"""The recorder, seen only through its command line (docs/night-replay.md).

Its output is untrusted and private: it is bounded, parsed, and never shown.
"""

import hashlib
import json
import os
import shutil
import subprocess
import tempfile
import threading
from dataclasses import dataclass, field

from . import system
from .home import clean_environment
from .say import Refusal
from .segments import Gap, read_export

MAX_OUTPUT = 256 << 20
SHORTEST = 4  # characters of a quote; fewer are on almost every screen
OUTCOMES = ("unwatched", "waits", "failed", "stopped", "ended", "finished", "working", "other")
UNKNOWN = "unknown"  # at work when its recording stopped, which has a count of its own


class RecorderFailed(Exception):
    pass


@dataclass
class Recorded:
    uid: str
    record: dict
    first: int
    last: int
    gaps: object  # a list of Gap, or None when only their number was given

    def is_terminal(self, core, address, created):
        record = self.record
        return (record.get("address") == address and record.get("created", record.get("created_ms")) == created
                and record.get("core") in (core, None, ""))


@dataclass
class Hit:
    uid: str
    at: int
    seq: object
    text: str


@dataclass
class Line:
    """One statement of the report, and the places that show it."""

    places: list  # (uid, moment, number, quote), empty when it has none
    by: str = "screen"
    fact: dict = field(default_factory=dict)


@dataclass
class Report:
    """What `report --json` says, as far as it can be checked."""

    lines: list = field(default_factory=list)
    rows: list = field(default_factory=list)  # (uid, outcome, the names it goes by)
    malformed: int = 0  # rows and lines that nobody can read
    dropped: int = 0  # rows without a proof
    omitted: int = 0  # rows for which there was no room; the counts have them
    unlisted: int = 0
    counts: dict = field(default_factory=dict)
    missing: list = field(default_factory=list)  # (first, last, the terminals, none for all)


def _count(value):
    return value if isinstance(value, int) and not isinstance(value, bool) and value > 0 else 0


def _moment(value):
    if isinstance(value, dict):
        value = value.get("at")
    return int(value or 0)


class Recorder:
    def __init__(self, command):
        self.command = list(command)
        if not self.command or not shutil.which(self.command[0]):
            raise Refusal("no_recorder")
        self._digests, self._gaps, self._gap_lock = {}, {}, threading.Lock()

    def files(self):
        """Every program and script that the command names."""
        found = []
        for word in self.command:
            path = shutil.which(word) or (word if os.path.isfile(word) else None)
            if path:
                found.append(os.path.realpath(path))
        return found

    def pid(self):
        """The daemon, or None when it is not running on this host."""
        try:
            pid = self.status().get("pid")
        except (RecorderFailed, Refusal):
            pid = None
        if not isinstance(pid, int) or isinstance(pid, bool):
            # Several may run, each with a state of its own. Ours is the one
            # that runs our program; a stranger is only taken when alone.
            found = [pid for path in self.files() for pid in system.find(path)]
            pid = next((pid for pid in found if self.is_ours(system.programs(pid))), found[0] if len(set(found)) == 1 else None)
        return pid if system.usage(pid) else None

    def is_ours(self, running):
        """Whether these are programs that the command names. An installed copy
        of the same program is the same program."""
        files = self.files()
        known = {*files, *map(self.digest, files)}
        return any(path in known or content in known for path, content in running)

    def build(self, pid=None):
        """A digest of the programs behind the command and of the daemon that
        runs: another build is another recorder. None while none is running.

        The daemon has to be one of the files that the command names. Else the
        command is a way to somewhere, and what is at its end is not known.
        """
        pid = pid or self.pid()
        if pid is None:
            return None
        files, running = self.files(), system.programs(pid)
        if not self.is_ours(running):
            raise Refusal("unidentified")
        whole = hashlib.sha256()
        for path in files:
            whole.update(self.digest(path).encode())
        for _, content in running:
            whole.update(content.encode())
        return whole.hexdigest()

    def digest(self, path):
        info = os.stat(path)
        key = (info.st_mtime_ns, info.st_size)
        if self._digests.get(path, (None,))[0] != key:
            self._digests[path] = key, system.digest(path)
        return self._digests[path][1]

    def run(self, *arguments, timeout=120):
        try:
            process = subprocess.Popen(
                [*self.command, *map(str, arguments)], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                stderr=subprocess.DEVNULL, env=clean_environment(), cwd="/")
        except OSError as error:
            raise RecorderFailed from error
        timer = threading.Timer(timeout, process.kill)
        timer.start()
        try:
            out = process.stdout.read(MAX_OUTPUT + 1)
            if len(out) > MAX_OUTPUT:
                process.kill()
            code = process.wait()
        finally:
            timer.cancel()
            process.stdout.close()
            if process.poll() is None:
                process.kill()
                process.wait()
        if code != 0 or len(out) > MAX_OUTPUT:
            raise RecorderFailed
        return out

    def _objects(self, command, *arguments, timeout=120):
        out = self.run(command, *arguments, timeout=timeout)
        try:
            rows = [json.loads(line) for line in out.splitlines() if line.strip()]
        except ValueError as error:
            raise Refusal("contract", command) from error
        if not all(isinstance(row, dict) for row in rows):
            raise Refusal("contract", command)
        return rows

    def terminals(self, first=None, last=None):
        times = [part for name, at in (("--from", first), ("--to", last)) if at is not None for part in (name, at)]
        found = []
        for row in self._objects("terminals", *times, "--json"):
            record = row.get("record", row)
            if not isinstance(row.get("uid"), str) or not isinstance(record, dict):
                raise Refusal("contract", "terminals")
            gaps = row.get("gaps")
            try:
                gaps = [Gap(str(gap.get("cause")), _moment(gap["from"]), _moment(gap["to"]), gap.get("lines"))
                        for gap in gaps] if isinstance(gaps, list) else None
                found.append(Recorded(row["uid"], record, _moment(row.get("first")), _moment(row.get("last")), gaps))
            except (KeyError, TypeError, ValueError, AttributeError) as error:
                raise Refusal("contract", "terminals") from error
        return found

    def report_text(self, first, last):
        return self.run("report", "--from", first, "--to", last).decode("utf-8", "replace")

    def report(self, first, last):
        """Everything the report says as JSON. Nothing is passed over in
        silence: what cannot be read is counted.

        A row either has `evidence` itself or `facts`, each a line with its own.
        """
        report = Report()
        for thing in self._objects("report", "--from", first, "--to", last, "--json"):
            whole = isinstance(thing.get("rows"), list)
            if whole:
                self._foot(report, thing)
            for row in thing["rows"] if whole else [thing]:
                if not isinstance(row, dict) or str(row.get("outcome")).replace(" ", "_") not in OUTCOMES:
                    report.malformed += 1
                    continue
                names = [name for name in (row.get("task"), row.get("terminal")) if isinstance(name, str) and name.strip()]
                outcome = row["outcome"].replace(" ", "_")
                stopped = outcome == "working" and row.get("unknown_since") is not None
                report.rows.append((str(row.get("uid")), UNKNOWN if stopped else outcome, names))
                facts = row.get("facts")
                for line in facts if isinstance(facts, list) and facts else [row]:
                    if isinstance(line, dict):
                        report.lines.append(self._line(line))
                    else:
                        report.malformed += 1
        return report

    @staticmethod
    def _foot(report, thing):
        counts = thing.get("counts") if isinstance(thing.get("counts"), dict) else {}
        report.counts = {name: _count(counts.get(name)) for name in (*OUTCOMES, UNKNOWN) if name in counts}
        report.unlisted += _count(counts.get("unlisted"))
        report.dropped += _count(thing.get("dropped"))
        report.omitted += _count(thing.get("omitted"))
        for gap in thing["missing"] if isinstance(thing.get("missing"), list) else []:
            try:
                uids = {str(uid) for uid in gap.get("uids") or []}
                report.missing.append((_moment(gap["from"]), _moment(gap["to"]), uids))
            except (AttributeError, KeyError, TypeError, ValueError):
                report.malformed += 1

    @staticmethod
    def _line(line):
        evidence, places = line.get("evidence"), []
        by = str(evidence.get("by") or "screen") if isinstance(evidence, dict) else "screen"
        for piece in evidence if isinstance(evidence, list) else [evidence]:
            if not isinstance(piece, dict):
                continue
            place = piece.get("place") if isinstance(piece.get("place"), dict) else piece
            if isinstance(place.get("uid"), str) and "at" in place and isinstance(piece.get("quote"), str):
                places.append((place["uid"], _moment(place["at"]), place.get("seq"), piece["quote"]))
        return Line(places, by, line["fact"] if isinstance(line.get("fact"), dict) else {})

    def search(self, words, limit=1000):
        hits = []
        for row in self._objects("search", "--limit", limit, "--json", "--", words, timeout=30):
            try:
                hits.append(Hit(str(row["uid"]), _moment(row["at"]), row.get("seq"), str(row.get("text", ""))))
            except (KeyError, TypeError, ValueError) as error:
                raise Refusal("contract", "search") from error
        return hits

    def screen(self, uid, at, seq=None):
        place = [uid, at] + ([seq] if seq is not None else [])
        return self.run("screen", *place, timeout=60).decode("utf-8", "replace")

    def export(self, uid, into):
        """The terminal's segments in a new directory under `into`.

        Not under the examiner's home: the path would be in the recorder's
        arguments. The caller removes it.
        """
        directory = tempfile.mkdtemp(prefix="export-", dir=into)
        self.run("export", uid, directory, timeout=600)
        return directory

    def gaps(self, terminal):
        """Its declared gaps; from an export when `terminals` only counts them."""
        if terminal.gaps is not None:
            return terminal.gaps
        with self._gap_lock:
            if terminal.uid not in self._gaps:
                with tempfile.TemporaryDirectory(prefix="seal-") as into:
                    self._gaps[terminal.uid] = read_export(self.export(terminal.uid, into)).gaps
            return self._gaps[terminal.uid]

    def status(self):
        rows = self._objects("status", "--json", timeout=20)
        return rows[0] if rows else {}

    def switch(self, uid, on):
        self.run("resume" if on else "pause", uid, timeout=30)
