"""The command line of docs/night-replay.md, answered from a file of events.

`fake/recorder.py --state DIR [--defects A,B] <command> ...` is run like the
real one; the tests call `Fake.answer` in their own process for speed.

Defects: those of `fake/defects.py`, and lose, declare, wrong_moment, unindexed,
deaf, leak, bad_evidence, wrong_report, overmask, damaged; and in `run`, on a
real core: resize (an observer that forgets what a core restart does), lead (a
viewer with a size), slow.
"""

import base64
import bisect
import hashlib
import json
import os
import re
import signal
import sys
import time
from pathlib import Path

if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from fake import defects as defects_
from fake.emulator import Emulator
from yebisu_seal.segments import CAUSES
from yebisu_seal.text import squeeze

HOST = "00" * 16
_SGR = rb"(?:\x1b\[[0-9;]*m)*"
_SECRETS = [
    re.compile(b"".join(bytes(re.escape(chr(c)), "ascii") + _SGR for c in mark) + rb"(?:[A-Za-z0-9_-]" + _SGR + rb"){12,}")
    for mark in (b"ghp_", b"sk-ant-", b"AKIA")] + [re.compile(rb"(?<=PASSWORD=)[^\s\x1b]+")]
_WORD = re.compile(rb"(\x1b\[[0-9;?]*[A-Za-z])|([\xe3-\xe9][\x80-\xbf]{2})|[A-Za-z]")
_COLOR = re.compile(rb"(\x1b\[[0-9;]*m)")


def mask(data):
    """Every character of a secret becomes `*`; the colours in it stay."""
    def stars(match):
        return b"".join(part if part.startswith(b"\x1b") else b"*" * len(part) for part in _COLOR.split(match[0]))

    values = {_COLOR.sub(b"", match[0]) for rule in _SECRETS for match in rule.finditer(data)}
    for rule in _SECRETS:
        data = rule.sub(stars, data)
    # A drawing breaks a wrapped value in two: its known pieces go as well.
    data = bytearray(data)
    for value in values:
        for first in range(len(value) - 7):
            while (at := data.find(value[first:first + 8])) >= 0:
                data[at:at + 8] = b"*" * 8
                end = first + 8
                while end < len(value) and data[at + end - first:at + end - first + 1] == value[end:end + 1]:
                    data[at + end - first] = 42
                    end += 1
    return bytes(data)


def masked(events):
    """Masks a stream as a whole: a secret may be cut in two by its events."""
    kinds = ("output", "paint")
    whole, at, out = mask(b"".join(value for _, kind, value in events if kind in kinds)), 0, []
    for moment, kind, value in events:
        if kind in kinds:
            value = whole[at:at + len(value)]
            at += len(value)
        out.append([moment, kind, value])
    return out


def number(value):
    out = bytearray()
    while value >= 128:
        out.append(value & 127 | 128)
        value >>= 7
    return bytes(out + bytes([value]))


def stored(body):
    """A zstd frame that only stores."""
    out = b"\x28\xb5\x2f\xfd\xa0" + len(body).to_bytes(4, "little")
    pieces = [body[at:at + (100 << 10)] for at in range(0, len(body), 100 << 10)] or [b""]
    for index, piece in enumerate(pieces):
        out += ((len(piece) << 3) | (index == len(pieces) - 1)).to_bytes(3, "little") + piece
    return out


PART = 1024  # the recorder keeps drawings in parts of a screen or 4096 bytes


def parted(events):
    """What is behind the first part of a drawing is stored as output."""
    for at, kind, value in events:
        if kind != "paint":
            yield [at, kind, value]
            continue
        yield [at, kind, value[:PART]]
        for begin in range(PART, len(value), PART):
            yield [at, "output", value[begin:begin + PART]]


class Terminal:
    """One recording: `events` are `[at, kind, value]`, numbered by place."""

    def __init__(self, meta, events, defects):
        self.meta, self.defects, self.shots = meta, defects, None
        self.events = list(parted(defects_.spoil(self.spoiled(events), meta, defects)))

    def spoiled(self, events):
        out, lose, turn, lost = [], self.defects & {"lose", "declare"}, 0, None
        true = Emulator(self.meta["cols"], self.meta["rows"])
        for at, kind, value in events if "leak" in self.defects else masked(events):
            if kind == "output":
                turn += 1
                if "overmask" in self.defects and turn % 12 == 0:
                    value = _WORD.sub(lambda match: match[1] or ("＊".encode() if match[2] else b"*"), value)
                if "declare" in lose:
                    true.feed(value)
                if lose and turn % 40 in range(17, 23):
                    lost = lost or at
                    continue
                if lost and "declare" in lose:
                    # As the contract has it: the gap, then the screen anew.
                    out.append([at, "gap", {"cause": "link_lost", "from": lost, "to": at, "lines": None}])
                    out.append([at, "paint", true.drawing()])
                    lost = None
                    continue
            out.append([at, kind, value])
        if lost and "declare" in lose:
            out.append([at, "gap", {"cause": "link_lost", "from": lost, "to": at, "lines": None}])
        return out

    def replay(self):
        """The screen after every event, and all text in the order it came.
        Only when somebody asks: most commands need neither."""
        if self.shots is not None:
            return self
        emulator = Emulator(self.meta["cols"], self.meta["rows"])
        self.shots, self.index, self.places, size, last = [], [], [], 0, []
        for seq, (_, kind, value) in enumerate(self.events):
            if kind == "paint":
                emulator.reset()
            if kind in ("output", "paint"):
                emulator.feed(value)
            elif kind == "size":
                emulator.resize(*value)
            lines = emulator.screen().split("\n") if kind in ("output", "paint", "size") else last
            fresh = squeeze("".join(line for line in lines if line not in last)) if lines is not last else ""
            if fresh:
                self.index.append(fresh)
                size += len(fresh)
                self.places.append((size, seq))
            last = lines
            self.shots.append("\n".join(lines))
        self.index = "".join(self.index)
        return self

    def at(self, moment, seq=None):
        if seq is None:
            seq = bisect.bisect_right([event[0] for event in self.events], moment) - 1
        shots = self.replay().shots
        return shots[max(0, min(seq, len(shots) - 1))]

    def find(self, words, limit):
        self.replay()
        start, hits = 0, []
        while len(hits) < limit and (at := self.index.find(words, start)) >= 0:
            seq = self.places[bisect.bisect_left(self.places, (at + len(words),))][1]
            if not hits and words not in squeeze(self.shots[seq]):
                start = at + 1  # the end of one text and the start of the next
                continue
            hits.append((seq, self.index[max(0, at - 20):at + len(words) + 20]))
            start = at + len(words)
        return hits

    def gaps(self):
        return [value for _, kind, value in self.events if kind == "gap"]


class Fake:
    def __init__(self, state, defects=()):
        self.state, self.defects, self.terminals, self.sizes = Path(state), set(defects), {}, None

    def load(self):
        sizes = [(path.name, path.stat().st_size) for path in sorted(self.state.glob("*.events"))]
        if sizes != self.sizes:
            self.sizes, self.terminals = sizes, {}
            for path in sorted(self.state.glob("*.events")):
                with open(path, encoding="utf-8") as rows:
                    rows = [json.loads(row) for row in rows if row.endswith("\n")]
                if not rows:
                    continue  # just being created
                meta, *events = rows
                events = [[at, kind, base64.b64decode(value) if kind in ("output", "paint") else value]
                          for at, kind, value in events]
                self.terminals[meta["uid"]] = Terminal(meta, events, self.defects)
        return self.terminals

    def answer(self, *words):
        """The bytes a command prints, or None when it refuses."""
        words = [str(word) for word in words]
        return defects_.answer(self, words[0], words[1:], getattr(self, "do_" + words[0]))

    def rows(self, rows):
        return "".join(json.dumps(row, ensure_ascii=False) + "\n" for row in rows).encode()

    def do_status(self, _):
        try:
            pid = int((self.state / "pid").read_text())
        except OSError:
            return None
        return self.rows([{"recording": True, "pid": pid}])

    def do_terminals(self, _):
        return self.rows({
            "uid": uid, "record": one.meta["record"], "first": one.events[0][0], "last": one.events[-1][0],
            "segments": 1, "gaps": one.gaps()} for uid, one in self.load().items() if one.events)

    def do_search(self, words):
        limit, wanted = int(words[words.index("--limit") + 1]), squeeze(words[-1])
        if "deaf" in self.defects and len(wanted) > 9:
            return b""
        hits = []
        for uid, one in self.load().items():
            for seq, text in one.find(wanted, limit - len(hits)):
                if "unindexed" in self.defects and seq % 8 == 3:
                    continue
                at = one.events[seq][0]
                if "wrong_moment" in self.defects:
                    seq, at = 0, one.events[0][0]
                hits.append({"uid": uid, "at": at, "seq": seq, "until": at, "text": text, "from": 0, "to": 0})
        return self.rows(hits)

    def do_screen(self, words):
        one = self.load().get(words[0])
        return one.at(int(words[1]), int(words[2]) if len(words) > 2 else None).encode() if one else None

    def do_report(self, words):
        facts = json.loads((self.state / "report.json").read_bytes())
        if "wrong_report" in self.defects:
            facts = {**facts, "text": "nothing happened\n"}
        if "--json" not in words:
            count = len([one for one in self.load().values() if one.events])
            return (facts["text"] + f"finished: {count}, t\n").encode()
        rows = []
        for uid, one in self.load().items():
            seq = len(one.replay().events) - 1
            if "\x1b" in one.shots[seq]:
                continue
            quote = max(one.shots[seq].split("\n"), key=len).strip()
            if not quote:
                continue
            if "bad_evidence" in self.defects:
                quote += "x"
            place = {"uid": uid, "at": one.events[seq][0], "seq": seq}
            proof = {"fact": {"is": "done"}, "evidence": {"place": place, "quote": quote}}
            blank = {"fact": {"is": "idle"}, "evidence": {"place": {**place, "at": one.events[0][0], "seq": 0}, "quote": ""}}
            rows.append({"outcome": "finished", "uid": uid, "task": "t", "facts": [proof, blank]})
        rows += facts.get("rows", [])
        count = {name: sum(row["outcome"] == name for row in rows) for name in ("waits", "failed", "finished")}
        return self.rows([{"version": 1, "counts": count, "rows": rows, "dropped": 0, "missing": facts.get("missing", [])}])

    def do_export(self, words):
        one, body = self.load()[words[0]], b""
        begin = at = one.events[0][0]
        tags = {"output": 2, "paint": 3, "size": 4, "gap": 9}
        for moment, kind, value in one.events:
            if kind == "paint":
                value = b"\0" + value
            elif kind == "size":
                value = number(value[0]) + number(value[1])
            elif kind == "gap":
                lines = b"\0" if value["lines"] is None else b"\1" + number(value["lines"])
                value = bytes([CAUSES.index(value["cause"])]) + number(value["from"]) + number(value["to"]) + lines
            body += bytes([tags[kind]]) + number(moment - at) + number(len(value)) + value
            at = moment
        head = {"uid": words[0], "host": HOST, "index": 0, "first": {"at": begin, "seq": 0},
                "last": {"at": at, "seq": len(one.events) + ("damaged" in self.defects)}, "rules": "fake", "keys": []}
        head = json.dumps(head).encode()
        Path(words[1], "0.seg").write_bytes(b"YRSG" + number(1) + number(len(head)) + head + stored(body))
        return b""

    def do_pause(self, words):
        (self.state / ("paused-" + words[0])).touch()
        return b""

    def do_resume(self, words):
        path = self.state / ("paused-" + words[0])
        if path.exists():
            path.unlink()
        return b""


class Daemon:
    """`run`: records a real core, one thread, with the examiner's own client."""

    def __init__(self, fake, core_state):
        from yebisu_seal import core
        self.core, self.fake, self.root, self.files, self.records = core, fake, core_state, {}, {}

    def run(self):
        while True:
            for _, path in self.core.sessions(self.root):
                try:
                    self.session(self.core.Client(path))
                except (self.core.Closed, OSError):
                    pass
            time.sleep(0.1)

    def session(self, client):
        events, self.open = [], set()
        snapshot = client.subscribe(lambda method, params: events.append((method, params)))
        identity = client.hello["core"]["id"]
        for record in snapshot["terminals"]:
            self.attach(client, identity, record)
        while True:
            client.pump(0.05)
            while events:
                method, params = events.pop(0)
                data = params.get("data") or {}
                if params.get("type") in ("created", "restarted"):
                    # The event has the record. Asked for it, the core may
                    # answer that a short program is gone already.
                    self.attach(client, identity, data)
                elif params.get("type") == "size" and params["terminal"] in self.records:
                    self.write(self.records[params["terminal"]], "size", [data["cols"], data["rows"]])
            if "slow" in self.fake.defects:
                self.slow()

    def slow(self):
        for record in self.records.values():
            # The examiner's timing program, held back most of the time.
            if record.get("pid") and (record.get("labels") or {}).get("yebisu-seal") == "load" and not (
                    self.fake.state / ("paused-" + record["uid"])).exists():
                for sent, seconds in ((signal.SIGSTOP, 0.12), (signal.SIGCONT, 0.04)):
                    try:
                        os.kill(record["pid"], sent)
                    except ProcessLookupError:
                        record["pid"] = None
                        break
                    time.sleep(seconds)

    def attach(self, client, identity, record):
        created = record["created_ms"]
        uid = hashlib.sha256(f"{identity} {record['address']} {created}".encode()).hexdigest()[:32]
        # The list and the event for a new terminal can both tell of it.
        if record.get("state") != "live" or uid in self.open:
            return
        self.open.add(uid)
        record["uid"] = uid
        path = self.fake.state / (uid + ".events")
        again = path.exists() and path.stat().st_size > 0
        if uid not in self.files:
            self.files[uid] = open(path, "a", encoding="utf-8")
        if not again:
            meta = {"uid": uid, "cols": record["cols"], "rows": record["rows"], "record": {
                "core": identity, "address": record["address"], "created": created}}
            self.files[uid].write(json.dumps(meta) + "\n")
        self.records[record["address"]] = record
        first = [True]

        def data(payload):
            if (self.fake.state / ("paused-" + uid)).exists():
                return
            if first[0]:
                first[0] = False
                now = int(time.time() * 1000)
                if again:
                    self.write(record, "gap", {"cause": "core_restarted", "from": now - 6000, "to": now, "lines": None})
                end = self.core.PAINT_END.search(payload)
                end = end.end() if end else len(payload)
                self.write(record, "paint", payload[:end])
                payload = payload[end:]
            # Small pieces, so that every line stands on some screen.
            lines = payload.split(b"\n")
            for at in range(0, len(lines), 8):
                piece = b"\n".join(lines[at:at + 8]) + (b"\n" if at + 8 < len(lines) else b"")
                if piece:
                    self.write(record, "output", piece)

        how = {"history": 5000}
        if "lead" in self.fake.defects:
            how.update(observe=False, cols=90, rows=20)
        elif (record["cols"], record["rows"]) != self.core.headless() and "resize" not in self.fake.defects:
            # docs/night-replay.md, "Attaching without a trace".
            how.update(observe=False, resumed=True, cols=record["cols"], rows=record["rows"])
        try:
            client.attach(record["address"], data, lambda reason: None, **how)
        except self.core.CoreError:
            # It is gone: that it existed is known, and nothing else.
            self.write(record, "gap", {"cause": "fell_behind", "from": created, "to": int(time.time() * 1000), "lines": None})

    def write(self, record, kind, value):
        value = base64.b64encode(value).decode() if isinstance(value, bytes) else value
        file = self.files[record["uid"]]
        file.write(json.dumps([int(time.time() * 1000), kind, value]) + "\n")
        file.flush()


def main(words):
    state, defects = words[words.index("--state") + 1], []
    if "--defects" in words:
        defects = words[words.index("--defects") + 1].split(",")
    core_state = words[words.index("--core-state") + 1] if "--core-state" in words else None
    known = ("run", "status", "terminals", "search", "screen", "report", "export", "pause", "resume")
    start = next(index for index, word in enumerate(words) if word in known)
    fake = Fake(state, defects)
    if words[start] == "run":
        (Path(state) / "pid").write_text(str(os.getpid()))
        Daemon(fake, core_state).run()
    out = fake.answer(*words[start:])
    if out is None:
        return 1
    sys.stdout.buffer.write(out)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
