"""Type Esc into one live terminal of a POSIX herdr-core session.

Arguments: session, core id, terminal address. Never starts a server: it talks to the
session's socket directly. The terminal is attached at the size it already has, so nothing
on the computer is resized, and left again. Exit status: 0 the core took the key; 3 another
core than the one seen, or none; 4 the terminal is not live; 5 the core could not be asked;
6 no usable Python; 7 the key left and
nothing confirmed it."""
import json
import os
import re
import socket
import struct
import sys
import time

session, want_id, address = sys.argv[1:4]
env = os.environ
home = env["HOME"]
state = os.path.join(env.get("XDG_STATE_HOME") or os.path.join(home, ".local/state"), "herdr-core")
config = os.path.join(env.get("XDG_CONFIG_HOME") or os.path.join(home, ".config"), "herdr-core/config.toml")
runtime = env.get("XDG_RUNTIME_DIR") or f"/run/user/{os.getuid()}"
runtime = os.path.join(runtime, "herdr-core") if os.path.isdir(runtime) else None
selected = (env.get("HC_SESSION") or "default").strip() or "default"
endpoint = env.get("HC_SOCKET")
if not endpoint and os.path.isfile(config):
    try:
        import tomllib

        with open(config, "rb") as stream:
            endpoint = tomllib.load(stream).get("socket")
    except (ImportError, ValueError, OSError):
        pass
# As discover.py: an override is the selected session's socket only.
if not endpoint or session != selected:
    endpoint = os.path.join(runtime, session + ".sock") if runtime else os.path.join(state, session, session + ".sock")

DATA, CLOSE = 0, 2
HEADER = struct.Struct("<IBI")
# The seconds without output that end a terminal's first paint.
PAUSE = 0.15
deadline = time.monotonic() + 3.0


def leave(status, said):
    print(said)
    sys.exit(status)


def frames(connection, rest):
    """Whole frames as they arrive: [channel u32 LE][kind u8][length u32 LE][payload]."""
    buffer = bytearray(rest)
    while True:
        while len(buffer) >= HEADER.size:
            channel, kind, length = HEADER.unpack_from(buffer)
            if length > 16 << 20:
                raise ValueError("frame over the limit")
            if len(buffer) < HEADER.size + length:
                break
            payload = bytes(buffer[HEADER.size : HEADER.size + length])
            del buffer[: HEADER.size + length]
            yield channel, kind, payload
        if time.monotonic() > deadline:
            raise TimeoutError
        try:
            read = connection.recv(65536)
        except socket.timeout:
            yield None
            continue
        if not read:
            raise ConnectionError("closed")
        buffer += read


def send(channel, kind, payload):
    connection.sendall(HEADER.pack(channel, kind, len(payload)) + payload)


painted = bytearray()


def call(number, method, params):
    request = dict(jsonrpc="2.0", id=number, method=method, params=params)
    send(0, DATA, json.dumps(request).encode("ascii"))
    for frame in arriving:
        if frame is None:
            continue
        channel, kind, payload = frame
        if channel == 0 and kind == DATA:
            reply = json.loads(payload)
            if reply.get("id") == number:
                if "result" not in reply:
                    # After the key a refusal is an answer: the program may have ended on Esc.
                    leave(0 if typed else 4 if number == 1 else 5, "refused")
                return reply["result"]
        elif kind == DATA:
            painted.extend(payload)


def escape_key(output):
    """Esc for the key mode the program's own output leaves (kitty keyboard protocol)."""
    levels = [0]
    for mode in re.finditer(rb"\x1b\[([>=<])(\d{0,4})(?:;(\d))?u", output):
        number = int(mode[2] or 0)
        if mode[1] == b">":
            levels.append(number)
            del levels[:-32]
        elif mode[1] == b"<":
            del levels[max(1, len(levels) - max(1, number)) :]
        else:
            how = int(mode[3] or 1)
            levels[-1] = levels[-1] | number if how == 2 else levels[-1] & ~number if how == 3 else number
    # 1: ambiguous keys are escape codes; 8: all keys are.
    return b"\x1b[27u" if levels[-1] & 9 else b"\x1b"


typed = False
try:
    connection = socket.socket(socket.AF_UNIX)
    connection.settimeout(0.05)
    try:
        connection.connect(endpoint)
    except (FileNotFoundError, ConnectionRefusedError):
        leave(3, "absent")
    hello = dict(jsonrpc="2.0", id=0, method="hello", params=dict(framed=True, generation=1))
    connection.sendall(json.dumps(hello).encode("ascii") + b"\n")
    line = bytearray()
    while b"\n" not in line:
        if time.monotonic() > deadline or len(line) > 1 << 20:
            raise TimeoutError
        try:
            read = connection.recv(65536)
        except socket.timeout:
            continue
        if not read:
            raise ConnectionError("closed")
        line += read
    line, _, rest = bytes(line).partition(b"\n")
    hello = json.loads(line)["result"]
    if hello["core"]["id"] != want_id:
        leave(3, "another core")
    if hello.get("framed") is not True:
        leave(5, "unframed")
    arriving = frames(connection, rest)
    seen = call(1, "terminal.get", dict(terminal=address))
    if seen.get("state") != "live":
        leave(4, "not live")
    attached = call(2, "terminal.attach", dict(terminal=address, cols=seen["cols"], rows=seen["rows"]))
    channel = attached["channel"]
    # The paint may come in pieces: it is over after a pause, and a busy computer makes some.
    heard = time.monotonic()
    paint_by = heard + 0.5
    while time.monotonic() < paint_by:
        frame = next(arriving)
        if frame is None:
            if painted and time.monotonic() - heard > PAUSE:
                break
        elif frame[0] == channel and frame[1] == DATA:
            painted.extend(frame[2])
            heard = time.monotonic()
    typed = True
    send(channel, DATA, escape_key(bytes(painted)))
    # Answered after the key, so leaving cannot overtake it.
    call(3, "terminal.get", dict(terminal=address))
    send(channel, CLOSE, b"")
except (OSError, ValueError, KeyError, TypeError, AttributeError, StopIteration) as error:
    leave(7 if typed else 5, type(error).__name__)
