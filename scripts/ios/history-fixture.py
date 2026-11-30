#!/usr/bin/env python3
"""Silent PTY program for a disposable, owner-allocated history fixture."""

import argparse
import fcntl
import json
import os
from pathlib import Path
import re
import struct
import sys
import tempfile
import termios


def geometry():
    rows, columns, _, _ = struct.unpack("HHHH", fcntl.ioctl(sys.stdin.fileno(), termios.TIOCGWINSZ, b"\0" * 8))
    if not rows or not columns:
        raise ValueError("PTY reported empty geometry")
    return columns, rows


def atomic_receipt(path, receipt):
    fd, temporary = tempfile.mkstemp(prefix=".fixture-", dir=path.parent)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as stream:
            json.dump(receipt, stream, sort_keys=True)
            stream.write("\n")
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(temporary, path)
    finally:
        if os.path.exists(temporary):
            os.unlink(temporary)


def command():
    raw = sys.stdin.buffer.readline(4097)
    if not raw or len(raw) > 4096 or not raw.endswith(b"\n"):
        raise ValueError("control command missing or too long")
    value = json.loads(raw)
    if not isinstance(value, dict):
        raise ValueError("control command is not an object")
    return value


def write_all(data):
    view = memoryview(data)
    while view:
        count = os.write(sys.stdout.fileno(), view)
        if count <= 0:
            raise OSError("PTY write made no progress")
        view = view[count:]


def run(receipt_path, columns, rows):
    if columns < 16 or columns > 200 or rows < 1 or rows > 60000:
        raise ValueError("fixture dimensions are out of range")
    receipt_path = Path(receipt_path)
    if not receipt_path.is_absolute() or receipt_path.exists():
        raise ValueError("fixture receipt must be a new absolute path")
    attrs = termios.tcgetattr(sys.stdin.fileno())
    attrs[3] &= ~(termios.ECHO | termios.ECHONL)
    attrs[1] &= ~termios.OPOST
    termios.tcsetattr(sys.stdin.fileno(), termios.TCSANOW, attrs)
    receipt = {"phase": "waiting", "emitted": 0, "error": None}
    atomic_receipt(receipt_path, receipt)
    try:
        init = command()
        terminal = init.get("terminal")
        if (init.get("op") != "init" or not isinstance(terminal, str)
                or not re.fullmatch(r"[!-~]{1,256}", terminal)):
            raise ValueError("invalid terminal identity handshake")
        if len(terminal.encode("ascii")) + 1 + 7 > columns - 1:
            raise ValueError("terminal prefix exceeds the fixture width")
        actual_columns, live_rows = geometry()
        if actual_columns != columns:
            raise ValueError("PTY columns differ from requested geometry")
        receipt.update(phase="ready", terminal=terminal, columns=actual_columns, live_rows=live_rows)
        atomic_receipt(receipt_path, receipt)
        if command() != {"op": "fill"}:
            raise ValueError("expected fill command")
        if geometry() != (actual_columns, live_rows):
            raise ValueError("PTY geometry changed before fill")
        receipt["phase"] = "filling"
        atomic_receipt(receipt_path, receipt)
        for ordinal in range(rows):
            marker = f"{terminal}:{ordinal:07d}".encode("ascii")
            line = marker.ljust(columns - 1, b" ")
            write_all(line if ordinal == rows - 1 else line + b"\r\n")
        if geometry() != (actual_columns, live_rows):
            raise ValueError("PTY geometry changed during fill")
        receipt.update(phase="idle", emitted=rows, first=0, last=rows - 1)
        atomic_receipt(receipt_path, receipt)
        while True:
            item = command()
            if item == {"op": "stop"}:
                receipt["phase"] = "stopped"
                atomic_receipt(receipt_path, receipt)
                return 0
            raise ValueError("unexpected input after fill")
    except (OSError, ValueError, json.JSONDecodeError) as error:
        receipt.update(phase="failed", error=str(error))
        atomic_receipt(receipt_path, receipt)
        return 1


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--receipt", required=True, type=Path)
    parser.add_argument("--columns", required=True, type=int)
    parser.add_argument("--rows", type=int, default=60000)
    args = parser.parse_args()
    try:
        return run(args.receipt, args.columns, args.rows)
    except (OSError, ValueError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
