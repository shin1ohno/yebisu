"""A stand-in for herdr-core on a Unix socket: its documents and events, nothing else.

Behaves as herdr-core 0.1.13 was seen to: a set needs the current version, null
keeps it, and a subscribed conversation answers nothing more.
"""

import json
import socketserver
import threading
import time


class FakeCore:
    def __init__(self, path, identity="core-a"):
        self.path, self.identity = path, identity
        self.documents, self.listeners, self.lock = {}, [], threading.RLock()
        self.lose_reply_to = None  # A state whose next write is done but not answered.
        self.stop_at_loss = False  # Whether the core is gone together with that reply.
        self.refuse = None  # The kind of error that every write gets.
        self.late = None  # (method, seconds): its next call is done at once and answered late.
        self.server = None

    def start(self):
        self.path.parent.mkdir(parents=True, exist_ok=True)
        self.path.unlink(missing_ok=True)
        core = self

        class Handler(socketserver.StreamRequestHandler):
            def handle(self):
                with core.lock:
                    core.open.append(self.connection)
                try:
                    core.converse(self)
                except (OSError, ValueError):
                    pass

        class Server(socketserver.ThreadingUnixStreamServer):
            daemon_threads, block_on_close = True, False

        self.open, self.listeners = [], []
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
        with self.lock:
            for connection in self.open:
                try:
                    connection.shutdown(2)
                except OSError:
                    pass

    def converse(self, handler):
        def say(**message):
            handler.wfile.write(json.dumps(dict(message, jsonrpc="2.0")).encode() + b"\n")
            handler.wfile.flush()

        for line in handler.rfile:
            asked = json.loads(line)
            method, params = asked["method"], asked["params"]
            if method == "events.subscribe":
                with self.lock:
                    self.listeners.append(handler.wfile)
                say(id=asked["id"], result={"terminals": []})
                handler.rfile.read()
                return
            if method == "hello":
                say(id=asked["id"], result={"core": {"id": self.identity, "name": "fake"}})
            elif method == "doc.get":
                value, version = self.get(params["name"])
                self.dawdle(method)
                say(id=asked["id"], result={"value": value, "version": version})
            elif method == "doc.set" and self.refuse:
                say(id=asked["id"], error={"code": -32000, "message": "refused", "data": {"kind": self.refuse}})
            elif method == "doc.set":
                version = self.set(params["name"], params["value"], params["version"])
                if version and isinstance(params["value"], dict) and params["value"].get("state") == self.lose_reply_to:
                    self.lose_reply_to = None
                    if self.stop_at_loss:
                        threading.Thread(target=self.stop, daemon=True).start()
                    return
                self.dawdle(method)
                conflict = {"error": {"code": -32000, "message": "conflict", "data": {"kind": "conflict"}}}
                say(id=asked["id"], **({"result": {"version": version}} if version else conflict))

    def dawdle(self, method):
        if self.late and self.late[0] == method:
            seconds, self.late = self.late[1], None
            time.sleep(seconds)

    def get(self, name):
        with self.lock:
            return self.documents.get(name, (None, 0))

    def set(self, name, value, version):
        """The new version, or None on a conflict."""
        with self.lock:
            if self.get(name)[1] != version:
                return None
            self.documents[name] = (value, version + 1)
            event = {"jsonrpc": "2.0", "method": "event", "params": {"type": "doc", "data": {"name": name, "version": version + 1}}}
            for listener in list(self.listeners):
                try:
                    listener.write(json.dumps(event).encode() + b"\n")
                    listener.flush()
                except (OSError, ValueError):
                    self.listeners.remove(listener)
            return version + 1
