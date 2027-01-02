"""A stand-in for Codex's app-server daemon: a WebSocket server on a Unix socket, driven by the test."""

import base64
import hashlib
import json
import socketserver
import struct
import threading


class FakeDaemon:
    def __init__(self, path, cwd):
        self.path, self.cwd = path, cwd
        self.received, self.calls, self.open, self.lock = [], [], [], threading.RLock()
        self.pending = {}  # Request id -> (item or None, request): what waits, sent to whoever joins.
        self.refuse_steer, self.joined = False, []
        self.old = False  # As before 0.180: whoever joins is not told of items that began earlier.
        self.last_item = {"type": "agentMessage", "text": "Before I ask."}
        self.server = None

    def start(self):
        self.path.parent.mkdir(parents=True, exist_ok=True)
        self.path.unlink(missing_ok=True)
        daemon = self

        class Handler(socketserver.StreamRequestHandler):
            def handle(self):
                try:
                    daemon.converse(self)
                except (OSError, ValueError, struct.error):
                    pass

        class Server(socketserver.ThreadingUnixStreamServer):
            daemon_threads, block_on_close = True, False

        self.server = Server(str(self.path), Handler)
        threading.Thread(target=self.server.serve_forever, kwargs={"poll_interval": 0.02}, daemon=True).start()
        return self

    def stop(self):
        if self.server is None:
            return
        self.server.shutdown()
        self.server.server_close()
        self.server = None
        self.path.unlink(missing_ok=True)
        self.drop()

    def drop(self):
        """Break every connection and go on listening."""
        with self.lock:
            for handler in self.open:
                try:
                    handler.connection.shutdown(2)
                except OSError:
                    pass
            self.open, self.joined = [], []

    def converse(self, handler):
        key = b""
        while True:
            line = handler.rfile.readline().strip()
            if line.lower().startswith(b"sec-websocket-key:"):
                key = line.split(b":", 1)[1].strip()
            if not line:
                break
        accept = base64.b64encode(hashlib.sha1(key + b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11").digest())
        handler.wfile.write(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                            b"Sec-WebSocket-Accept: " + accept + b"\r\n\r\n")
        while True:
            first, second = handler.rfile.read(2)
            size = second & 0x7F
            size = struct.unpack(">H", handler.rfile.read(2))[0] if size == 126 else size
            size = struct.unpack(">Q", handler.rfile.read(8))[0] if size == 127 else size
            mask = handler.rfile.read(4)
            body = bytes(b ^ mask[n % 4] for n, b in enumerate(handler.rfile.read(size)))
            if first & 0x0F == 1:
                self.take(handler, json.loads(body))

    def frame(self, handler, message, pieces=1):
        body = json.dumps(message).encode()
        cut = max(1, len(body) // pieces)
        parts = [body[n:n + cut] for n in range(0, len(body), cut)]
        with self.lock:
            handler.wfile.write(b"\x89\x02hi")  # A ping between messages must do no harm.
            for n, part in enumerate(parts):
                head = bytes([(0x80 if n == len(parts) - 1 else 0) | (1 if n == 0 else 0)])
                size = bytes([len(part)]) if len(part) < 126 else b"\x7e" + struct.pack(">H", len(part)) if len(part) < 65536 else (
                    b"\x7f" + struct.pack(">Q", len(part)))
                handler.wfile.write(head + size + part)
            handler.wfile.flush()

    def take(self, handler, message):
        method, given = message.get("method"), message.get("params") or {}
        if method is None:
            self.received.append(message)
            return
        self.calls.append((method, given))
        if "id" not in message:
            return
        status = {"type": "active", "activeFlags": ["waitingOnApproval"]} if self.pending else {"type": "idle"}
        thread = {"id": "th", "cwd": self.cwd, "name": "work", "cliVersion": "0.180.0", "status": status}
        reply = {"result": {}}
        if method == "thread/loaded/list":
            reply = {"result": {"data": ["th"]}}
        elif method in ("thread/read", "thread/resume"):
            reply = {"result": {"thread": thread}}
            if given.get("initialTurnsPage"):
                items = [{"type": "userMessage", "id": "u"}, *(item for item, _ in self.pending.values() if item)]
                reply["result"]["initialTurnsPage"] = {"data": [{"id": "tu", "items": items}]}
        elif method == "thread/items/list":
            reply = {"result": {"data": [{"turnId": "tu", "item": self.last_item}]}}
        elif method == "turn/steer" and self.refuse_steer:
            reply = {"error": {"code": -32600, "message": "no active turn"}}
        self.frame(handler, dict(reply, id=message["id"]))
        if method == "thread/resume":
            with self.lock:
                if handler not in self.joined:
                    self.joined.append(handler)
            for item, request in list(self.pending.values()):
                self.show(handler, None if self.old else item, request)
        elif method == "thread/unsubscribe":
            self.joined.remove(handler)
        elif method == "thread/loaded/list":
            with self.lock:
                self.open.append(handler)

    def show(self, handler, item, request):
        if item:
            self.frame(handler, {"method": "item/started", "params": {"threadId": "th", "item": item}})
        self.frame(handler, request, pieces=3)

    def tell(self, method, **params):
        for handler in list(dict.fromkeys(self.open)):
            self.frame(handler, {"method": method, "params": params})

    def ask(self, identity, method, item=None, **params):
        """A request begins to wait."""
        params = dict({"threadId": "th", "turnId": "tu", "itemId": (item or {}).get("id", f"i{identity}"), "startedAtMs": 5}, **params)
        self.pending[identity] = (item, {"id": identity, "method": method, "params": params})
        for handler in list(self.joined):
            self.show(handler, *self.pending[identity])
        self.tell("thread/status/changed", threadId="th", status={"type": "active", "activeFlags": ["waitingOnApproval"]})

    def resolve(self, identity):
        self.pending.pop(identity, None)
        self.tell("serverRequest/resolved", threadId="th", requestId=identity)
