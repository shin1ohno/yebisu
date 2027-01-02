#!/usr/bin/env python3
"""Pack recorded frames of the remote window prototype into a test fixture.

    pack-recording.py <recording.jsonl> <out.jsonl.deflate> <first:last> ...

The recording holds the prototype's frame lines as its client received them:
{"f", "tiles", "ops", "notes", ...}. The fixture is raw deflate over JSON lines,
one per kept frame with another picture than the one before:

    {"w", "h", "s", "tiles": [new ones], "keep": operations kept from the start,
     "end": operations kept from the end, "ops": [the rest], "notes": or null}

Record only the app itself, never a gallery entry: fixtures are published.
"""

from __future__ import annotations

import json
import sys
import zlib
from pathlib import Path


def kept_at_ends(old: list, new: list) -> tuple[int, int]:
    limit = min(len(old), len(new))
    start = 0
    while start < limit and old[start] == new[start]:
        start += 1
    end = 0
    while end < limit - start and old[-1 - end] == new[-1 - end]:
        end += 1
    return start, end


def pack(lines: list[str], ranges: list[tuple[int, int]]) -> tuple[bytes, int]:
    frames = [json.loads(line) for line in lines if line.startswith('{"f"')]
    out: list[str] = []
    tiles: list = []
    ops: list = []
    notes = None
    for number, frame in enumerate(frames):
        # Tiles of skipped frames still arrive before the next kept one.
        tiles += frame["tiles"]
        if not any(first <= number < last for first, last in ranges):
            continue
        if out and frame["ops"] == ops:
            continue
        start, end = kept_at_ends(ops, frame["ops"])
        out.append(
            json.dumps(
                {
                    **{key: frame[key] for key in ("w", "h", "s")},
                    "tiles": tiles,
                    "keep": start,
                    "end": end,
                    "ops": frame["ops"][start : len(frame["ops"]) - end],
                    "notes": None if frame["notes"] == notes else frame["notes"],
                },
                ensure_ascii=False,
                separators=(",", ":"),
            )
        )
        ops, notes, tiles = frame["ops"], frame["notes"], []
    deflate = zlib.compressobj(9, zlib.DEFLATED, -15)
    data = deflate.compress(("\n".join(out) + "\n").encode())
    return data + deflate.flush(), len(out)


def main() -> None:
    source, target, *ranges = sys.argv[1:]
    bounds = [tuple(int(edge) for edge in part.split(":")) for part in ranges]
    lines = Path(source).read_text(encoding="utf-8").splitlines()
    data, count = pack(lines, bounds or [(0, len(lines))])
    Path(target).write_bytes(data)
    print(f"{count} frames, {len(data)} bytes")


if __name__ == "__main__":
    main()
