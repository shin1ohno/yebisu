"""Prints numbered lines and writes its own copy to a file: the oracle.

printer.py COPY COUNT WIDTH LINES_PER_WRITE PAUSE_MS [--go FILE] [--linger SECONDS] [--winch FILE]

The copy is written before the terminal gets the same lines, so that it is
whole even when the terminal is slow or lost.
"""
import argparse
import os
import signal
import sys
import time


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
    options = parser.parse_args()
    if options.winch:
        def note(*_):
            size = os.get_terminal_size(0)
            with open(options.winch, "a") as log:
                log.write(f"{size.columns}x{size.lines}\n")
        signal.signal(signal.SIGWINCH, note)
        note()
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
        view = memoryview(text)
        while view:
            view = view[os.write(1, view):]
        if options.pause:
            due += options.pause / 1000
            time.sleep(max(0.0, due - time.monotonic()))
    os.close(copy)
    end = time.monotonic() + options.linger
    while time.monotonic() < end:
        time.sleep(0.02)


if __name__ == "__main__":
    sys.exit(main())
