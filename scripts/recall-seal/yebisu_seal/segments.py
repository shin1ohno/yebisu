"""Reads what `yebisu-recorder export` writes, by the description in
docs/night-replay.md and nothing else: "YRSG", version, head as JSON, one zstd
frame of entries `tag, time step, length, payload`."""

import hashlib
import json
import re
from array import array
from dataclasses import dataclass, field
from pathlib import Path

from . import core
from .capture import Run
from .zstd import ZstdError, decompress

RECORD, OUTPUT, PAINT, SIZE, GAP, PAUSED, RESUMED, ENDED = 1, 2, 3, 4, 9, 10, 11, 12
KEYFRAME = 4  # the recorder's own drawing; it adds nothing
CAUSES = ("before_recording", "recorder_down", "link_lost", "core_restarted", "fell_behind", "storage_full", "paused",
          "host_down", "unexplained", "screens_only")
PART = 4000  # bytes of a full part of a drawing, at least
MAX_FILE, MAX_HEAD, MAX_BODY = 64 << 20, 1 << 20, 64 << 20


# The beginning of a status that the core adds to its trailer.
_STATUS = re.compile(rb"\x1b(?:\](?:7(?:5(?:0(?:1(?:;[^\x07\x1b]*\x1b?)?)?)?)?)?)?")


class SegmentError(Exception):
    pass


class _Bytes:
    def __init__(self, data):
        self.data, self.at = data, 0

    def take(self, size):
        if size > len(self.data) - self.at:
            raise SegmentError
        self.at += size
        return self.data[self.at - size:self.at]

    def number(self):
        value = shift = 0
        while shift < 70:
            byte = self.take(1)[0]
            value |= (byte & 127) << shift
            if byte < 128:
                return value
            shift += 7
        raise SegmentError

    def optional(self):
        return self.number() if self.take(1)[0] else None


@dataclass
class Gap:
    cause: str
    first: int
    last: int
    lines: object = None  # 0: the recorder says that nothing was lost

    def covers(self, first, last, slack):
        """Whether the gap and the stretch have anything in common."""
        return self.first - slack <= last and first <= self.last + slack

    def lies_in(self, first, last):
        return first <= self.first and self.last <= last


@dataclass
class Recording:
    runs: list = field(default_factory=list)
    paints: list = field(default_factory=list)  # (moment, bytes)
    gaps: list = field(default_factory=list)
    first: int = 0
    last: int = 0
    damaged: int = 0  # missing numbers, wrong digests, unreadable files
    moments: list = field(default_factory=list)  # (first number, the moments from there on)

    def moment_of(self, seq):
        """The moment of the event with this number, or None."""
        for first, moments in self.moments:
            if first <= seq < first + len(moments):
                return moments[seq - first]
        return None


def _entries(body, head):
    source, at, seq = _Bytes(body), head["first"]["at"], head["first"]["seq"]
    while source.at < len(body):
        tag, at = source.take(1)[0], at + source.number()
        yield tag, at, seq, source.take(source.number())
        seq += 1
    if at != head["last"]["at"] or seq != head["last"]["seq"]:
        raise SegmentError


def read_segment(data):
    source = _Bytes(data)
    if source.take(4) != b"YRSG" or source.number() != 1:
        raise SegmentError
    size = source.number()
    if size > MAX_HEAD:
        raise SegmentError
    head = json.loads(source.take(size))
    body = decompress(data[source.at:], MAX_BODY)
    return head, list(_entries(body, head))


class _Drawing:
    """A drawing with what the recorder keeps of it as output behind it, at the same
    moment: no program printed that then. The core's own ends with its trailer. A
    screen that was read as text has no frame; it goes on behind a part that is
    full, which is after 4 KiB or a screen of rows."""

    def __init__(self, paints, at, payload, size):
        self.paints, self.at, self.size, self.data, self.trailer = paints, at, size, bytearray(), None
        frame = payload[payload[:1] == b"\x18":][:len(core.PAINT)]  # a newer core puts one byte before it
        self.framed = len(frame) > 16 and core.PAINT.startswith(frame)
        paints.append((at, b""))
        self.take(payload)

    def take(self, payload):
        """Returns the bytes that are not part of the drawing."""
        if not self.framed:
            self.data += payload
            cols, rows = self.size
            if len(payload) < PART and (payload.count(b"\n") + len(payload) // cols) * 2 < rows:
                self.at = None
            return self._keep(b"")
        before = len(self.data)
        self.data += payload
        if self.trailer is None:
            # It may be cut in two.
            found = core.PAINT_END.search(self.data, max(0, before - 16))
            self.trailer = found and found.start()
        if self.trailer is None:
            return self._keep(b"")
        end = max(before, core.PAINT_END.match(self.data, self.trailer).end())
        if _STATUS.fullmatch(self.data, end):
            return self._keep(b"")  # the rest of it comes with the next part
        rest = bytes(self.data[end:])
        del self.data[end:]
        self.at = None if rest else self.at
        return self._keep(rest)

    def _keep(self, rest):
        self.paints[-1] = self.paints[-1][0], bytes(self.data)
        return rest


def read_export(directory):
    """Everything `export` wrote for one terminal, in order."""
    recording, segments = Recording(), []
    for path in sorted(Path(directory).rglob("*")):
        if not path.is_file() or path.is_symlink() or path.stat().st_size > MAX_FILE:
            continue
        data = path.read_bytes()
        if data[:4] != b"YRSG":
            continue
        try:
            head, entries = read_segment(data)
            segments.append((int(head["index"]), head, entries, hashlib.sha256(data).hexdigest()))
        except (SegmentError, ZstdError, ValueError, KeyError, TypeError, IndexError):
            recording.damaged += 1
    segments.sort(key=lambda segment: segment[0])
    run, before, drawing, size = Run(), None, None, (80, 24)

    def cut():
        nonlocal run
        if run.data:
            recording.runs.append(run)
        run = Run()

    for index, head, entries, digest in segments:
        if before is None:
            recording.first = head["first"]["at"]
            follows = index == 0 or head.get("previous") is not None
        else:
            follows = (index == before[0] + 1 and head.get("previous") == before[1]
                       and head["first"]["seq"] == before[2])
        if not follows:
            recording.damaged += 1
            cut()
        recording.moments.append((head["first"]["seq"], array("q", (at for _, at, _, _ in entries))))
        for tag, at, _, payload in entries:
            if tag == OUTPUT:
                if drawing and drawing.at == at:
                    payload = drawing.take(payload)
                else:
                    drawing = None
                run.add(at, payload)
            elif tag == PAINT and payload[:1] != bytes([KEYFRAME]):
                cut()
                drawing = _Drawing(recording.paints, at, payload[1:], size)
            elif tag == SIZE:
                sides = _Bytes(payload)
                size = max(1, sides.number()), max(1, sides.number())
            elif tag == GAP:
                cut()
                drawing = None
                recording.gaps.append(_gap(payload))
            elif tag == PAUSED:
                cut()
                recording.gaps.append(Gap("paused", at, 1 << 62))
            elif tag == RESUMED:
                for gap in recording.gaps:
                    gap.last = at if gap.cause == "paused" and gap.last == 1 << 62 else gap.last
        before = index, digest, head["last"]["seq"]
        recording.last = max(recording.last, head["last"]["at"])
    cut()
    return recording


def _gap(payload):
    source = _Bytes(payload)
    code = source.take(1)[0]
    cause = CAUSES[code] if code < len(CAUSES) else "unexplained"
    return Gap(cause, source.number(), source.number(), source.optional())
