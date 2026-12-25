"""`load`: the same program with the recorder and without, in pairs.

Without means that no recorder runs: `--off` and `--on` stop and start it, and
both are checked. With `pause` alone the recorder may still listen to the
terminal, which costs as much as recording it, so that can show an effect but
never that there is none.
"""

import json
import math
import os
import random
import secrets
import shlex
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from . import core, segments, system
from .home import clean_environment
from .probe import LOAD_LINE
from .programs import LABEL, PROBE
from .recorder import RecorderFailed
from .say import Refusal, say
from .stats import LEVEL, mean

KINDS = ("agent", "flat")
SWITCHED = 30.0  # seconds a recorder has to stop or to start
STORED = 15.0  # and to store what a program printed


def now_ms():
    return int(time.time() * 1000)


class Bench:
    def __init__(self, client, recorder, options, directory, home):
        self.client, self.recorder, self.options, self.directory = client, recorder, options, directory
        self.home, self.off_since = home, None
        status = client.call("server.status")
        self.core_id = client.hello["core"]["id"]
        self.pids = [status["pid"]] + [holder["pid"] for holder in status.get("holders") or []]
        self.sizes, self.runs = {}, 0
        client.subscribe(self.event)

    def event(self, method, params):
        if method == "event" and params.get("type") == "size":
            address = params["terminal"]
            self.sizes[address] = self.sizes.get(address, 0) + 1

    def switch(self, uid, on):
        """The whole recorder with the owner's commands, or this terminal only."""
        command = self.options.on if on else self.options.off
        try:
            if not command:
                self.recorder.switch(uid, on)
                return
            if not on:
                self.off_since = now_ms()
            done = subprocess.run(shlex.split(command), stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                  stderr=subprocess.DEVNULL, env=clean_environment(), timeout=60, check=False)
        except (OSError, RecorderFailed, subprocess.TimeoutExpired) as error:
            raise Refusal("switch") from error
        if done.returncode:
            raise Refusal("switch")
        end = time.monotonic() + SWITCHED
        while (self.recorder.pid() is not None) != on:
            if time.monotonic() > end:
                raise Refusal("switch" if on else "still_on")
            self.quiet(0.2)
        if on and self.off_since:
            # We took it away, so the gap that it declares is explained.
            self.home.append("watch/failures.jsonl", {
                "kind": "recorder_down", "at": self.off_since, "until": now_ms(), "core": None, "ours": True})
            self.off_since = None

    def recorded(self, uid, word):
        """Whether the recorder stored output of the run with this word. Its
        drawings do not count: one shows what was printed while it was off."""
        mark = LOAD_LINE.format(word).encode()
        with tempfile.TemporaryDirectory(prefix="seal-") as into:
            recording = segments.read_export(self.recorder.export(uid, into))
        return any(mark in run.data for run in recording.runs)

    def prove(self, uid, word, on):
        """That the recorder recorded this run, or that it did not."""
        end = time.monotonic() + STORED
        try:
            while not (there := self.recorded(uid, word)) and on and time.monotonic() < end:
                self.quiet(0.5)
        except RecorderFailed as error:
            raise Refusal("switch") from error
        if there != on:
            raise Refusal("not_on" if on else "still_on")

    def find(self, record):
        """The recorder's name for the program, once it knows it."""
        end = time.monotonic() + 15
        while time.monotonic() < end:
            try:
                recorded = self.recorder.terminals()
            except RecorderFailed:
                recorded = []  # it has only just started
            for one in recorded:
                if one.is_terminal(self.core_id, record["address"], record["created_ms"]):
                    return one.uid
            self.quiet(0.2)
        raise Refusal("switch")

    def quiet(self, seconds):
        """Waits, and keeps reading what the core says."""
        end = time.monotonic() + seconds
        while (left := end - time.monotonic()) > 0:
            self.client.pump(left)

    def cpu(self):
        return sum(used[0] for pid in self.pids if (used := system.usage(pid)))

    def measure(self, kind, on):
        self.runs += 1
        go, out = (os.path.join(self.directory, f"{name}{self.runs}") for name in ("go", "out"))
        work, word = str(self.options.steps) if kind == "agent" else "flat", secrets.token_hex(4)
        if not on and self.options.off:
            try:
                self.switch(None, False)
            except Refusal:
                self.switch(None, True)  # never leave the owner without a recorder
                raise
        record = self.client.call("terminal.run", {
            "argv": [sys.executable, "-I", str(PROBE), "load", go, out, work, word], "cwd": "/",
            "labels": {LABEL: "load"}, "no_parent": True, "no_notify": True})
        uid = None
        try:
            uid = self.find(record) if on or not self.options.off else None
            if not on and not self.options.off:
                self.switch(uid, False)
            self.quiet(self.options.rest)
            before = self.cpu()
            Path(go).touch()
            end = time.monotonic() + 300
            while not os.path.exists(out):
                if time.monotonic() > end:
                    raise Refusal("probe")
                self.quiet(0.05)
            used = self.cpu() - before
            result = json.loads(Path(out).read_bytes())
            if uid:
                if not on:
                    self.quiet(2.0)  # what it held back would be stored by now
                self.prove(uid, word, on)
            return {"seconds": result["seconds"], "cpu_ms": used, "winches": result["winches"],
                    "resized": self.sizes.get(record["address"], 0) + (result["size"] != result["size_after"])}
        finally:
            if not on and uid and not self.options.off:
                # While the terminal is there: nobody resumes one that is gone.
                try:
                    self.recorder.switch(uid, True)
                except RecorderFailed:
                    pass
            for method in ("terminal.kill", "terminal.rm"):
                try:
                    self.client.call(method, {"terminal": record["address"]}, 10)
                except core.CoreError:
                    pass
            if not on and self.options.on:
                self.switch(None, True)


def run(home, recorder, options):
    home.only_one("load")
    root = Path(options.core_state or core.state_root())
    paths = [path for session, path in core.sessions(root) if options.session in (None, session)]
    client = None
    for path in paths:
        try:
            client = core.Client(path)
            break
        except core.Closed:
            continue
    if client is None:
        raise Refusal("no_core")
    try:
        _measure(home, recorder, options, client)
    finally:
        client.close()
    if not options.off:
        say("measured_paused")


def _measure(home, recorder, options, client):
    period = home.period(recorder.build(), now_ms())["n"]
    # Every run that enters the same verdict is one more look at it.
    looks = 1 + max((row.get("look", 1) for row in home.rows("results/load.jsonl") if row["period"] == period), default=0)
    with tempfile.TemporaryDirectory(prefix="seal-") as directory:
        bench, dice = Bench(client, recorder, options, directory, home), random.SystemRandom()
        for kind, pairs in zip(KINDS, (options.pairs, options.flat_pairs)):
            rows = []
            for _ in range(pairs):
                pair = {}
                for on in dice.sample([True, False], 2):
                    pair["on" if on else "off"] = bench.measure(kind, on)
                rows.append({"at": now_ms(), "period": period, "kind": kind, "load": os.getloadavg()[0], "look": looks,
                             "how": "stopped" if options.off else "paused", **pair})
                home.append("results/load.jsonl", rows[-1])
            if rows:
                summary(rows)


def change(rows):
    """The program's extra time, in percent of its time without the recorder.

    Taken from the logarithms, so that a run disturbed by something else on the
    host weighs the same whichever side it falls on. Measuring again until it
    looks good needs ever more certainty: all looks share the 5 %.
    """
    looks = max(row.get("look", 1) for row in rows)
    ends = mean([math.log(row["on"]["seconds"] / row["off"]["seconds"]) for row in rows], 1 - (1 - LEVEL) / 2 ** looks)
    return tuple(math.inf if end > 700 else 100 * math.expm1(end) for end in ends)


def summary(rows):
    middle, low, high = change(rows)
    say("loaded", pairs=len(rows), percent=round(middle, 2), low=round(low, 2), high=round(high, 2))
    say("load_sizes", resized=sum(row["on"]["resized"] for row in rows),
        signals=sum(row["on"]["winches"] for row in rows), runs=len(rows))
