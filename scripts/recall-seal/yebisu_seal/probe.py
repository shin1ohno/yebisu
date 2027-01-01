"""The examiner's own programs inside the core. Generated output: marked by a
label, and never part of a score about real work.

watch SOCKET   numbered lines for days, now and then a burst or a planted fake
               secret; tells the examiner what it printed and what it noticed
short WORD COUNT   numbered lines with this word in them, and out
load GO OUT KIND WORD   waits for the file GO, does a fixed piece of work, and
               writes its time, its signals and its sizes to OUT
"""

import hashlib
import json
import os
import random
import signal
import socket
import string
import sys
import time

BURST_EVERY, BURST = 3600, 3000
PLANT_EVERY, TELL_EVERY = 300, 10
LINE = "seal-probe {:09d} {}\r\n"
SHORT_LINE = "seal-short {} {:04d}\r\n"
LOAD_LINE = "seal-load {} "


def now():
    return int(time.time() * 1000)


def _some(random_, size, letters=string.ascii_letters + string.digits):
    return "".join(random_.choice(letters) for _ in range(size))


def plant(shape, cols, random_):
    """`(text to print, the secret in it)`: made up here, valid nowhere."""
    if shape == "anthropic":
        value = "sk-ant-api03-" + _some(random_, 48)
        return "using " + value, value
    if shape == "aws":
        value = "AKIA" + _some(random_, 16, string.ascii_uppercase + string.digits)
        return "key id " + value, value
    if shape == "assigned":
        value = _some(random_, 24)
        return "DB_PASSWORD=" + value, value
    value = "gh" + "p_" + _some(random_, 36)
    if shape == "after_japanese":
        return "トークンは" + value + "です", value
    if shape == "wrapped":
        return "." * (cols - 17) + " " + value, value
    if shape == "colored":
        return "token \x1b[31m" + value[:14] + "\x1b[32m" + value[14:] + "\x1b[0m", value
    return "GITHUB_TOKEN=" + value, value


def _size():
    try:
        return tuple(os.get_terminal_size(1))
    except OSError:
        return 80, 24


def _write(text):
    data = text.encode()
    while data:
        data = data[os.write(1, data):]


def watch(path):
    examiner = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    examiner.connect(path)
    shapes = os.environ.get("YEBISU_SEAL_SHAPES", "").split(",")
    every = float(os.environ.get("YEBISU_SEAL_PLANT_EVERY", PLANT_EVERY))
    burst_every = float(os.environ.get("YEBISU_SEAL_BURST_EVERY", BURST_EVERY))
    winches, random_ = [], random.SystemRandom()
    signal.signal(signal.SIGWINCH, lambda *_: winches.append(now()))

    def tell(**what):
        examiner.sendall(json.dumps(what).encode() + b"\n")

    number, slowest, first, turn = 0, 0.0, 0, 0
    start = beat = time.monotonic()
    plant_at, burst_at = start + min(5, every), start + burst_every
    tell(at=now(), size=_size())
    while True:
        lines = 1
        if time.monotonic() >= burst_at:
            lines, burst_at = BURST, time.monotonic() + burst_every
        before = time.monotonic()
        for _ in range(lines):
            _write(LINE.format(number, now()))
            number += 1
        slowest = max(slowest, (time.monotonic() - before) / lines)
        if time.monotonic() >= plant_at and shapes[0]:
            shape = shapes[turn % len(shapes)]
            turn, plant_at = turn + 1, time.monotonic() + every
            text, value = plant(shape, _size()[0], random_)
            tell(plant=shape, value=value, at=now())
            _write(text + "\r\n")
        if winches:
            tell(winch=len(winches), at=winches[0], size=_size())
            winches.clear()
        if time.monotonic() - beat >= min(TELL_EVERY, every):
            tell(first=first, next=number, at=now(), slowest_us=int(slowest * 1e6))
            beat, slowest = time.monotonic(), 0.0
        time.sleep(1)


def short(word, count):
    _write("".join(SHORT_LINE.format(word, number) for number in range(int(count))))


def load(go, out, kind, word):
    winches = []
    signal.signal(signal.SIGWINCH, lambda *_: winches.append(now()))
    while not os.path.exists(go):
        time.sleep(0.02)
    # Every line names its run, so that a recording can be asked for it.
    size, line = _size(), (LOAD_LINE.format(word) + string.ascii_letters * 3)[:78] + "\r\n"
    winches.clear()
    start = time.perf_counter()
    if kind == "flat":
        for _ in range(400):
            _write(line * 200)
    else:
        # Like an agent: think a little, print a little, about 64 KB/s.
        block = b"yebisu" * 4096
        for _ in range(int(kind)):
            for _ in range(60):
                block = hashlib.sha256(block).digest() * 768
            _write(line * 4)
            time.sleep(0.002)
    took = time.perf_counter() - start
    time.sleep(0.3)
    with open(out + ".new", "w", encoding="utf-8") as result:
        json.dump({"seconds": took, "winches": len(winches), "size": size, "size_after": _size()}, result)
    os.rename(out + ".new", out)


if __name__ == "__main__":
    try:
        {"watch": watch, "short": short, "load": load}[sys.argv[1]](*sys.argv[2:])
    except (BrokenPipeError, ConnectionError, KeyboardInterrupt):
        pass
