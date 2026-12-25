"""Reads what `yebisu-recorder export` writes, by the description in
docs/night-replay.md and nothing else: "YRSG", version, head as JSON, one zstd
frame of entries `tag, time step, length, payload`."""

import hashlib
import json
from array import array
from dataclasses import dataclass, field
from pathlib import Path

from .capture import Run
from .zstd import ZstdError, decompress

RECORD, OUTPUT, PAINT, SIZE, GAP, PAUSED, RESUMED, ENDED = 1, 2, 3, 4, 9, 10, 11, 12
KEYFRAME = 4  # the recorder's own drawing; it adds nothing
CAUSES = ("before_recording", "recorder_down", "link_lost", "core_restarted", "fell_behind", "storage_full", "paused",
          "host_down", "unexplained")
MAX_FILE, MAX_HEAD, MAX_BODY = 64 << 20, 1 << 20, 64 << 20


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
    run, before = Run(), None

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
                run.add(at, payload)
            elif tag == PAINT and payload[:1] != bytes([KEYFRAME]):
                cut()
                recording.paints.append((at, payload[1:]))
            elif tag == GAP:
                cut()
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
