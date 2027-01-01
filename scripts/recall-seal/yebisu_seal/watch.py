"""`watch`: runs beside the recorder for days and collects the truth.

One thread per core session: it captures a random part of the terminals, reads
screens at random moments, and keeps the examiner's own programs running. The
main thread looks for new sessions and takes readings of the host.
"""

import base64
import collections
import hashlib
import hmac
import os
import random
import signal
import socket
import threading
import time
import traceback
import zlib
from pathlib import Path

from . import closing, core, drawing, system
from .capture import Writer
from .home import Home
from .programs import LABEL, NUMBERED, Numbered, Short
from .recorder import Recorder, RecorderFailed
from .say import BY_HAND, FAILURES, Refusal, say

SECOND_LOOK = 1000  # a phrase counts when it still stands after this time
CLOSING = 2.0  # seconds after which the last words of a program that stopped are on its screen
MOST_PAINTED = 4 << 20


def now_ms():
    return int(time.time() * 1000)


def pack(text):
    return base64.b64encode(zlib.compress(text.encode("utf-8", "replace"))).decode()


def unpack(packed, limit=8 << 20):
    return zlib.decompressobj().decompress(base64.b64decode(packed), limit).decode("utf-8", "replace")


def terminal_key(core_id, address, created):
    return hashlib.sha256(f"{core_id}\0{address}\0{created}".encode()).hexdigest()[:20]


class Counts:
    """What `watch` may say about itself."""

    def __init__(self):
        self.lock = threading.Lock()
        self.numbers = collections.Counter()

    def add(self, name, by=1):
        with self.lock:
            self.numbers[name] += by


class Shared:
    """What the threads of one run have in common."""

    def __init__(self, home, options):
        self.home, self.options, self.stop = home, options, threading.Event()
        self.salt, self.counts = home.salt(), Counts()
        self.plain_size = core.headless()
        self.captures = home.path / "watch" / "captures"
        self.captures.mkdir(mode=0o700, parents=True, exist_ok=True)
        self.stored = sum(path.stat().st_size for path in self.captures.iterdir())
        self.known = {row["k"] for row in home.rows("watch/terminals.jsonl")}
        self.cores, self.told_full = {}, False

    def chosen(self, key):
        """A coin for every terminal, the same after a restart of `watch`."""
        coin = hmac.new(self.salt.encode(), key.encode(), hashlib.sha256).digest()
        return int.from_bytes(coin[:4], "big") < self.options.share * (1 << 32)

    def failure(self, kind, at, until, core_id=None, **more):
        self.home.append("watch/failures.jsonl", {"kind": kind, "at": at, "until": until, "core": core_id, **more})
        self.counts.add(kind)

    def room(self):
        return self.stored < self.options.max_mb * 1_000_000

    def full(self):
        if not self.told_full:
            self.told_full = True
            say("space")

    def trouble(self, error):
        """Keeps an error for the owner; only their number is shown."""
        self.counts.add("errors")
        try:
            self.home.append("watch/errors.jsonl", {"at": now_ms(), "error": traceback.format_exception(
                type(error), error, error.__traceback__)[-3:]})
        except OSError:
            pass


class Terminal:
    def __init__(self, key, record):
        self.key, self.record = key, record
        self.writer, self.wanted, self.own = None, False, False
        self.channel, self.guest = None, False  # our stream, and whether it could type
        self.led = False  # somebody else is known to set its size
        self.last_look = self.last_state = None
        self.read_at = None  # when to read what it said last

    @property
    def live(self):
        return self.record.get("state") == "live"


class CoreWatch(threading.Thread):
    def __init__(self, shared, session, path):
        super().__init__(daemon=True, name="core")
        self.shared, self.session, self.path = shared, session, path
        self.random = random.SystemRandom()
        self.terminals, self.events = {}, collections.deque()
        self.pid, self.lost_at, self.client = None, None, None
        self.look_at = 0.0
        self.numbered = [Numbered(self, led=index == 0) for index in range(NUMBERED if shared.options.probe else 0)]
        self.short = Short(self) if shared.options.probe else None

    def run(self):
        while not self.shared.stop.is_set():
            pause = 0.2
            try:
                self.client = core.Client(self.path)
                self.connected()
                while not self.shared.stop.is_set():
                    self.client.pump(0.1)
                    self.step()
            except core.Closed:
                self.lost_at = self.lost_at or now_ms()
            except Exception as error:
                # A full disk of ours, or an answer nobody expected: days of
                # watching must not end with it, and it must not go unseen.
                self.shared.trouble(error)
                pause = 5.0
            finally:
                self.disconnected("stopped" if self.shared.stop.is_set() else "link")
            self.shared.stop.wait(pause)
            for program in self.numbered:
                program.listen()

    def key(self, record):
        return terminal_key(self.core_id, record["address"], record["created_ms"])

    def connected(self):
        hello = self.client.hello
        self.core_id, self.version = hello["core"]["id"], hello.get("version", "")
        status = self.client.call("server.status")
        self.started = now_ms() - int(status.get("uptime_ms") or 0)
        self.holders = [holder["pid"] for holder in status.get("holders") or [] if holder.get("pid")]
        self.restarted = self.pid not in (None, status["pid"])
        if self.lost_at is not None and self.pid is not None:
            # With the core still there, only our own link broke. That says
            # nothing about the recorder's.
            self.shared.failure("core_restart" if self.restarted else "own_link", self.lost_at, now_ms(), self.core_id)
        self.pid, self.lost_at = status["pid"], None
        self.shared.cores[self.session] = self
        self.events.clear()
        self.terminals = {}
        snapshot = self.client.subscribe(lambda method, params: self.events.append((method, params)))
        for record in snapshot["terminals"]:
            self.seen(record)
        self.look_at = time.monotonic() + self.wait()
        if self.short:
            self.short.tidy()
        for program in self.numbered:
            program.connected()

    def disconnected(self, reason):
        at = now_ms()
        for terminal in self.terminals.values():
            self.close(terminal, at, reason)
        if reason == "stopped" and self.client:
            try:
                for program in self.numbered:
                    program.end()
                if self.short:
                    self.short.tidy()
            except core.Closed:
                pass
        if self.client:
            self.client.close()
            self.client = None

    def close(self, terminal, at, reason):
        writer, terminal.writer, terminal.channel = terminal.writer, None, None
        if writer:
            before = writer.stored
            try:
                writer.close(at, reason)
            except OSError as error:
                self.shared.trouble(error)
            self.shared.stored += writer.stored - before

    # Terminals.

    def seen(self, record):
        address = record["address"]
        if "/" in address:
            return  # another machine's
        key, terminal = self.key(record), self.terminals.get(address)
        if terminal is None or terminal.key != key:
            terminal = self.terminals[address] = Terminal(key, dict(record))
            terminal.own = LABEL in (record.get("labels") or {})
            terminal.wanted = not terminal.own and self.shared.chosen(key)
        else:
            terminal.record.update(record)
        if key not in self.shared.known:
            self.shared.known.add(key)
            self.log(terminal)
            self.shared.counts.add("terminals")
        self.state(terminal, record.get("status"), record.get("status_ms"))
        self.capture(terminal)

    def state(self, terminal, status, at=None):
        """What the program says of itself. The core passes it on, so it is
        true whether or not anything was recorded."""
        state = str(status["state"])[:20] if isinstance(status, dict) and status.get("state") else None
        if state != terminal.last_state and not terminal.own:
            terminal.last_state = state
            self.shared.home.append("watch/states.jsonl", {"k": terminal.key, "at": at or now_ms(), "state": state})
            # An agent that asks at the end of its turn says that it is done.
            terminal.read_at = time.monotonic() + CLOSING if state and state not in ("working", "blocked") else None

    def read_closing(self, terminal):
        """Whether the words that a program stopped with are a question."""
        terminal.read_at, state, client = None, terminal.last_state, self.client

        def answer(result, error):
            if error is None and result and terminal.last_state == state and client is self.client:
                self.shared.home.append("watch/states.jsonl", {
                    "k": terminal.key, "at": now_ms(), "state": state, "asks": closing.asks(result.get("text") or "")})

        client.request("terminal.read", {"terminal": terminal.record["address"], "lines": 0}, answer)

    def log(self, terminal):
        facts = {name: terminal.record.get(name) for name in (
            "name", "title", "argv", "cwd", "labels", "parent", "state", "exit_code", "signal", "reason", "created_ms",
            "finished_ms", "cols", "rows")}
        self.shared.home.append("watch/terminals.jsonl", {
            "k": terminal.key, "core": self.core_id, "session": self.session, "address": terminal.record["address"],
            "own": (terminal.record.get("labels") or {}).get(LABEL), "at": now_ms(), **facts})

    def seat(self, terminal):
        return core.OBSERVER if terminal.led else core.seat(
            terminal.record, self.started, self.version, self.shared.plain_size)

    def capture(self, terminal):
        busy = sum(1 for other in self.terminals.values() if other.writer)
        if not terminal.wanted or terminal.writer or not terminal.live or busy >= self.shared.options.captures:
            return
        if not self.shared.room():
            self.shared.full()
            return
        seat, early = self.seat(terminal), []
        try:
            result = self.client.attach(
                terminal.record["address"], lambda data: early.append(data), lambda reason: early.append(None), **seat)
        except core.CoreError:
            return
        terminal.guest = not seat["observe"]
        writer = self.open(terminal, result["terminal"], False)
        at = now_ms()

        def data(payload):
            moment = now_ms()
            if not terminal.writer:
                return  # closed for want of space; the core still sends
            terminal.writer.data(moment, payload)
            if terminal.writer.is_full(moment):
                self.close(terminal, moment, "part")
                terminal.writer = self.open(terminal, terminal.record, True)

        def closed(_):
            self.close(terminal, now_ms(), "ended")

        terminal.writer, terminal.channel = writer, result["channel"]
        self.client.streams[result["channel"]] = (data, closed)
        for payload in early:
            if payload is None:
                closed(None)
                break
            writer.data(at, payload)
        self.shared.counts.add("captured")

    def open(self, terminal, record, continued):
        at = now_ms()
        name = f"watch/captures/{terminal.key}-{at}-{self.random.randrange(1 << 32):08x}"
        return Writer(self.shared.home.open(name, os.O_WRONLY | os.O_CREAT | os.O_EXCL), {
            "k": terminal.key, "core": self.core_id, "address": record["address"], "created": record["created_ms"],
            "cols": record["cols"], "rows": record["rows"], "at": at, "continued": continued},
            self.shared.home.sealer, os.path.basename(name))

    # Events, in the order they came.

    def step(self):
        while self.events:
            method, params = self.events.popleft()
            if method == "missed":
                for record in params.get("terminals") or []:
                    self.seen(record)
            elif method == "event":
                self.event(params)
            elif method == "look":
                params.ask()
        at = now_ms()
        for terminal in list(self.terminals.values()):
            if terminal.read_at is not None and terminal.live and time.monotonic() >= terminal.read_at:
                self.read_closing(terminal)
            if terminal.writer and not self.shared.room():
                self.close(terminal, at, "space")
                self.shared.full()
            elif terminal.writer:
                before = terminal.writer.stored
                terminal.writer.flush(at)
                self.shared.stored += terminal.writer.stored - before
        for program in self.numbered:
            program.step()
        if self.short:
            self.short.step()
        if time.monotonic() >= self.look_at:
            self.look_at = time.monotonic() + self.wait()
            self.look(3)

    def event(self, params):
        kind, address, data = params.get("type"), params.get("terminal"), params.get("data") or {}
        if kind in ("created", "restarted"):
            self.seen(data if "created_ms" in data else data.get("terminal") or self.client.call(
                "terminal.get", {"terminal": address}))
            return
        terminal = self.terminals.get(address)
        if terminal is None:
            return
        if kind == "size":
            terminal.record.update(cols=data["cols"], rows=data["rows"])
            if terminal.writer:
                terminal.writer.size(now_ms(), data["cols"], data["rows"])
            if terminal.guest and terminal.channel is not None:
                # Somebody else leads now. An observer changes nothing any
                # more, and a guest would keep the size when they leave.
                self.client.leave(terminal.channel)
                self.close(terminal, now_ms(), "seat")
                terminal.guest = False
            terminal.led = True
            self.capture(terminal)
            for program in self.numbered:
                program.resized(address, data["cols"], data["rows"])
        elif kind == "finished":
            terminal.record.update(data, state="finished")
            self.log(terminal)
        elif kind == "status":
            self.state(terminal, data.get("status"))
        elif kind == "title":
            terminal.record["title"] = data.get("title")
        elif kind == "labels":
            terminal.record["labels"] = data.get("labels")

    # Screens at random moments.

    def wait(self):
        return self.random.expovariate(1 / self.shared.options.every)

    def look(self, tries):
        live = [t for t in self.terminals.values() if t.live and not t.own]
        captured = [t for t in live if t.writer]
        # Half of the looks go to captured terminals: only there is it known
        # whether a full-screen program draws.
        among = captured if captured and self.random.random() < 0.5 else live
        if among:
            Look(self, self.random.choice(among), tries).ask()


class Look:
    """One screen: its text, read twice a second apart, and between the two
    the core's own drawing of it, which says what stood on which row."""

    def __init__(self, watch, terminal, tries):
        self.watch, self.terminal, self.tries = watch, terminal, tries
        self.client, self.times, self.texts = watch.client, [], []
        self.painted, self.drawn, self.channel = bytearray(), None, None

    def ask(self):
        if self.watch.client is not self.client:
            return  # the core went away between the two readings
        self.times.append(now_ms())
        self.client.request(
            "terminal.read", {"terminal": self.terminal.record["address"], "lines": 0}, self.answer)

    def answer(self, result, error):
        self.times.append(now_ms())
        if error is not None or not result or result.get("how") != "screen":
            return
        self.texts.append(result.get("text") or "")
        if len(self.texts) == 2:
            return self.keep()
        seen = hashlib.sha256(self.texts[0].encode("utf-8", "replace")).digest()
        if seen == self.terminal.last_look or not self.texts[0].strip():
            # Nothing new there; another terminal is worth more.
            if self.tries:
                self.watch.look(self.tries - 1)
            return
        self.terminal.last_look = seen
        threading.Timer(SECOND_LOOK / 1000, lambda: self.watch.events.append(("look", self))).start()
        seat = self.watch.seat(self.terminal)
        if seat["observe"] or not seat["cols"]:
            self.drawn = [now_ms(), None, None]
            self.client.request("terminal.attach", {
                "terminal": self.terminal.record["address"], "history": 0, **seat}, self.attached)

    def attached(self, result, error):
        if error is None:
            self.channel = result["channel"]
            self.client.stream(self.channel, self.paint, lambda reason: None)

    def paint(self, data):
        self.painted += data
        if core.PAINT_END.search(self.painted) or len(self.painted) > MOST_PAINTED:
            self.client.leave(self.channel)
            rows = drawing.rows(bytes(self.painted), self.terminal.record["rows"])
            self.drawn[1:] = [now_ms(), rows and pack("\n".join(rows))]
            self.painted.clear()

    def keep(self):
        first, second = self.texts
        writer, record = self.terminal.writer, self.terminal.record
        self.watch.shared.home.append("watch/screens.jsonl", {
            "k": self.terminal.key, "t": self.times, "cols": record["cols"], "rows": record["rows"],
            "redrawn": bool(writer and writer.redrawn(self.times[1])), "a": pack(first),
            "b": None if first == second else pack(second), "drawn": self.drawn if self.drawn and self.drawn[2] else None})
        self.watch.shared.counts.add("screens")


class Readings:
    """The host, once a minute."""

    def __init__(self, shared, recorder):
        self.shared, self.recorder = shared, recorder
        self.good_at = {"recorder_down": now_ms(), "disk_full": now_ms()}
        self.since, self.pid = {}, None  # the process that recorded at the last reading

    def take(self, first=False):
        shared, at, build, pid = self.shared, now_ms(), None, None
        try:
            pid = self.recorder.pid()
            build = self.recorder.build(pid)
            running = pid is not None and self.recorder.status().get("recording", True) is not False
        except (RecorderFailed, OSError):
            running = False  # not there, not running or being replaced
        except Refusal as refusal:
            if first:
                raise  # the person is still there to put it right
            running = False
            shared.trouble(refusal)
        free = system.free_mb(shared.options.recorder_state)
        if running and self.pid not in (None, pid) and "recorder_down" not in self.since:
            # Another process: between the two readings there was none for a while.
            shared.failure("recorder_down", self.good_at["recorder_down"], at, brief=True)
        self.pid = pid if running else self.pid
        self.edge("recorder_down", not running, at)
        self.edge("disk_full", free < shared.options.full_mb, at)
        known = shared.home.periods()
        row = shared.home.period(build, at) if build or known else {"n": 0}
        if known and row["n"] != known[-1]["n"]:
            say("new_period", period=row["n"])
        cores = [{"pid": watch.pid, "cpu": system.usage(watch.pid), "live": sum(t.live for t in watch.terminals.values()),
                  "captured": sum(1 for t in watch.terminals.values() if t.writer)}
                 for watch in list(shared.cores.values())]
        shared.home.append("watch/readings.jsonl", {
            "at": at, "period": row["n"], "load": os.getloadavg()[0], "free_mb": free, "running": running,
            "recorder": system.usage(pid), "pid": pid, "cores": cores})
        shared.counts.add("beats")

    def edge(self, kind, bad, at):
        """A failure is written down once it is over, or when `watch` ends. It
        began after the last good reading, not at the first bad one."""
        if bad:
            self.since.setdefault(kind, self.good_at[kind])
            return
        self.good_at[kind] = at
        if kind in self.since:
            self.shared.failure(kind, self.since.pop(kind), at)

    def finish(self):
        for kind in list(self.since):
            self.edge(kind, False, now_ms())


def watched_hours(readings):
    """Time with readings at most three minutes apart, at both of which the
    recorder ran: an examiner that was not there proves nothing, and neither
    does a recorder that was not."""
    total, before = 0, None
    for row in readings:
        if before is not None and 0 < row["at"] - before["at"] <= 180_000 and row.get("running") and before.get("running"):
            total += row["at"] - before["at"]
        before = row
    return total / 3_600_000


def note_reboot(shared):
    boot, before = system.boot(), shared.home.get("watch/boot.json")
    if before and before["boot"] != boot:
        last = max((row["at"] for row in shared.home.rows("watch/readings.jsonl")), default=before["at"])
        shared.failure("reboot", last, now_ms())
    shared.home.put("watch/boot.json", {"boot": boot, "at": now_ms()})


def watch(home: Home, recorder: Recorder, options):
    home.only_one("watch")
    if options.generated:
        home.mark_generated()
    shared = Shared(home, options)
    readings = Readings(shared, recorder)
    root = Path(options.core_state or core.state_root())
    if not core.sessions(root):
        raise Refusal("no_core")
    note_reboot(shared)
    for name in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
        signal.signal(name, lambda *_: shared.stop.set())
    threads, end = {}, time.monotonic() + options.hours * 3600
    nights = len((home.get("nights.json") or {}).get("nights", []))
    say("watch_start", cores=len(core.sessions(root)), nights=nights, left_mb=max(
        0, options.max_mb - shared.stored // 1_000_000))
    # The period begins with the first reading, before anything is captured.
    readings.take(first=True)
    beat, told = time.monotonic() + options.beat, time.monotonic()
    while not shared.stop.is_set() and time.monotonic() < end:
        for session, path in core.sessions(root):
            if (session, path) not in threads and reachable(path):
                threads[session, path] = CoreWatch(shared, session, path)
                threads[session, path].start()
        if time.monotonic() >= beat:
            beat = time.monotonic() + options.beat
            try:
                readings.take()
            except OSError as error:
                shared.trouble(error)
        if time.monotonic() - told >= 3600:
            told = time.monotonic()
            tell(shared)
        shared.stop.wait(min(2.0, options.beat))
    shared.stop.set()
    for thread in threads.values():
        thread.join(15)
    readings.finish()
    tell(shared)


def reachable(path):
    try:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as link:
            link.settimeout(1)
            link.connect(path)
        return True
    except OSError:
        return False


def tell(shared):
    numbers = shared.counts.numbers
    say("watch_state", hours=round(watched_hours(shared.home.rows("watch/readings.jsonl")), 1),
        **{name: numbers[name] for name in ("terminals", "captured", "screens", "beats", "errors")})
    say("watch_failures", **{name: numbers[name] for name in FAILURES if name not in BY_HAND})
    if numbers["own_link"]:
        say("own_link", count=numbers["own_link"])
