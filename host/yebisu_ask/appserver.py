"""Codex's app-server daemon: a WebSocket client on its Unix socket, standard library only."""

import base64
import json
import os
import select
import socket
import struct
import sys
import time

from .files import shown

LIMIT = 64 * 1024 * 1024  # Bytes of one message.


class Gone(Exception):
    """The daemon closed the conversation, or never answered."""


def control_socket():
    home = os.environ.get("CODEX_HOME") or os.path.join(os.path.expanduser("~"), ".codex")
    return os.path.join(home, "app-server-control", "app-server-control.sock")


class AppServer:
    def __init__(self, path, seconds=5):
        self.buffer, self.parts, self.sent, self.waiting = b"", b"", 0, []
        self.socket = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.socket.settimeout(seconds)
        self.seconds = seconds
        try:
            self.socket.connect(path)
            self.identity = self.process()
            self.greet()
            self.about = self.call("initialize", clientInfo={"name": "yebisu-ask", "title": "yebisu", "version": "2"},
                                   capabilities={"experimentalApi": True})
            self.send({"method": "initialized"})
        except (OSError, ValueError, KeyError) as error:
            self.close()
            raise Gone("not reached") from error
        except Gone:
            self.close()
            raise

    def process(self):
        """What tells this daemon from a later one: its process and when it began. After a restart request 0 is
        another question. A random value where that cannot be learned, so every connection is a new daemon."""
        try:
            if sys.platform == "darwin":
                pid = struct.unpack("i", self.socket.getsockopt(0, 2, 4))[0]  # SOL_LOCAL, LOCAL_PEERPID
            else:
                pid = struct.unpack("3i", self.socket.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))[0]
            began = shown(pid, "lstart") if pid > 0 else None
        except (OSError, AttributeError, struct.error):
            began = None
        return f"{pid} {began[0]}" if began else os.urandom(16).hex()

    def greet(self):
        key = base64.b64encode(os.urandom(16)).decode()
        self.socket.sendall((f"GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                             f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n").encode())
        while b"\r\n\r\n" not in self.buffer:
            self.fill()
        head, self.buffer = self.buffer.split(b"\r\n\r\n", 1)
        if b" 101 " not in head.split(b"\r\n")[0]:
            raise Gone("no websocket")

    def fileno(self):
        return self.socket.fileno()

    def close(self):
        self.socket.close()

    def fill(self):
        piece = self.socket.recv(1 << 16)
        if not piece:
            raise Gone("closed")
        self.buffer += piece

    def frame(self, kind, body):
        mask, size = os.urandom(4), len(body)
        if size < 126:
            head = bytes([0x80 | kind, 0x80 | size])
        elif size < 1 << 16:
            head = bytes([0x80 | kind, 0xFE]) + struct.pack(">H", size)
        else:
            head = bytes([0x80 | kind, 0xFF]) + struct.pack(">Q", size)
        masked = bytes(byte ^ mask[n % 4] for n, byte in enumerate(body))
        try:
            self.socket.sendall(head + mask + masked)
        except OSError as error:
            raise Gone("closed") from error

    def send(self, message):
        self.frame(1, json.dumps(message, ensure_ascii=False).encode("utf-8"))

    def parsed(self):
        """The next message in the buffer, or None when it is not whole yet."""
        while True:
            if len(self.buffer) < 2:
                return None
            first, second = self.buffer[0], self.buffer[1]
            size, start = second & 0x7F, 2
            if size >= 126:
                start = 4 if size == 126 else 10
                if len(self.buffer) < start:
                    return None
                size = struct.unpack(">H" if start == 4 else ">Q", self.buffer[2:start])[0]
            if size > LIMIT or second & 0x80:
                raise Gone("not understood")
            if len(self.buffer) < start + size:
                return None
            body, self.buffer = self.buffer[start:start + size], self.buffer[start + size:]
            kind = first & 0x0F
            if kind == 8:
                raise Gone("closed")
            if kind == 9:
                self.frame(10, body)
            elif kind in (0, 1, 2):
                self.parts += body
                if first & 0x80:
                    whole, self.parts = self.parts, b""
                    return json.loads(whole)

    def message(self, seconds):
        """The next message, None when time runs out."""
        deadline = time.monotonic() + seconds
        while True:
            found = self.parsed()
            if found is not None:
                return found
            if not select.select([self.socket], [], [], max(0, deadline - time.monotonic()))[0]:
                return None
            try:
                self.fill()
            except OSError as error:
                raise Gone("closed") from error

    def messages(self):
        """Everything that has come so far. Does not wait."""
        found, self.waiting = self.waiting, []
        while True:
            one = self.message(0)
            if one is None:
                return found
            found.append(one)

    def call(self, method, **params):
        """The result of a call; Refusal is told by a `Gone` only when the daemon is gone, else by ValueError."""
        self.sent += 1
        self.send({"id": self.sent, "method": method, "params": params})
        deadline = time.monotonic() + self.seconds
        while True:
            one = self.message(max(0, deadline - time.monotonic()))
            if one is None:
                raise Gone("no answer")
            if one.get("id") == self.sent and "method" not in one:
                if "error" in one:
                    raise ValueError(str(one["error"].get("code")))
                return one["result"]
            self.waiting.append(one)
