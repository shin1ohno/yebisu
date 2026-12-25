"""A client of herdr-core, written for the examiner alone.

It never starts a core, never touches a holder's socket and never types. One
thread owns one `Client`; replies and streams arrive in `pump`.
"""

import json
import os
import re
import select
import socket
import struct
import time
from pathlib import Path

DATA, CREDIT, CLOSE = 0, 1, 2
_HEAD = struct.Struct("<IBI")
MAX_PAYLOAD = 16 << 20
MAX_LINE = 1 << 20

# What a drawing of the screen starts with (ghostty-vt, Terminal::paint). No
# ordinary clear matches it; a program that shows a raw recording can.
PAINT = (b"\x1b[!p\x1b[?2026l\x1b[?9l\x1b[?1000l\x1b[?1001l\x1b[?1002l\x1b[?1003l\x1b[?1004l"
         b"\x1b[?1005l\x1b[?1006l\x1b[?1015l\x1b[?1016l\x1b[?2004l\x1b[?1l\x1b[?66l\x1b[?2031l\x1b[?2048l\x1b[=0;1u"
         b"\x1b[?1049l\x1b[?1047l\x1b[?47l\x1b[H\x1b[2J")
# What the core itself adds after a drawing, and nobody else does.
PAINT_END = re.compile(rb"\x1b\[\?9001[hl](?:\x1b\]7501;[^\x07\x1b]*(?:\x07|\x1b\\))*")


class Closed(Exception):
    """The core went away."""


class CoreError(Exception):
    """The core refused a call; `kind` is its word for the reason."""

    def __init__(self, kind):
        super().__init__(kind)
        self.kind = kind


class Client:
    def __init__(self, path, timeout=10.0):
        self.socket = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.socket.settimeout(timeout)
        try:
            self.socket.connect(str(path))
            self.next_id, self.waiting, self.streams = 0, {}, {}
            self.buffer = bytearray()
            self.framed = False
            self.hello = self.call("hello", {"generation": 1, "framed": True}, timeout)
        except OSError as error:
            self.close()
            raise Closed from error
        except BaseException:
            self.close()
            raise

    def close(self):
        self.socket.close()

    def _send(self, channel, kind, payload):
        try:
            self.socket.sendall(_HEAD.pack(channel, kind, len(payload)) + payload)
        except OSError as error:
            raise Closed from error

    def request(self, method, params, done):
        """Sends a call; `done(result, error)` runs in a later `pump`."""
        self.next_id += 1
        self.waiting[self.next_id] = done
        message = json.dumps({"jsonrpc": "2.0", "id": self.next_id, "method": method, "params": params}).encode()
        if self.framed:
            self._send(0, DATA, message)
        else:
            self.socket.sendall(message + b"\n")

    def call(self, method, params=None, timeout=30.0):
        answer = []
        self.request(method, params or {}, lambda result, error: answer.append((result, error)))
        end = time.monotonic() + timeout
        while not answer:
            left = end - time.monotonic()
            if left <= 0:
                raise Closed
            self.pump(left)
        result, error = answer[0]
        if error is not None:
            detail = error.get("data") if isinstance(error.get("data"), dict) else error
            raise CoreError(str(detail.get("kind") or error.get("kind") or "error"))
        return result

    def attach(self, terminal, on_data, on_close, **how):
        """Opens a stream. `on_data(bytes)` and `on_close(reason)` run in `pump`."""
        params = {"terminal": terminal, "observe": True, "cols": 0, "rows": 0, "history": 0}
        params.update(how)
        result = self.call("terminal.attach", params)
        self.stream(result["channel"], on_data, on_close)
        return result

    def subscribe(self, on_event):
        """The present terminals; later events go to `on_event(params)`."""
        result = self.call("events.subscribe", {})
        rest = bytearray()

        def lines(data):
            rest.extend(data)
            while (at := rest.find(b"\n")) >= 0:
                line = bytes(rest[:at])
                del rest[:at + 1]
                if line.strip():
                    message = json.loads(line)
                    on_event(message.get("method"), message.get("params") or {})
            if len(rest) > MAX_PAYLOAD:
                raise Closed

        self.stream(result["channel"], lines, lambda reason: None)
        return result

    def leave(self, channel):
        """Ends a stream. What is still on its way goes nowhere."""
        self.streams[channel] = (lambda data: None, lambda reason: None)
        self._send(channel, CLOSE, b"")

    def stream(self, channel, on_data, on_close):
        early = self.streams.get(channel)
        self.streams[channel] = (on_data, on_close)
        # Data can overtake the code that handles the reply.
        for kind, payload in early if isinstance(early, list) else []:
            (on_data if kind == DATA else on_close)(payload)

    def pump(self, timeout=0.0):
        """Handles what is there, waiting at most `timeout` seconds for it."""
        if not select.select([self.socket], [], [], max(0.0, timeout))[0]:
            return False
        try:
            got = self.socket.recv(1 << 20)
        except OSError as error:
            raise Closed from error
        if not got:
            raise Closed
        self.buffer += got
        self._parse()
        return True

    def _parse(self):
        if not self.framed:
            at = self.buffer.find(b"\n")
            if at < 0:
                if len(self.buffer) > MAX_LINE:
                    raise Closed
                return
            message = json.loads(bytes(self.buffer[:at]))
            del self.buffer[:at + 1]
            self.framed = bool((message.get("result") or {}).get("framed"))
            if not self.framed:
                raise Closed
            self._reply(message)
        frames, at = [], 0
        while len(self.buffer) - at >= _HEAD.size:
            channel, kind, size = _HEAD.unpack_from(self.buffer, at)
            if size > MAX_PAYLOAD:
                raise Closed
            if len(self.buffer) - at - _HEAD.size < size:
                break
            at += _HEAD.size
            frames.append((channel, kind, bytes(self.buffer[at:at + size])))
            at += size
        del self.buffer[:at]
        # Credit first: a core that waits for us holds back the programs.
        credit = {}
        for channel, kind, payload in frames:
            if channel and kind == DATA:
                credit[channel] = credit.get(channel, 0) + len(payload)
        for channel, size in credit.items():
            self._send(channel, CREDIT, struct.pack("<I", size))
        for channel, kind, payload in frames:
            if channel == 0 and kind == DATA:
                self._reply(json.loads(payload))
            elif kind in (DATA, CLOSE):
                stream = self.streams.setdefault(channel, [])
                if isinstance(stream, list):
                    stream.append((kind, payload))
                else:
                    stream[0 if kind == DATA else 1](payload)

    def _reply(self, message):
        done = self.waiting.pop(message.get("id"), None)
        if done:
            done(message.get("result"), message.get("error"))


def state_root():
    base = os.environ.get("XDG_STATE_HOME") or os.path.join(os.path.expanduser("~"), ".local", "state")
    return Path(base) / "herdr-core"


def sessions(root):
    """`(session, socket path)` of every core that has run here."""
    found = []
    for lock in sorted(Path(root).glob("*/core.lock")):
        try:
            path = lock.read_text(encoding="utf-8", errors="replace").strip()
        except OSError:
            continue
        if path and ".holder." not in os.path.basename(path) and len(path.encode()) < 104:
            found.append((lock.parent.name, path))
    return found


def headless(config=None):
    """The size a terminal without viewers has."""
    base = os.environ.get("XDG_CONFIG_HOME") or os.path.join(os.path.expanduser("~"), ".config")
    try:
        text = Path(config or Path(base) / "herdr-core" / "config.toml").read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError):
        text = ""
    match = re.search(r'^\s*headless\s*=\s*["\'](\d+)x(\d+)["\']', text, re.M)
    return (int(match[1]), int(match[2])) if match else (200, 120)


OBSERVER = {"observe": True, "cols": 0, "rows": 0}


def seat(record, started_ms, version, plain_size):
    """How to attach without changing the terminal's size.

    Before 0.1.23 the core applies its size rule when an observer comes: with
    no typing viewer the terminal gets the headless size. That can only change
    something after the core restarted, when the old size is still in the
    record and its viewer is not back. There a viewer that could type but
    never does leaves the size alone: 0.1.13 ignores one without a size, and
    others keep the size they are given.
    """
    numbers = tuple(map(int, re.findall(r"\d+", version or "")[:3]))
    if numbers >= (0, 1, 23) or (record.get("cols"), record.get("rows")) == plain_size:
        return OBSERVER
    if record.get("created_ms", 0) >= started_ms:
        return OBSERVER
    guest = {"observe": False, "resumed": True, "cols": 0, "rows": 0}
    return guest if numbers <= (0, 1, 13) else {**guest, "cols": record["cols"], "rows": record["rows"]}
