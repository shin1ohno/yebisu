#!/usr/bin/env python3
"""Type cases into a real agent on a real Herdr 2 server, one settled screen per key.

Writes a log the ignored test `box_lab` of yebisu-predict reads. One line each:

    h <json>          program, version, variant, cols, rows
    c <us> <name>     a case starts, with an empty box
    o <us> <hex>      raw program output
    k <us> <token>    one key, written now
    s <us>            the screen has been quiet: it shows every key so far

A case is a string of keys: a character is one key, {text} is one input method
commit, <name> is a named key or chord: <bs> <left> <s-enter> <c-a> <a-b>
<c-left>; <lt>, <gt>, <lc> and <rc> are the four marks themselves, <wait> is
half a second, <paste:text> is one bracketed paste.

    record.py --core PATH --programs tools/typing-lab/programs --program claude
              --cols 80 --cases cases/wrap.json --out claude-80.log
"""

import argparse
import json
import os
import select
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
CSI = {"up": "A", "down": "B", "right": "C", "left": "D", "home": "H", "end": "F"}
TILDE = {"delete": 3, "insert": 2, "pageup": 5, "pagedown": 6}
CODES = {"enter": 13, "tab": 9, "bs": 127, "esc": 27, "space": 32}
LITERAL = {"lt": "<", "gt": ">", "lc": "{", "rc": "}"}


def tokens(case):
    """The keys of a case, as log tokens: 't:' + text, or the name of a key."""
    at = 0
    while at < len(case):
        c = case[at]
        if c == "<":
            end = case.index(">", at)
            name = case[at + 1:end]
            yield "t:" + LITERAL[name] if name in LITERAL else name
            at = end + 1
        elif c == "{":
            end = case.index("}", at)
            yield "t:" + case[at + 1:end]
            at = end + 1
        else:
            yield "t:" + c
            at += 1


def encode(token, kitty):
    """The bytes the app's emulator sends for a token."""
    if token.startswith("t:"):
        return token[2:].encode()
    if token.startswith("paste:"):
        return b"\x1b[200~" + token[6:].encode() + b"\x1b[201~"
    *mods, name = token.split("-") if token != "-" else [token]
    bits = sum({"s": 1, "a": 2, "c": 4}[mod] for mod in mods)
    if name in CSI:
        return (f"\x1b[1;{bits + 1}{CSI[name]}" if bits else f"\x1b[{CSI[name]}").encode()
    if name in TILDE:
        return (f"\x1b[{TILDE[name]};{bits + 1}~" if bits else f"\x1b[{TILDE[name]}~").encode()
    if name in CODES:
        if bits == 0:
            return b"\x1b[27u" if name == "esc" and kitty else bytes([CODES[name]])
        if kitty:
            return f"\x1b[{CODES[name]};{bits + 1}u".encode()
        return b"\x1b" + bytes([CODES[name]]) if bits == 2 else bytes([CODES[name]])
    if kitty:
        return f"\x1b[{ord(name)};{bits + 1}u".encode()
    if bits & 4:
        name = chr(ord(name) & 31)
    return (b"\x1b" if bits & 2 else b"") + name.encode()


class Session:
    """One program on its own server, over the framed socket protocol."""

    def __init__(self, args, run, out):
        self.out, self.run = out, run
        self.buffer, self.replies, self.channel = b"", {}, None
        self.heard, self.kitty, self.start = 0.0, False, time.monotonic()
        env = {k: v for k, v in os.environ.items() if k in ("PATH", "LANG")}
        env.update(HOME=str(run / "h"), HC_SESSION="box", HC_SOCKET=str(run / "s"),
                   XDG_RUNTIME_DIR=str(run / "r"), SHELL="/bin/bash", LANG="C.UTF-8",
                   TERM="xterm-256color")
        for name in ("h", "r", "lab"):
            (run / name).mkdir()
        self.env, self.core = env, args.core
        self.mock = subprocess.Popen(
            [sys.executable, str(args.programs / "mock_llm.py")],
            env={**env, "MOCK_PORT_FILE": str(run / "url")},
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        subprocess.run([args.core, "server", "start"], env=env, timeout=20,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=False)
        deadline = time.monotonic() + 10
        while not (run / "url").exists() and time.monotonic() < deadline:
            time.sleep(0.02)
        lab = {"LAB_RUN_DIR": str(run / "lab"), "LAB_VERSION": args.version,
               "LAB_VARIANT": args.variant, "LAB_MOCK_URL": (run / "url").read_text().strip()}
        if "LAB_PROGS" in os.environ:
            lab["LAB_PROGS"] = os.environ["LAB_PROGS"]
        self.socket = socket.socket(socket.AF_UNIX)
        self.socket.connect(str(run / "s"))
        hello = {"jsonrpc": "2.0", "id": 0, "method": "hello",
                 "params": {"framed": True, "generation": 1}}
        self.socket.sendall(json.dumps(hello).encode() + b"\n")
        while b"\n" not in self.buffer:
            self.buffer += self.socket.recv(65536)
        self.buffer = self.buffer.split(b"\n", 1)[1]
        shell = ["bash", str(args.programs / args.program / "run.sh")]
        made = self.call(1, "terminal.run", {"argv": shell, "cwd": str(run / "h"), "env": lab,
                                             "cols": args.cols, "rows": args.rows})["result"]
        self.terminal = made.get("address") or made["terminal"]["address"]
        self.call(2, "terminal.attach", {"terminal": self.terminal, "cols": args.cols,
                                         "rows": args.rows, "history": 0})

    def log(self, kind, rest=""):
        self.out.write(f"{kind} {int((time.monotonic() - self.start) * 1e6)} {rest}\n")

    def send(self, channel, kind, payload):
        self.socket.sendall(struct.pack("<IBI", channel, kind, len(payload)) + payload)

    def frames(self):
        while len(self.buffer) >= 9:
            channel, kind, size = struct.unpack("<IBI", self.buffer[:9])
            if len(self.buffer) < 9 + size:
                return
            payload, self.buffer = self.buffer[9:9 + size], self.buffer[9 + size:]
            if channel == 0:
                reply = json.loads(payload)
                self.replies[reply.get("id")] = reply
                if reply.get("id") == 2:
                    self.channel = reply["result"]["channel"]
            elif kind == 0 and channel == self.channel:
                self.send(channel, 1, struct.pack("<I", size))
                self.heard = time.monotonic()
                if b"\x1b[>" in payload and b"u" in payload:
                    self.kitty = True
                self.log("o", payload.hex())

    def pump(self, until):
        while True:
            self.frames()
            left = until - time.monotonic()
            if left <= 0:
                return
            if select.select([self.socket], [], [], left)[0]:
                data = self.socket.recv(1 << 20)
                if not data:
                    raise SystemExit("the server closed the connection")
                self.buffer += data

    def call(self, number, method, params):
        request = {"jsonrpc": "2.0", "id": number, "method": method, "params": params}
        self.send(0, 0, json.dumps(request).encode())
        deadline = time.monotonic() + 20
        while number not in self.replies and time.monotonic() < deadline:
            self.pump(time.monotonic() + 0.01)
        return self.replies[number]

    def settle(self, quiet, first, most):
        """Waits for output after now, then for `quiet` seconds without any."""
        asked = time.monotonic()
        while time.monotonic() < asked + most:
            self.pump(time.monotonic() + 0.004)
            now = time.monotonic()
            if self.heard > asked and now - self.heard > quiet:
                break
            if self.heard <= asked and now - asked > first:
                break
        self.log("s")

    def key(self, token, quiet):
        if token == "wait":
            self.pump(time.monotonic() + 0.5)
            self.log("s")
            return
        self.log("k", token.replace("\n", "\\n"))
        self.send(self.channel, 0, encode(token, self.kitty))
        # Older Claude Code reads a paste in the background.
        self.settle(0.3 if token.startswith("paste:") else quiet, 0.35, 1.5)

    def clear(self, count):
        """Empties the box. Ctrl+C would also arm the program's quit."""
        self.log("k", "clear")
        for part in [encode("down", self.kitty)] * 12 + [encode("end", self.kitty)]:
            self.send(self.channel, 0, part)
            self.pump(time.monotonic() + 0.004)
        self.settle(0.05, 0.12, 1.5)
        for start in range(0, count + 20, 40):
            self.send(self.channel, 0, b"\x7f" * min(40, count + 20 - start))
            self.pump(time.monotonic() + 0.02)
        self.settle(0.15, 0.3, 3.0)

    def close(self):
        try:
            self.call(9, "terminal.kill", {"terminal": self.terminal})
        except (OSError, KeyError, SystemExit):
            pass
        subprocess.run([self.core, "server", "stop"], env=self.env, timeout=20, check=False,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.mock.kill()
        reap(str(self.run))


def reap(marker):
    """Stops what this run left behind: only processes that carry its path."""
    for entry in Path("/proc").iterdir():
        if not entry.name.isdigit() or int(entry.name) == os.getpid():
            continue
        try:
            environment = (entry / "environ").read_bytes()
        except OSError:
            continue
        if marker.encode() + b"/" in environment:
            try:
                os.kill(int(entry.name), signal.SIGKILL)
            except OSError:
                pass


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--core", required=True, help="herdr-core binary")
    parser.add_argument("--programs", type=Path, default=HERE.parent / "programs")
    parser.add_argument("--program", required=True, help="a directory of --programs")
    parser.add_argument("--version", default="")
    parser.add_argument("--variant", default="default")
    parser.add_argument("--cols", type=int, default=100)
    parser.add_argument("--rows", type=int, default=30)
    parser.add_argument("--quiet", type=float, default=0.03, help="seconds of silence")
    parser.add_argument("--cases", required=True, help="JSON: {name: keys}")
    parser.add_argument("--only", default="", help="names of cases, comma-separated")
    parser.add_argument("--out", required=True)
    args = parser.parse_args()
    args.programs = args.programs.resolve()
    cases = json.loads(Path(args.cases).read_text(encoding="utf-8"))
    if args.only:
        cases = {name: cases[name] for name in args.only.split(",")}
    # A stopped recorder still stops the programs it started.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    run = Path(tempfile.mkdtemp(prefix="yb", dir="/tmp"))
    with open(args.out, "w", encoding="utf-8") as out:
        head = {key: getattr(args, key) for key in ("program", "version", "variant", "cols", "rows")}
        out.write("h " + json.dumps(head) + "\n")
        session = Session(args, run, out)
        try:
            session.pump(time.monotonic() + 1.0)
            session.settle(1.0, 6.0, 15.0)
            for name, keys in cases.items():
                session.log("c", name)
                for token in tokens(keys):
                    session.key(token, args.quiet)
                session.clear(len(keys))
        finally:
            session.close()
            shutil.rmtree(run, ignore_errors=True)


if __name__ == "__main__":
    main()
