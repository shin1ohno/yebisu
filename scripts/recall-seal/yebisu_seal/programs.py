"""The examiner's own programs in a core, seen from outside.

Three print a numbered line every second. They tell us over a socket what they
printed, so the truth about their output needs no core and no capture: it goes
on while a core restarts, a disk is full or the recorder is away. Short ones
begin and end between two looks of the recorder.
"""

import json
import os
import secrets
import socket
import sys
import tempfile
import time
from pathlib import Path

from . import core
from .say import SHAPES

LABEL = "yebisu-seal"
PROBE = Path(__file__).with_name("probe.py")
LED_SIZE = (100, 30)
SETTLE = 5.0  # seconds a restarted core gets before the examiner is back at its own program
NUMBERED = 3
SHORT_LINES = 40
SHORT_KEPT = 120  # seconds until a short program that ended is removed


def now_ms():
    return int(time.time() * 1000)


class Numbered:
    """A program that numbers its lines, and what happens to it.

    The first of them has us as its viewer, with a size of our own: when the
    core restarted, whoever attaches now shows whether it changes a terminal.
    The others have no viewer of ours at all.
    """

    def __init__(self, watch, led):
        self.watch, self.led = watch, led
        self.address = self.key = self.listener = self.talk = None
        self.buffer, self.attach_at, self.resizes, self.judging = b"", None, 0, False

    def connected(self):
        known = self.watch.terminals.get(self.address)
        if known and known.live and self.talk:
            if self.led:
                # When only our own link broke, our leaving changed the size already.
                self.judging = self.watch.restarted
                self.resizes = int((known.record["cols"], known.record["rows"]) != LED_SIZE)
                self.attach_at = time.monotonic() + (SETTLE if self.judging else 0)
            return
        self.end()
        self.start()

    def start(self):
        directory = tempfile.mkdtemp(prefix="seal-")
        path = os.path.join(directory, "s")
        self.listener = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.listener.bind(path)
        self.listener.listen(1)
        self.listener.settimeout(20)
        options = self.watch.shared.options
        shapes = list(SHAPES)
        self.watch.random.shuffle(shapes)
        environment = {"YEBISU_SEAL_SHAPES": ",".join(shapes) if self.led else "",
                       "YEBISU_SEAL_PLANT_EVERY": str(options.plant_every)}
        try:
            record = self.watch.client.call("terminal.run", {
                "argv": [sys.executable, "-I", str(PROBE), "watch", path], "cwd": "/", "env": environment,
                "labels": {LABEL: "probe"}, "no_parent": True, "no_notify": True})
            self.address, self.key = record["address"], self.watch.key(record)
            self.talk = self.listener.accept()[0]
            self.talk.setblocking(False)
        except (core.CoreError, OSError):
            self.talk = None
        finally:
            os.unlink(path)
            os.rmdir(directory)
        if self.talk and self.led:
            self.attach_at = time.monotonic()

    def attach(self):
        self.attach_at = None
        try:
            self.watch.client.attach(self.address, lambda data: None, lambda reason: None, observe=False,
                                     cols=LED_SIZE[0], rows=LED_SIZE[1])
        except core.CoreError:
            pass

    def resized(self, address, cols, rows):
        if self.led and address == self.address and (cols, rows) != LED_SIZE:
            self.resizes += 1

    def step(self):
        if self.attach_at is not None and time.monotonic() >= self.attach_at:
            if self.judging:
                self.watch.shared.home.append("watch/sizes.jsonl", {
                    "k": self.key, "at": now_ms(), "resized": self.resizes})
                self.judging = False
            self.attach()
        self.listen()

    def listen(self):
        """What the program says it did. This works without the core."""
        try:
            while self.talk and (got := self.talk.recv(1 << 16)):
                self.buffer += got
        except (BlockingIOError, ConnectionError):
            pass
        *lines, self.buffer = self.buffer.split(b"\n")
        for line in lines:
            if line:
                self.watch.shared.home.append("watch/probe.jsonl", {"k": self.key, **json.loads(line)})

    def end(self):
        if self.address and self.watch.client:
            try:
                self.watch.client.call("terminal.kill", {"terminal": self.address}, 10)
            except (core.Closed, core.CoreError, OSError):
                pass
        for end in (self.talk, self.listener):
            if end:
                end.close()
        self.talk = self.listener = self.address = self.key = None


class Short:
    """Now and then a program that is over at once, every other time one whose
    terminal goes away with it."""

    def __init__(self, watch):
        self.watch, self.next_at, self.goes_away, self.ended = watch, time.monotonic() + 3, False, []

    def step(self):
        now = time.monotonic()
        if now >= self.next_at:
            self.next_at, self.goes_away = now + self.watch.shared.options.short_every, not self.goes_away
            word = secrets.token_hex(4)
            record = self.watch.client.call("terminal.run", {
                "argv": [sys.executable, "-I", str(PROBE), "short", word, str(SHORT_LINES)], "cwd": "/",
                "labels": {LABEL: "short"}, "no_parent": True, "no_notify": True, "rm": self.goes_away})
            self.watch.shared.home.append("watch/short.jsonl", {
                "k": self.watch.key(record), "core": self.watch.core_id, "address": record["address"],
                "created_ms": record["created_ms"], "word": word, "lines": SHORT_LINES, "rm": self.goes_away, "at": now_ms()})
            if not self.goes_away:
                self.ended.append((now + SHORT_KEPT, record["address"]))
        while self.ended and now >= self.ended[0][0]:
            try:
                self.watch.client.call("terminal.rm", {"terminal": self.ended.pop(0)[1]})
            except core.CoreError:
                pass

    def tidy(self):
        """What an earlier run left behind, or this one is about to."""
        for address, terminal in list(self.watch.terminals.items()):
            if (terminal.record.get("labels") or {}).get(LABEL) == "short" and not terminal.live:
                try:
                    self.watch.client.call("terminal.rm", {"terminal": address})
                except core.CoreError:
                    pass
        self.ended.clear()
