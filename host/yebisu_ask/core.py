"""herdr-core on its own socket, and starting the `default` core the one time that is allowed.

The socket speaks what `hc connect` relays. Using it directly means that a
connection can never start a core, not even one that was stopped a moment ago.
"""

import json
import os
import re
import select
import shutil
import socket
import subprocess
import time

from .files import CoreError

PATHS = "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"


def default_socket():
    """Where the `default` session listens, by the rules yebisu uses to find it (discover.py)."""
    home = os.path.expanduser("~")
    try:
        with open(os.path.join(home, ".config", "herdr-core", "config.toml"), encoding="utf-8") as source:
            top = re.split(r"(?m)^\s*\[", source.read())[0]
        given = re.search(r"""(?m)^\s*socket\s*=\s*(["'])(.+?)\1\s*(?:#.*)?$""", top)
        if given:
            return given.group(2)
    except (OSError, UnicodeDecodeError):
        pass
    runtime = runtime_dir()
    if runtime:
        return os.path.join(runtime, "herdr-core", "default.sock")
    return os.path.join(home, ".local", "state", "herdr-core", "default", "default.sock")


def runtime_dir():
    """The runtime folder of the core that runs this terminal, else this user's own."""
    beside = os.path.dirname(os.environ.get("HC_TERMINAL_SOCKET") or "")
    if os.path.basename(beside) == "herdr-core" and os.path.isdir(os.path.dirname(beside)):
        found = os.path.dirname(beside)
        return None if found == os.path.join(os.path.expanduser("~"), ".local", "state") else found
    given = os.environ.get("XDG_RUNTIME_DIR") or f"/run/user/{os.getuid()}"
    return given if os.path.isdir(given) else None


def start_default(seconds):
    """Start the `default` core. Its later terminals inherit this environment, so it holds nothing of the agent's."""
    home = os.path.expanduser("~")
    env = {"HOME": home, "PATH": PATHS}
    env.update({name: os.environ[name] for name in ("USER", "SHELL", "LANG") if os.environ.get(name)})
    if runtime_dir():
        env["XDG_RUNTIME_DIR"] = runtime_dir()
    folders = os.environ.get("PATH", "").split(os.pathsep) + [
        os.path.join(home, ".local", "bin"), os.path.join(home, ".cargo", "bin"), "/opt/homebrew/bin", "/usr/local/bin"]
    found = next((p for name in ("hc", "herdr-core") for p in [shutil.which(name, path=os.pathsep.join(folders))] if p), None)
    if found is None:
        raise CoreError("no hc")
    try:
        subprocess.run([found, "connect", "--session", "default"], env=env, cwd=home, stdin=subprocess.DEVNULL,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True, timeout=seconds)
    except (OSError, subprocess.SubprocessError) as error:
        raise CoreError("not started") from error


class Core:
    """One conversation, JSON-RPC lines. A subscribed one answers nothing more."""

    def __init__(self, path=None, seconds=2):
        self.sent, self.buffer, self.seconds = 0, b"", seconds
        self.socket = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.socket.settimeout(seconds)
        try:
            self.socket.connect(path or default_socket())
            core = self.call("hello")["core"]
            self.id, self.host = str(core["id"]), str(core["name"])
        except (OSError, KeyError, TypeError, ValueError) as error:
            self.close()
            raise CoreError("unreachable") from error
        except CoreError:
            self.close()
            raise

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()

    def fileno(self):
        return self.socket.fileno()

    def close(self):
        self.socket.close()

    def line(self, seconds):
        """The next whole line, None when time runs out; an error once the core is gone."""
        deadline = time.monotonic() + seconds
        while b"\n" not in self.buffer:
            if not select.select([self.socket], [], [], max(0, deadline - time.monotonic()))[0]:
                return None
            try:
                piece = self.socket.recv(1 << 16)
            except OSError as error:
                raise CoreError("closed") from error
            if not piece:
                raise CoreError("closed")
            self.buffer += piece
        line, self.buffer = self.buffer.split(b"\n", 1)
        return line

    def calls(self, requests):
        """Send all at once; the results in order, a CoreError in place of a refused one."""
        first, results = self.sent + 1, {}
        lines = []
        for method, params in requests:
            self.sent += 1
            body = {"jsonrpc": "2.0", "id": self.sent, "method": method, "params": params}
            lines.append(json.dumps(body, ensure_ascii=False).encode("utf-8") + b"\n")
        try:
            self.socket.sendall(b"".join(lines))
        except OSError as error:
            raise CoreError("closed") from error
        while len(results) < len(requests):
            line = self.line(self.seconds)
            if line is None:
                raise CoreError("timeout")
            if not line.strip():
                continue
            reply = json.loads(line)
            if reply.get("id") is not None:
                error = reply.get("error")
                results[reply["id"]] = CoreError((error.get("data") or {}).get("kind", "refused")) if error else reply["result"]
        return [results[n] for n in range(first, self.sent + 1)]

    def call(self, method, **params):
        result = self.calls([(method, params)])[0]
        if isinstance(result, CoreError):
            raise result
        return result

    def get(self, name):
        result = self.call("doc.get", name=name)
        return result["value"], result["version"]

    def set(self, name, value, version):
        """Write over exactly this version. CoreError('conflict') when the document has moved on."""
        return self.call("doc.set", name=name, value=value, version=version)["version"]


def default_core(start=False):
    """A conversation with the `default` core. Starts it only when told to and nothing listens."""
    try:
        return Core()
    except CoreError:
        if not start:
            raise
    start_default(2)
    deadline = time.monotonic() + 1
    while True:
        try:
            return Core()
        except CoreError:
            if time.monotonic() > deadline:
                raise
            time.sleep(0.02)
