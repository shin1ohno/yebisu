"""Herdr 2 as a program on another machine would speak it: herdr-core's protocol, generation 1.

One JSON line each way (`hello`), then frames `[channel u32 LE][kind u8][length u32 LE][payload]`. Channel 0 carries
JSON-RPC, the others one terminal's bytes or a subscription's events (herdr-gpui crates/sheprd-core-client). The
yebisu repository's own in-process peer for tests, core_mock.rs, answers the same methods.
"""
import json
import struct

DATA, CREDIT, CLOSE, RESIZE, FOCUS, FACTS = range(6)
HEADER = struct.Struct("<IBI")
MAX_PAYLOAD = 16 << 20
METHODS = ["doc.get", "doc.set", "events.subscribe", "hello", "server.status", "terminal.attach", "terminal.get",
           "terminal.kill", "terminal.list", "terminal.run"]


class WireError(Exception):
    """The other side sent something that is not the protocol."""


def frame(channel, kind, payload):
    return HEADER.pack(channel, kind, len(payload)) + payload


class Decoder:
    """Whole frames out of a byte stream."""

    def __init__(self):
        self.pending = b""

    def push(self, data):
        self.pending += data
        while len(self.pending) >= HEADER.size:
            channel, kind, length = HEADER.unpack_from(self.pending)
            if kind > FACTS or length > MAX_PAYLOAD:
                raise WireError(f"bad frame header: kind {kind}, {length} bytes")
            end = HEADER.size + length
            if len(self.pending) < end:
                return
            payload, self.pending = self.pending[HEADER.size:end], self.pending[end:]
            yield channel, kind, payload


def hello(request, core_id, name):
    """The answer to the first line."""
    result = {"generation": 1, "version": "0.1.20", "framed": True, "features": [],
              "core": {"id": core_id, "name": name}, "methods": METHODS}
    return json.dumps({"jsonrpc": "2.0", "id": request.get("id"), "result": result}).encode() + b"\n"


def reply(request, result=None, error=None):
    body = {"jsonrpc": "2.0", "id": request.get("id")}
    body.update({"error": error} if error else {"result": result})
    return frame(0, DATA, json.dumps(body).encode())


def refusal(kind, message):
    return {"code": -32000, "message": message, "data": {"kind": kind}}


def event(kind, sequence, data, terminal=None):
    """One line on a subscription's channel."""
    params = {"seq": sequence, "type": kind, "data": data}
    if terminal:
        params["terminal"] = terminal
    return json.dumps({"jsonrpc": "2.0", "method": "event", "params": params}).encode() + b"\n"
