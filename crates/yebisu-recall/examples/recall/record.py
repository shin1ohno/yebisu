#!/usr/bin/env python3
"""Records a program in a pseudo terminal, for the example `recall` to score.

    record.py OUT.cap 100x30 SECONDS [--keys KEYS.json] -- PROGRAM ARGUMENT...

KEYS.json is a list of `[seconds from the start, "text to type"]` and
`[seconds from the start, columns, rows]`, which resizes the terminal.

A recording is `YCAP1\\n`, then records of `milliseconds u32, kind u8, length u32,
payload`, little endian: `r` a size (columns u16, rows u16), `o` output as it was
read, `t` what herdr-core's terminal.read answered (JSON), `e` the end.
"""
import argparse
import fcntl
import json
import os
import pty
import selectors
import signal
import struct
import termios
import time

MAGIC = b"YCAP1\n"


def set_size(fd, cols, rows):
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))


def start(argv, cols, rows):
    pid, fd = pty.fork()
    if pid:
        set_size(fd, cols, rows)
        return pid, fd
    set_size(0, cols, rows)
    env = dict(os.environ, TERM="xterm-256color", COLORTERM="truecolor", LANG="C.UTF-8", LC_ALL="C.UTF-8")
    # A program must not take the recorder's terminal, or a CI job, for its own.
    for name in ("LINES", "COLUMNS", "CI", "NO_COLOR"):
        env.pop(name, None)
    try:
        os.execvpe(argv[0], argv, env)
    finally:
        os._exit(127)


def record(out, argv, cols, rows, seconds, steps):
    pid, fd = start(argv, cols, rows)
    began = time.monotonic()
    steps = sorted(steps, key=lambda step: step[0])
    waiting = selectors.DefaultSelector()
    waiting.register(fd, selectors.EVENT_READ)
    with open(out, "wb") as file:
        def put(kind, payload):
            ms = int((time.monotonic() - began) * 1000)
            file.write(struct.pack("<IBI", ms, ord(kind), len(payload)) + payload)

        file.write(MAGIC)
        put("r", struct.pack("<HH", cols, rows))
        while (now := time.monotonic() - began) < seconds:
            while steps and steps[0][0] <= now:
                _, *what = steps.pop(0)
                if len(what) == 2:
                    put("r", struct.pack("<HH", *what))
                    set_size(fd, *what)
                else:
                    os.write(fd, what[0].encode())
            until = min(seconds, steps[0][0] if steps else seconds)
            if waiting.select(max(0.0, until - now)):
                try:
                    data = os.read(fd, 65536)
                except OSError:
                    break  # The program closed its terminal.
                if not data:
                    break
                put("o", data)
        put("e", b"")
    os.close(fd)
    try:
        os.kill(pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    os.waitpid(pid, 0)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("out")
    parser.add_argument("size", help="columns x rows, as 100x30")
    parser.add_argument("seconds", type=float)
    parser.add_argument("--keys")
    parser.add_argument("program", nargs="+")
    asked = parser.parse_args()
    cols, rows = map(int, asked.size.split("x"))
    steps = []
    if asked.keys:
        with open(asked.keys, encoding="utf-8") as file:
            steps = json.load(file)
    record(asked.out, asked.program, cols, rows, asked.seconds, steps)


if __name__ == "__main__":
    main()
