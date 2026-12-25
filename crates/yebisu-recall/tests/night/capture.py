"""Records a herdr-core session into files that `examples/night_report.rs` reads.

A stand-in for yebisu-recorder, so the report can be tried on real programs
without it: it observes only, writes entries as src/event_code.rs codes them,
and masks nothing, so it is for generated nights only.
"""
import json
import os
import select
import socket
import struct
import threading
import time

DATA, CREDIT, CLOSE = 0, 1, 2
FRAME = struct.Struct("<IBI")
HISTORY = 1_000_000
RECORD, OUTPUT, PAINT, SIZE, TITLE, STATUS, TURN, FOREGROUND, GAP, ENDED = 1, 2, 3, 4, 5, 6, 7, 8, 9, 12
ATTACHED, ATTACHED_AGAIN = 0, 1
RECORDER_DOWN = 1


def number(value):
    out = bytearray()
    while value >= 0x80:
        out.append(value & 0x7F | 0x80)
        value >>= 7
    out.append(value)
    return bytes(out)


def optional(value):
    if value is None:
        return b"\0"
    return b"\1" + number(value << 1 if value >= 0 else (-value << 1) - 1)


class Clock:
    """Real time, stretched: `scale` 60 makes ten minutes a ten-hour night."""

    def __init__(self, starts_ms, scale):
        self.began, self.starts_ms, self.scale = time.time(), starts_ms, scale

    def now(self):
        return int(self.starts_ms + (time.time() - self.began) * 1000 * self.scale)


class Tape:
    """One terminal's entries, in the coding of src/event_code.rs."""

    def __init__(self, path):
        self.file, self.at, self.ended = open(path, "wb"), 0, False

    def write(self, at, tag, payload):
        at = max(at, self.at)
        self.file.write(bytes([tag]) + number(at - self.at) + number(len(payload)) + payload)
        self.file.flush()
        self.at = at


class Core:
    """A framed connection to herdr-core."""

    def __init__(self, path):
        self.socket = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.socket.connect(path)
        self.buffer, self.ids, self.framed = bytearray(), 0, False
        self.call("hello", {"generation": 1, "framed": True})
        self.framed = True

    def frame(self, channel, kind, payload):
        self.socket.sendall(FRAME.pack(channel, kind, len(payload)) + payload)

    def request(self, method, params):
        self.ids += 1
        body = json.dumps({"jsonrpc": "2.0", "id": self.ids, "method": method, "params": params}).encode()
        if self.framed:
            self.frame(0, DATA, body)
        else:
            self.socket.sendall(body + b"\n")
        return self.ids

    def call(self, method, params):
        """Only before anything streams: frames of other channels are kept."""
        wanted = self.request(method, params)
        kept = []
        while True:
            for channel, kind, payload in self.read(10):
                message = json.loads(payload) if channel == 0 and kind == DATA else None
                if message is not None and message.get("id") == wanted:
                    self.pending = kept
                    if "error" in message:
                        raise RuntimeError(message["error"])
                    return message["result"]
                kept.append((channel, kind, payload))

    def read(self, timeout):
        if select.select([self.socket], [], [], timeout)[0]:
            got = self.socket.recv(1 << 20)
            if not got:
                raise EOFError
            self.buffer += got
        frames, at = [], 0
        if not self.framed:
            end = self.buffer.find(b"\n")
            if end >= 0:
                frames.append((0, DATA, bytes(self.buffer[:end])))
                at = end + 1
        else:
            while len(self.buffer) - at >= FRAME.size:
                channel, kind, length = FRAME.unpack_from(self.buffer, at)
                if len(self.buffer) - at - FRAME.size < length:
                    break
                at += FRAME.size
                frames.append((channel, kind, bytes(self.buffer[at:at + length])))
                at += length
                if kind == DATA and channel:
                    self.frame(channel, CREDIT, struct.pack("<I", length))
        del self.buffer[:at]
        return frames


def record(terminal):
    return {
        "origin": "core", "session": os.environ.get("HC_SESSION", ""), "core": "generated",
        "address": terminal["address"], "created": terminal["created_ms"], "name": terminal.get("name"),
        "argv": terminal.get("argv") or [], "cwd": terminal.get("cwd") or "", "labels": terminal.get("labels") or {},
        "parent": terminal.get("parent"), "cols": terminal["cols"], "rows": terminal["rows"],
    }


class Recorder(threading.Thread):
    """Every terminal of one session, until `stop`."""

    def __init__(self, path, folder, clock):
        super().__init__(daemon=True)
        self.path, self.folder, self.clock = path, folder, clock
        self.tapes, self.over, self.away, self.gone = {}, threading.Event(), 0, None
        self.connect()

    def connect(self):
        self.core = Core(self.path)
        self.streams, self.attaching, self.fresh = {}, {}, {}
        snapshot = self.core.call("events.subscribe", {})
        self.events, self.text = snapshot["channel"], b""
        for terminal in snapshot["terminals"]:
            self.meet(terminal)

    def leave(self, seconds):
        """Stops recording for a while, as a recorder that is restarted."""
        self.away = seconds

    def absence(self, seconds):
        self.core.socket.close()
        left = self.clock.now()
        time.sleep(seconds)
        back = self.clock.now()
        self.gone = (left, back)
        for tape in self.tapes.values():
            if not tape.ended:
                tape.write(back, GAP, bytes([RECORDER_DOWN]) + number(left) + number(back) + b"\0")
        self.connect()

    def attach(self, address, reason):
        ask = {"terminal": address, "observe": True, "cols": 0, "rows": 0, "history": HISTORY}
        self.attaching[self.core.request("terminal.attach", ask)] = (address, reason)

    def meet(self, terminal):
        address = terminal["address"]
        if address in self.tapes:
            if self.tapes[address].ended:
                return
            if terminal["state"] == "finished":
                return self.end(address, terminal)
            self.status(address, terminal.get("status"))
            return self.attach(address, ATTACHED_AGAIN)
        now = self.clock.now()
        tape = self.tapes[address] = Tape(os.path.join(self.folder, address + ".events"))
        facts = dict(record(terminal), created=now)
        tape.write(now, RECORD, json.dumps(facts, ensure_ascii=False).encode())
        tape.write(now, SIZE, number(terminal["cols"]) + number(terminal["rows"]))
        if terminal.get("status"):
            tape.write(now, STATUS, json.dumps(terminal["status"], ensure_ascii=False).encode())
        self.attach(address, ATTACHED)

    def status(self, address, status):
        self.tapes[address].write(self.clock.now(), STATUS, json.dumps(status, ensure_ascii=False).encode())

    def end(self, address, data):
        tape = self.tapes[address]
        reason = (data.get("reason") or "").encode()
        ended = optional(data.get("exit_code")) + optional(data.get("signal")) + number(len(reason)) + reason
        tape.write(self.clock.now(), ENDED, ended)
        tape.ended = True

    def event(self, event):
        kind, address, data = event["type"], event.get("terminal"), event.get("data")
        if kind == "created":
            return self.meet(data)
        tape = self.tapes.get(address)
        if tape is None:
            return
        now = self.clock.now()
        if kind == "status":
            self.status(address, data.get("status"))
        elif kind == "turn":
            tape.write(now, TURN, number(data["turn"]))
        elif kind == "title":
            tape.write(now, TITLE, (data.get("title") or "").encode())
        elif kind == "size":
            tape.write(now, SIZE, number(data["cols"]) + number(data["rows"]))
        elif kind == "foreground":
            root = data.get("foreground") if isinstance(data, dict) and "foreground" in data else data
            tape.write(now, FOREGROUND, json.dumps(root, ensure_ascii=False).encode())
        elif kind == "finished":
            self.end(address, data)

    def handle(self, channel, kind, payload):
        if channel == 0 and kind == DATA:
            message = json.loads(payload)
            address, reason = self.attaching.pop(message.get("id"), (None, None))
            if address and "result" in message:
                self.streams[message["result"]["channel"]] = address
                self.fresh[address] = reason
        elif channel == self.events and kind == DATA:
            *lines, self.text = (self.text + payload).split(b"\n")
            for line in lines:
                message = json.loads(line) if line.strip() else {}
                if message.get("method") == "event":
                    self.event(message["params"])
        elif kind == DATA and channel in self.streams:
            address = self.streams[channel]
            reason = self.fresh.pop(address, None)
            if reason is None:
                self.tapes[address].write(self.clock.now(), OUTPUT, payload)
            else:
                self.tapes[address].write(self.clock.now(), PAINT, bytes([reason]) + payload)

    def follow(self):
        for frame in self.core.pending:
            self.handle(*frame)

    def run(self):
        self.follow()
        while not self.over.is_set():
            if self.away:
                self.absence(self.away)
                self.away = 0
                self.follow()
            try:
                for frame in self.core.read(0.2):
                    self.handle(*frame)
            except EOFError:
                return
