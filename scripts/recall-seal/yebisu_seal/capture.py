"""The examiner's own recordings: what an observer stream of the core brought,
with the time it came. A file is a row of sealed pieces; opened and joined they
are a line of facts and one zlib stream of entries, flushed so often that a
crash costs seconds."""

import json
import os
import re
import struct
import zlib
from dataclasses import dataclass, field

from .core import PAINT, PAINT_END
from .sealing import Broken, Plain

_ENTRY = struct.Struct("<QBI")
DATA, SIZE, END = 0, 1, 2
_SIZE = struct.Struct("<HH")
_PIECE = struct.Struct("<I")
PART = 64 << 20  # bytes of output in one file; a longer capture goes on in the next
PART_TIME = 3_600_000  # and none is open for longer: only a closed one can be compared
HELD = 1 << 20  # what waits in memory before a piece is written
MAX_PIECE = 64 << 20
_MOVES = re.compile(rb"\x1b\[[0-9;]*[HAfd]")


class Writer:
    def __init__(self, handle, facts, sealer=None, name=""):
        self.out, self.sealer, self.name = os.fdopen(handle, "wb"), sealer or Plain(), name
        self.pieces, self.begun = 0, facts.get("at", 0)
        self.held = bytearray(json.dumps(facts, ensure_ascii=False).encode() + b"\n")
        self.zip = zlib.compressobj(1)
        self.bytes, self.stored, self.dirty_since = 0, 0, None
        self.alternate, self.moved_at = False, 0

    def _add(self, at, kind, payload):
        self.held += self.zip.compress(_ENTRY.pack(at, kind, len(payload)) + payload)
        self.dirty_since = self.dirty_since or at
        if len(self.held) >= HELD:
            self._write()

    def _write(self):
        # The number of a piece is sealed with it: none can be left out.
        piece = self.sealer.seal(f"{self.name}:{self.pieces}", bytes(self.held))
        self.pieces += 1
        self.held.clear()
        self.stored += self.out.write(_PIECE.pack(len(piece)) + piece)
        self.out.flush()

    def data(self, at, payload):
        self._add(at, DATA, payload)
        self.bytes += len(payload)
        on, off = payload.rfind(b"\x1b[?1049h"), payload.rfind(b"\x1b[?1049l")
        if on != off:
            self.alternate = on > off
        if _MOVES.search(payload.replace(PAINT, b"")):
            self.moved_at = at

    def size(self, at, cols, rows):
        self._add(at, SIZE, _SIZE.pack(cols, rows))

    def redrawn(self, at):
        """Whether a full-screen program, or one that draws like it, is there."""
        return self.alternate or at - self.moved_at < 10_000

    def flush(self, now, after=2000):
        if self.dirty_since is not None and now - self.dirty_since >= after:
            self.held += self.zip.flush(zlib.Z_SYNC_FLUSH)
            self._write()
            self.dirty_since = None

    def is_full(self, now):
        return self.bytes >= PART or now - self.begun >= PART_TIME

    def close(self, at, reason):
        self._add(at, END, reason.encode())
        self.held += self.zip.flush()
        self._write()
        self.out.close()


@dataclass
class Run:
    """Output without a break: `marks` are `(offset, moment)`, ascending."""

    data: bytearray = field(default_factory=bytearray)
    marks: list = field(default_factory=list)

    def add(self, at, payload):
        if payload:
            self.marks.append((len(self.data), at))
            self.data += payload

    def moment(self, offset):
        low, high = 0, len(self.marks)
        while high - low > 1:
            middle = (low + high) // 2
            low, high = (middle, high) if self.marks[middle][0] <= offset else (low, middle)
        return self.marks[low][1] if self.marks else 0


@dataclass
class Capture:
    facts: dict
    runs: list
    sizes: list
    end: str = ""  # empty when the file just stops
    last: int = 0
    bytes: int = 0  # of output, drawings included
    known: bool = True  # false when it begins with a drawing that we cannot read


def _pieces(source, sealer, name):
    """The opened pieces. A crash cuts the last one off; one that was changed
    raises, because nothing behind it can be trusted."""
    number = 0
    while len(size := source.read(_PIECE.size)) == _PIECE.size:
        size = _PIECE.unpack(size)[0]
        if size > MAX_PIECE:
            raise Broken
        piece = source.read(size)
        if len(piece) < size:
            return
        yield sealer.open(f"{name}:{number}", piece)
        number += 1


def read(path, sealer=None, limit=512 << 20):
    """A capture as unbroken runs of live output, the drawings taken out."""
    unzip, buffer, total = zlib.decompressobj(), bytearray(), 0
    entries, facts = [], None
    with open(path, "rb") as source:
        for piece in _pieces(source, sealer or Plain(), os.path.basename(path)):
            if facts is None:
                line, _, piece = piece.partition(b"\n")
                facts = json.loads(line)
            try:
                buffer += unzip.decompress(piece, limit)
            except zlib.error:
                break
            at = 0
            while len(buffer) - at >= _ENTRY.size:
                moment, kind, size = _ENTRY.unpack_from(buffer, at)
                if len(buffer) - at - _ENTRY.size < size:
                    break
                at += _ENTRY.size
                entries.append((moment, kind, bytes(buffer[at:at + size])))
                at += size
                total += size
            del buffer[:at]
            if total >= limit:
                break
    if facts is None:
        raise Broken
    whole, sizes, end, last = Run(), [], "", 0
    for moment, kind, payload in entries:
        last = moment
        if kind == DATA:
            whole.add(moment, payload)
        elif kind == SIZE:
            sizes.append((moment, *_SIZE.unpack(payload)))
        elif kind == END:
            end = payload.decode("ascii", "replace")
    cuts = drawings(whole)
    known = bool(facts.get("continued") or not whole.data or (cuts and not cuts[0][0]))
    return Capture(facts, split(whole, cuts) if known else [], sizes, end, last, len(whole.data), known)


def drawings(whole):
    """Where the core itself put a drawing into a stream: `(from, to)`."""
    data, cuts, at = bytes(whole.data), [], 0
    while (start := data.find(PAINT, at)) >= 0:
        # Without the core's own trailer it is a program showing a terminal.
        trailer = PAINT_END.search(data, start)
        if not trailer:
            break
        # A newer core puts one byte before it, which ends a cut sequence.
        cuts.append((start - (data[start - 1:start] == b"\x18"), trailer.end()))
        at = trailer.end()
    return cuts


def split(whole, cuts):
    """The output between the drawings."""
    data, runs, begin = whole.data, [], 0
    for start, stop in [*cuts, (len(data), len(data))]:
        if start > begin:
            run = Run(bytearray(data[begin:start]))
            run.marks = [(0, whole.moment(begin))]
            run.marks += [(mark - begin, moment) for mark, moment in whole.marks if begin < mark < start]
            runs.append(run)
        begin = stop
    return runs
