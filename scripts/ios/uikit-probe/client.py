"""Talks to the probe app and types into it, by three routes.

`App` is the app's own control socket. A typer has `key(name, mods)`; `HidTyper` also has `down` and `up`.
Key names are the US key caps (`a`, `3`, `;`) or one of NAMED.
"""
import json
import os
from pathlib import Path
import select
import socket
import subprocess
import time

APP_PORT = 47001
TYPER_PORT = 47002
# USB HID keyboard usages.
NAMED = {"return": 40, "escape": 41, "delete": 42, "tab": 43, "space": 44, "comma": 54, "caps": 57, "f1": 58,
         "right": 79, "left": 80, "down": 81, "up": 82}
PUNCTUATION = {"-": 45, "=": 46, "[": 47, "]": 48, "\\": 49, ";": 51, "'": 52, "`": 53, ",": 54, ".": 55, "/": 56}
MODIFIERS = {"control": 224, "shift": 225, "option": 226, "command": 227}
# How a scenario writes a key with a modifier.
PREFIXES = {"^": "control", "+": "shift", "~": "option", "!": "command"}
SETTLE_LIMIT = 4.0


class ProbeError(Exception):
    """The probe app, the typing test or the key injector did not do what was asked."""


def usage(name):
    """The HID usage of a key name."""
    if name in NAMED:
        return NAMED[name]
    if name in PUNCTUATION:
        return PUNCTUATION[name]
    if len(name) == 1 and "a" <= name <= "z":
        return 4 + ord(name) - ord("a")
    if len(name) == 1 and "1" <= name <= "9":
        return 30 + ord(name) - ord("1")
    if name == "0":
        return 39
    raise ProbeError(f"no key named {name!r}")


class Line:
    """One JSON line out, one back."""

    def __init__(self, port, timeout=60.0):
        self.port, self.timeout = port, timeout
        self.socket, self.pending = None, b""

    def connect(self, limit):
        end = time.monotonic() + limit
        while True:
            try:
                self.socket = socket.create_connection(("127.0.0.1", self.port), timeout=self.timeout)
                self.pending = b""
                return
            except OSError as error:
                if time.monotonic() >= end:
                    raise ProbeError(f"nothing answers on port {self.port}: {error}") from error
                time.sleep(0.5)

    def close(self):
        if self.socket:
            self.socket.close()
        self.socket = None

    def ask(self, **command):
        if self.socket is None:
            self.connect(5)
        try:
            self.socket.sendall(json.dumps(command).encode() + b"\n")
            while b"\n" not in self.pending:
                part = self.socket.recv(1 << 16)
                if not part:
                    raise ProbeError(f"port {self.port} closed during {command}")
                self.pending += part
        except OSError as error:
            self.close()
            raise ProbeError(f"port {self.port}: {error} during {command}") from error
        line, self.pending = self.pending.split(b"\n", 1)
        reply = json.loads(line)
        if "error" in reply:
            raise ProbeError(f"{command}: {reply['error']}")
        return reply


class App(Line):
    def __init__(self):
        super().__init__(APP_PORT, timeout=20.0)

    def state(self):
        return self.ask(cmd="state")

    def settle(self, since, quiet=200, least=0.25):
        """Waits until something was recorded after line `since` and nothing more came for `quiet` ms.

        Returns the state; after SETTLE_LIMIT seconds as it is then."""
        start = time.monotonic()
        while True:
            state = self.state()
            waited = time.monotonic() - start
            if waited >= least and state["seq"] > since and state["idle_ms"] >= quiet:
                return state
            if waited >= SETTLE_LIMIT:
                return state
            time.sleep(0.05)


class HidTyper:
    """Hardware key events through CoreSimulator, with separate downs and ups (hid/simkeys.m)."""
    name = "hid"

    def __init__(self, tool, udid, env):
        self.process = subprocess.Popen([str(tool), udid], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=subprocess.STDOUT, text=True, bufsize=1, env=env)
        self.banner, self.pending = [], b""
        # How much longer than asked each pause between two events was, in milliseconds.
        self.late = []
        while True:
            line = self._line(60)
            self.banner.append(line)
            if line == "ready":
                return
            if line.startswith("error"):
                raise ProbeError(f"simkeys: {' | '.join(self.banner)}")

    def _line(self, limit):
        """The next answer. It is read from the pipe itself: `select` does not see lines that a buffered reader
        already took, which happens when many keys are sent as one block."""
        source = self.process.stdout.fileno()
        end = time.monotonic() + limit
        while b"\n" not in self.pending:
            ready, _, _ = select.select([source], [], [], max(0.0, end - time.monotonic()))
            data = os.read(source, 1 << 16) if ready else b""
            if not data:
                raise ProbeError(f"simkeys gave no answer (exit {self.process.poll()}) after {self.banner}")
            self.pending += data
        line, self.pending = self.pending.split(b"\n", 1)
        return line.decode(errors="replace").strip()

    def _send(self, *lines):
        self.process.stdin.write("".join(line + "\n" for line in lines))
        self.process.stdin.flush()
        for line in lines:
            answer = self._line(20)
            word, _, slept = answer.partition(" ")
            if word != "ok":
                raise ProbeError(f"simkeys {line}: {answer}")
            if slept:
                self.late.append(int(slept) - int(line.split()[1]))

    def pauses(self):
        """In words, how exact the timing of the keys was."""
        late = sorted(self.late)
        if not late:
            return "no pauses"
        return (f"{len(late)} pauses, too long by {late[len(late) // 2]} ms in the middle, "
                f"{late[len(late) * 95 // 100]} ms at 95 %, {late[-1]} ms at worst")

    def key(self, name, mods=()):
        held = [MODIFIERS[mod] for mod in mods]
        self._send(*(f"down {code}" for code in held), f"down {usage(name)}", "sleep 40", f"up {usage(name)}",
                   *(f"up {code}" for code in reversed(held)))

    def fast(self, names):
        """The keys one after the other, as fast as the Simulator takes them."""
        self._send(*self._events(names, []))

    def paced(self, names, milliseconds):
        """The keys one after the other, each down for half of `milliseconds` and up for the other half."""
        self._send(*self._events(names, [f"sleep {milliseconds // 2}"]))

    @staticmethod
    def _events(names, pause):
        lines = []
        for name in names:
            if name[0] == "%":
                lines.append(f"sleep {int(name[1:])}")
                continue
            held = [f" {MODIFIERS[PREFIXES[name[0]]]}"] if len(name) > 1 and name[0] in PREFIXES else []
            code = f" {usage(name[1:] if held else name)}"
            lines += ["down" + key for key in [*held, code]] + pause + ["up" + key for key in [code, *held]] + pause
        return lines

    def down(self, name):
        self._send(f"down {MODIFIERS.get(name) or usage(name)}")

    def up(self, name):
        self._send(f"up {MODIFIERS.get(name) or usage(name)}")

    def close(self):
        self.process.stdin.close()
        try:
            self.process.wait(5)
        except subprocess.TimeoutExpired:
            self.process.kill()


class KeyTyper:
    """XCUITest's typeKey, which presses and releases at once."""
    name = "typekey"

    def __init__(self, line):
        self.line = line

    def key(self, name, mods=()):
        reply = self.line.ask(cmd="key", key=name, mods=list(mods))
        if reply.get("issues"):
            raise ProbeError(f"typeKey {name}: {reply['issues']}")


# The key caps of each software layout for the US key names the scenarios use.
CAPS = {
    "ko": dict(zip("qwertasdfgzxcvyuiophjklbnm", "ㅂㅈㄷㄱㅅㅁㄴㅇㄹㅎㅋㅌㅊㅍㅛㅕㅑㅐㅔㅗㅓㅏㅣㅠㅜㅡ")),
    "zh_Hant": {"s": "ㄋ", "u": "ㄧ", "3": "三聲、", "c": "ㄏ", "l": "ㄠ"},
}
SOFT_NAMES = {"return": ["Return", "return", "改行", "换行", "換行", "Return 키", "retour"],
              "delete": ["delete", "Delete"], "space": ["space", "空白"]}


class SoftTyper:
    """Touches on the software keyboard's keys, found once per input source."""
    name = "touch"

    def __init__(self, line):
        self.line, self.mode, self.frames = line, None, {}

    def load(self, mode):
        """Reads the frames of all keys that are up now; returns the elements."""
        elements = self.line.ask(cmd="tree", keyboard=True).get("elements", [])
        self.mode, self.frames = mode, {}
        for element in elements:
            for text in (element["label"], element["id"]):
                if text and element["frame"][2] < 700:
                    self.frames.setdefault(text, element["frame"])
        return elements

    def names(self, name):
        for prefix, caps in CAPS.items():
            if self.mode.startswith(prefix) and name in caps:
                return [caps[name]]
        return SOFT_NAMES.get(name, [name, name.upper()])

    def find(self, name):
        for text in self.names(name):
            if text in self.frames:
                return self.frames[text]
        raise ProbeError(f"no software key {name!r} in {self.mode}: {sorted(self.frames)}")

    def key(self, name, mods=()):
        if mods:
            raise ProbeError(f"no modifiers on the software keyboard: {mods} {name}")
        self.point("tap", self.find(name))

    def hold(self, name, seconds):
        self.point("press", self.find(name), hold=seconds)

    def point(self, command, frame, **more):
        x, y, width, height = frame
        reply = self.line.ask(cmd=command, x=x + width / 2, y=y + height / 2, **more)
        if reply["seconds"] > 5:
            print(f"PROBE slow {command}: {reply['seconds']:.1f} s", flush=True)
        if reply.get("issues"):
            raise ProbeError(f"{command} at {frame}: {reply['issues']}")


def copy_trace(source, target):
    """Copies the app's JSONL as it is now, whole lines only."""
    data = Path(source).read_bytes()
    Path(target).write_bytes(data[:data.rfind(b"\n") + 1])
