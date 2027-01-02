"""A second client of Codex's app-server daemon: it joins the running thread and keeps what the server sends."""

import base64
import json
import os
import queue
import socket
import struct
import threading
import time

SOCKET = "/home/dev/.codex/app-server-control/app-server-control.sock"


class Client:
    """JSON messages over a WebSocket over a Unix socket. Reading happens on its own thread."""

    def __init__(self, path=SOCKET):
        self.link = socket.socket(socket.AF_UNIX)
        self.link.settimeout(5)
        self.link.connect(path)
        key = base64.b64encode(os.urandom(16)).decode()
        self.link.sendall(
            (
                f"GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\n"
                "Sec-WebSocket-Version: 13\r\n\r\n"
            ).encode()
        )
        head = b""
        while b"\r\n\r\n" not in head:
            part = self.link.recv(4096)
            if not part:
                raise EOFError("closed during the handshake")
            head += part
        self.link.settimeout(None)
        self.buffer = head.split(b"\r\n\r\n", 1)[1]
        self.inbox, self.replies, self.count, self.open = queue.Queue(), {}, 0, True
        threading.Thread(target=self._read, daemon=True).start()
        self.info = self.call(
            "initialize",
            {
                "clientInfo": {"name": "recorder", "title": None, "version": "1"},
                "capabilities": {"experimentalApi": True},
            },
        )
        self.send({"method": "initialized"})

    def _take(self, size):
        while len(self.buffer) < size:
            part = self.link.recv(65536)
            if not part:
                raise EOFError
            self.buffer += part
        out, self.buffer = self.buffer[:size], self.buffer[size:]
        return out

    def _read(self):
        whole = b""
        try:
            while True:
                first, second = self._take(2)
                size = second & 127
                if size == 126:
                    size = struct.unpack(">H", self._take(2))[0]
                elif size == 127:
                    size = struct.unpack(">Q", self._take(8))[0]
                body, code = self._take(size), first & 15
                if code == 9:
                    self._frame(10, body)
                elif code == 8:
                    break
                else:
                    whole += body
                    if first & 128:
                        message, whole = json.loads(whole), b""
                        if "id" in message and "method" not in message:
                            self.replies[message["id"]] = message
                        else:
                            self.inbox.put((time.time(), message))
        except (EOFError, OSError, ValueError):
            pass
        self.open = False

    def _frame(self, code, body):
        mask, size = os.urandom(4), len(body)
        head = bytes([128 | code]) + (
            bytes([128 | size])
            if size < 126
            else bytes([254]) + struct.pack(">H", size)
            if size < 65536
            else bytes([255]) + struct.pack(">Q", size)
        )
        self.link.sendall(head + mask + bytes(c ^ mask[i % 4] for i, c in enumerate(body)))

    def send(self, message):
        self._frame(1, json.dumps(message).encode())

    def call(self, method, params, limit=5):
        self.count += 1
        ident = self.count
        self.send({"id": ident, "method": method, "params": params})
        end = time.time() + limit
        while time.time() < end and self.open:
            if ident in self.replies:
                return self.replies.pop(ident)
            time.sleep(0.01)
        return {"error": {"message": f"no reply to {method}"}}


class Follower:
    """Joins the user's thread as soon as there is one, then collects requests and their ends."""

    def __init__(self):
        self.client, self.thread, self.requests, self.ends, self.problem, self.methods = None, None, [], [], None, {}
        self.items = {}
        self.retry_at = 0

    def poll(self):
        if self.thread is None and time.time() > self.retry_at:
            self.retry_at = time.time() + 0.15
            self._join()
        while self.client and not self.client.inbox.empty():
            at, message = self.client.inbox.get()
            method = message.get("method", "?")
            self.methods[method] = self.methods.get(method, 0) + 1
            item = message.get("params", {}).get("item") or {}
            if method == "item/started" and item.get("id"):
                self.items[item["id"]] = item  # a file change is described here, not in its request
            if "id" in message:
                self.requests.append(
                    {
                        "t": at,
                        "message": message,
                        "resolved": None,
                        "item": self.items.get(message["params"].get("itemId")),
                    }
                )
            elif method == "serverRequest/resolved":
                for request in self.requests:
                    if request["message"]["id"] == message["params"].get("requestId"):
                        request["resolved"] = at
                self.ends.append({"t": at, "message": message})

    def _join(self):
        try:
            self.client = self.client or Client()
            for name in self.client.call("thread/loaded/list", {}).get("result", {}).get("data", []):
                thread = self.client.call("thread/read", {"threadId": name}).get("result", {}).get("thread", {})
                if thread.get("threadSource") == "user" or thread.get("source") == "cli":
                    joined = self.client.call("thread/resume", {"threadId": name, "excludeTurns": True})
                    if "result" in joined:
                        self.thread = name
                    else:
                        self.problem = joined.get("error")
                    return
        except (OSError, EOFError) as error:
            self.client, self.problem = None, str(error)

    def answer(self, request, result):
        request["answer"] = {"t": time.time(), "result": result, "late": request["resolved"] is not None}
        self.client.send({"id": request["message"]["id"], "result": result})
