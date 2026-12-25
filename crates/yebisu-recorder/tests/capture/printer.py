"""Prints numbered lines and writes its own copy to a file: the oracle.

printer.py COPY COUNT WIDTH LINES_PER_WRITE PAUSE_MS [--go FILE] [--linger SECONDS] [--winch FILE]
           [--style plain|rich|cells|frames]

rich: a thousand bytes of colour changes before each line.
cells: behind each line 180 characters, each in a colour of its own.
frames: each write wipes screen and history and draws its lines in place,
without a line feed; at rest the same small frame stands there.

The copy is written before the terminal gets the same lines, so that it is
whole even when the terminal is slow or lost.
"""
import argparse
import os
import signal
import sys
import time


WIPE = b"\x1b[H\x1b[2J\x1b[3J"
REST = WIPE + b"".join(b"\x1b[%d;1Hthe frame of a program at rest, row %d" % (row, row) for row in range(1, 9))


def drawn(style, text, first):
    """What the terminal gets for these lines of the copy."""
    if style == "plain":
        return text
    lines = text.splitlines()
    if style == "rich":
        return b"".join(b"\x1b[32m\x1b[39m" * 100 + line + b"\n" for line in lines)
    if style == "frames":
        return WIPE + b"".join(b"\x1b[%d;1H" % row + line for row, line in enumerate(lines, 1))
    cells = [b"".join(b"\x1b[38;2;%d;%d;%dm%c" % (n % 256, n >> 8 & 255, c, 97 + c % 26) for c in range(180))
             for n in range(first, first + len(lines))]
    return b"".join(line + row + b"\x1b[0m\n" for line, row in zip(lines, cells))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("copy")
    parser.add_argument("count", type=int)
    parser.add_argument("width", type=int)
    parser.add_argument("lines", type=int)
    parser.add_argument("pause", type=float)
    parser.add_argument("--go")
    parser.add_argument("--linger", type=float, default=0)
    parser.add_argument("--winch")
    parser.add_argument("--style", default="plain")
    options = parser.parse_args()
    if options.winch:
        def note(*_):
            size = os.get_terminal_size(0)
            with open(options.winch, "a") as log:
                log.write(f"{size.columns}x{size.lines}\n")
        signal.signal(signal.SIGWINCH, note)
        note()
    if options.style == "frames":
        os.write(1, REST)
    while options.go and not os.path.exists(options.go):
        time.sleep(0.005)
    copy = os.open(options.copy, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    letters = "abcdefghijklmnopqrstuvwxyz" * 20
    due = time.monotonic()
    for first in range(1, options.count + 1, options.lines):
        last = min(first + options.lines, options.count + 1)
        text = "".join(
            f"L{n:09d} {letters[n % 26:n % 26 + options.width - 12]}\n" for n in range(first, last)
        ).encode()
        os.write(copy, text)
        view = memoryview(drawn(options.style, text, first))
        while view:
            view = view[os.write(1, view):]
        if options.pause:
            due += options.pause / 1000
            time.sleep(max(0.0, due - time.monotonic()))
    if options.style == "frames":
        os.write(1, REST)
    os.close(copy)
    # Whoever waits for the last line knows by this that it was printed.
    open(options.copy + ".done", "w").close()
    end = time.monotonic() + options.linger
    while time.monotonic() < end:
        time.sleep(0.02)


if __name__ == "__main__":
    sys.exit(main())
