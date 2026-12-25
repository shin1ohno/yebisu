"""The machines the app connects to: Herdr 2 hosts that this program plays, behind a private sshd each.

What a terminal received is what its program would have read from its PTY. It is written down here, on the host's side
of the connection, with the time and the connection it came on. The program in every terminal is a small echo with a
prompt, so that the app has something to draw and the cursor moves as in a shell.
"""
import base64
import json
from pathlib import Path
import shutil
import socket
import tempfile
import threading
import time

from core_wire import CLOSE, DATA, Decoder, RESIZE, WireError, event, frame, hello, refusal, reply
from gate import Gate
from sshd import Sshd, user

PROMPT = b"$ "
APP_DOC = "herdr-app"
MODES = b"\x1b[?2004h"  # Bracketed paste, as every current shell asks for: a paste is told from typing.
MAX_HISTORY = 1 << 16


class Terminal:
    """One terminal and the echo program in it."""

    def __init__(self, address, title):
        self.address, self.title = address, title
        self.size = (80, 24)
        self.line = ""
        self.pending = b""
        self.history = f"{title}\r\n".encode() + PROMPT

    def record(self):
        return {"address": self.address, "argv": ["zsh"], "cols": self.size[0], "rows": self.size[1], "cwd": "/tmp",
                "labels": {}, "state": "live", "pid": 4000 + int(self.address[1:]), "title": self.title,
                "foreground": {"pid": 4000 + int(self.address[1:]), "name": "zsh", "argv": ["zsh"], "cwd": "/tmp"}}

    def text_lines(self):
        """The screen as lines of text, for a host that sends pictures."""
        screen = self.history.decode(errors="replace").replace("\x1b[K", "\0").split("\r\n")
        return [line.rsplit("\r\0", 1)[-1] for line in screen]

    def echo(self, data):
        """What the program prints for `data`; it never prints an escape sequence that it was sent."""
        out = b""
        text = (self.pending + data).decode(errors="surrogateescape")
        self.pending = b""
        if text and "\udc80" <= text[-1] <= "\udcff":
            # The rest of a character may come with the next read.
            kept = len(text.rstrip("".join(map(chr, range(0xDC80, 0xDD00)))))
            self.pending, text = text[kept:].encode(errors="surrogateescape")[-3:], text[:kept]
        skip = False
        for letter in text:
            if skip:
                skip = not letter.isalpha() and letter != "~"
            elif letter == "\x1b":
                skip = True
            elif letter == "\r":
                self.line = ""
                out += b"\r\n" + PROMPT
            elif letter == "\x7f":
                if self.line:
                    self.line = self.line[:-1]
                    out += b"\r\x1b[K" + PROMPT + self.line.encode(errors="replace")
            elif letter >= " " and not "\udc80" <= letter <= "\udcff":
                self.line += letter
                out += letter.encode()
        self.history = (self.history + out)[-MAX_HISTORY:]
        return out


class Link:
    """One connection of the app to the machine's core."""

    def __init__(self, machine, line, number):
        self.machine, self.line, self.number = machine, line, number
        self.lock = threading.Lock()
        self.terminals = {}
        self.subscriptions = set()
        self.channels = 0
        self.held = []

    def send(self, data):
        with self.lock:
            self.line.sendall(data)

    def paint(self, channel, data):
        """A terminal's output, kept back while the machine holds its frames."""
        with self.lock:
            if self.machine.holding:
                self.held.append(frame(channel, DATA, data))
            else:
                self.line.sendall(frame(channel, DATA, data))

    def release(self):
        with self.lock:
            held, self.held = self.held, []
            self.line.sendall(b"".join(held))

    def channel(self):
        self.channels += 1
        return self.channels

    def serve(self, rest):
        head, _, rest = self._first_line(rest)
        self.send(hello(json.loads(head), self.machine.core_id, self.machine.name))
        decoder = Decoder()
        while True:
            for channel, kind, payload in decoder.push(rest):
                self.take(channel, kind, payload)
            rest = self.line.recv(65536)
            if not rest:
                return

    def _first_line(self, pending):
        while b"\n" not in pending:
            data = self.line.recv(65536)
            if not data:
                raise WireError("no hello")
            pending += data
        return pending.partition(b"\n")

    def take(self, channel, kind, payload):
        if channel == 0:
            if kind == DATA:
                request = json.loads(payload)
                self.machine.answer(self, request)
            return
        terminal = self.terminals.get(channel)
        if kind == DATA and terminal:
            self.machine.received(self, terminal, payload)
        elif kind == RESIZE and terminal:
            terminal.size = (int.from_bytes(payload[:2], "little"), int.from_bytes(payload[2:4], "little"))
        elif kind == CLOSE:
            self.terminals.pop(channel, None)
            self.subscriptions.discard(channel)


class Machine:
    """One host with one Herdr 2 core. `spaces` is [(space name, [tab name, ...]), ...]; every tab has one terminal."""
    kind = "herdr2"

    def __init__(self, name, spaces, log, ssh=True):
        self.name, self.log = name, log
        self.core_id = f"core-{name}"
        self.lock = threading.RLock()
        self.work = Path(tempfile.mkdtemp(prefix="yri-", dir="/tmp"))
        self.links = set()
        self.link_count = 0
        self.commands = []
        self.reset(spaces)
        self.path = self.work / "relay"
        self.listener = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.listener.bind(str(self.path))
        self.listener.listen(64)
        threading.Thread(target=self._accept, daemon=True).start()
        self.sshd = self.gate = None
        if ssh:
            self.sshd = Sshd(self.work, self.path)
            self.gate = Gate(self.sshd.port)
            self.target = f"{user()}@127.0.0.1:{self.gate.port}"

    def reset(self, spaces):
        """The machine as it is before a scenario."""
        with self.lock:
            self.holding = False
            self.sequence = 0
            self.terminals = {}
            self.next = 1
            tree = []
            for index, (space, tabs) in enumerate(spaces, 1):
                entry = {"id": f"sp{index:032d}", "name": space, "folder": f"/tmp/{space}", "tabs": []}
                for tab in tabs:
                    entry["tabs"].append(self._tab(tab))
                tree.append(entry)
            self.docs = {APP_DOC: ({"spaces": tree}, 1)}

    def _tab(self, name):
        terminal = self.add_terminal(name)
        number = int(terminal.address[1:])
        tab = f"tb{number:032d}"
        block = {"id": f"p{number:032d}", "type": "block", "content": {"terminal": terminal.address}}
        return {"id": tab, "name": name, "root": {"id": tab, "type": "row", "children": [block]}}

    def add_terminal(self, title):
        with self.lock:
            address = f"t{self.next}"
            self.next += 1
            self.terminals[address] = Terminal(address, title)
            return self.terminals[address]

    def known_host(self):
        kind, key = self.sshd.public
        return f"[127.0.0.1]:{self.gate.port} {kind} {key}\n"

    # The relay's side

    def _accept(self):
        while True:
            try:
                line, _ = self.listener.accept()
            except OSError:
                return
            threading.Thread(target=self._session, args=(line,), daemon=True).start()

    def _session(self, line):
        try:
            pending = b""
            while b"\n" not in pending:
                data = line.recv(65536)
                if not data:
                    return
                pending += data
            head, rest = pending.split(b"\n", 1)
            command = json.loads(head)["command"]
            kind = self.kind_of(command)
            with self.lock:
                self.commands.append({"t": time.monotonic(), "kind": kind, "command": command[:4000]})
            if kind in self.streams():
                line.sendall(b'{"stream": true}\n')
                self._connect(line, rest)
            else:
                code, output = self.run(kind)
                body = {"exit": code, "output": base64.b64encode(output).decode()}
                line.sendall(json.dumps(body).encode() + b"\n")
        except (OSError, WireError, ValueError, KeyError) as error:
            self.log.note(self.name, f"session ended: {type(error).__name__}: {error}")
        finally:
            line.close()

    @staticmethod
    def kind_of(command):
        """Which of the app's questions this is. Nothing the app sends is ever run."""
        for mark, kind in (("connect --session", "connect"), ("YEBISU_CORE_DISCOVERY", "discover"),
                           ("herdr-core-available:1", "core-probe"), ("printf 'installed", "installed"),
                           ("herdr-probe:done", "herdr1-probe"), ("remote-client-bridge", "herdr1-bridge")):
            if mark in command:
                return kind
        return "other"

    def streams(self):
        """The questions that open a connection instead of being answered."""
        return ("connect",)

    def run(self, kind):
        """The exit status and output a machine with Herdr 2 only gives."""
        if kind == "discover":
            with self.lock:
                rows = [terminal.record() for terminal in self.terminals.values()]
            return 0, json.dumps(["default", [self.core_id, rows, 4000]]).encode() + b"\n"
        return {"core-probe": (0, b"herdr-core-available:1\n"), "installed": (0, b"installed\0"),
                "herdr1-probe": (0, b"herdr-probe:done\n"), "herdr1-bridge": (127, b"")}.get(kind, (1, b""))

    def _connect(self, line, rest):
        with self.lock:
            self.link_count += 1
            link = Link(self, line, self.link_count)
            self.links.add(link)
        try:
            link.serve(rest)
        finally:
            with self.lock:
                self.links.discard(link)

    # The core's side

    def received(self, link, terminal, payload):
        self.log.add(self.name, terminal.address, link.number, payload)
        self.broadcast(terminal, terminal.echo(payload))

    def broadcast(self, terminal, output):
        if not output:
            return
        with self.lock:
            links = list(self.links)
        for link in links:
            for channel, shown in list(link.terminals.items()):
                if shown is terminal:
                    try:
                        link.paint(channel, output)
                    except OSError:
                        pass

    def announce(self, kind, data, terminal=None):
        with self.lock:
            self.sequence += 1
            line = event(kind, self.sequence, data, terminal)
            links = list(self.links)
        for link in links:
            for channel in list(link.subscriptions):
                try:
                    link.send(frame(channel, DATA, line))
                except OSError:
                    pass

    def answer(self, link, request):
        method, params = request.get("method"), request.get("params") or {}
        known = self.terminals.get(params.get("terminal"))
        if method in ("terminal.attach", "terminal.get", "terminal.kill") and not known:
            return link.send(reply(request, error=refusal("not_found", f"no terminal {params.get('terminal')}")))
        if method == "terminal.attach":
            channel = link.channel()
            link.terminals[channel] = known
            known.size = (params.get("cols", 80), params.get("rows", 24))
            link.send(reply(request, {"channel": channel, "terminal": known.record()}))
            return link.paint(channel, MODES + b"\x1b[2J\x1b[H" + known.history)
        if method == "events.subscribe":
            channel = link.channel()
            link.subscriptions.add(channel)
            link.send(reply(request, {"channel": channel, "seq": self.sequence, "terminals": self.records()}))
        elif method == "terminal.list":
            link.send(reply(request, {"hidden_finished": 0, "terminals": self.records()}))
        elif method == "terminal.get":
            link.send(reply(request, known.record()))
        elif method == "terminal.run":
            made = self.add_terminal(params.get("name") or "new")
            link.send(reply(request, made.record()))
            self.announce("created", made.record(), made.address)
        elif method == "terminal.kill":
            with self.lock:
                self.terminals.pop(known.address, None)
            link.send(reply(request, {**known.record(), "state": "finished"}))
            self.announce("finished", {"reason": "killed"}, known.address)
        elif method == "doc.get":
            value, version = self.docs.get(params.get("name"), (None, 0))
            link.send(reply(request, {"value": value, "version": version}))
        elif method == "doc.set":
            self._write(link, request, params)
        elif method == "server.status":
            link.send(reply(request, {"pid": 4000}))
        else:
            link.send(reply(request, error=refusal("unknown_method", f"no method {method}")))

    def _write(self, link, request, params):
        name = params.get("name")
        with self.lock:
            _, version = self.docs.get(name, (None, 0))
            stale = params.get("version") != version
            if not stale:
                self.docs[name] = (params.get("value"), version + 1)
        if stale:
            return link.send(reply(request, error=refusal("conflict", f"version is {version}")))
        link.send(reply(request, {"version": version + 1}))
        self.announce("doc", {"name": name, "version": version + 1})

    def records(self):
        with self.lock:
            return [terminal.record() for terminal in self.terminals.values()]

    # What a scenario makes happen

    def hold_frames(self):
        with self.lock:
            self.holding = True

    def release_frames(self):
        with self.lock:
            self.holding = False
            links = list(self.links)
        for link in links:
            try:
                link.release()
            except OSError:
                pass

    def print(self, address, text):
        """The program prints something without being asked."""
        terminal = self.terminals[address]
        terminal.history += text.encode()
        self.broadcast(terminal, text.encode())

    def close(self):
        for part in (self.gate, self.sshd):
            if part:
                part.close()
        self.listener.close()
        shutil.rmtree(self.work, ignore_errors=True)


class Log:
    """Every byte that arrived, in the order of arrival, over all machines."""

    def __init__(self):
        self.lock = threading.Lock()
        self.entries = []
        self.notes = []
        self.last = time.monotonic()

    def add(self, machine, terminal, link, data):
        with self.lock:
            self.last = time.monotonic()
            self.entries.append({"t": self.last, "machine": machine, "terminal": terminal, "link": link,
                                 "bytes": data.hex()})

    def note(self, machine, text):
        with self.lock:
            self.notes.append({"t": time.monotonic(), "machine": machine, "note": text})

    def clear(self):
        with self.lock:
            self.entries, self.notes = [], []

    def bytes_of(self, machine, terminal):
        with self.lock:
            return b"".join(bytes.fromhex(entry["bytes"]) for entry in self.entries
                            if (entry["machine"], entry["terminal"]) == (machine, terminal))


def check_tools():
    """What this needs from the machine it runs on."""
    return [tool for tool in ("/usr/sbin/sshd", "ssh-keygen") if not shutil.which(tool)]
