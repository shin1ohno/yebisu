"""List machines this computer knows: its SSH config, its tailnet, its Herdr.

Read only. It never runs ssh (a `Match exec` would run the user's commands) and
starts no server. Only the config lines that say where a machine is are sent;
what a ProxyCommand or a Match runs stays here."""
import glob
import json
import os
import re
import shlex
import socket
import subprocess
import sys

BUDGET = 60000
MAX_FILE = 262144
MAX_FILES = 64
KEPT = {"host", "hostname", "user", "port", "proxyjump", "hostkeyalias", "include"}
# What an SSH target may look like. A machine reached by a command is left out.
TARGET = re.compile(r"([\w.-]{1,64}@)?([A-Za-z0-9.-]{1,253}|\[[0-9A-Fa-f:.]{2,45}\])(:[0-9]{1,5})?")
home = os.path.expanduser("~")
folder = os.path.join(home, ".ssh")
report = {"config": None, "includes": [], "tailscale": None, "machines": [], "cut": False}


def fits():
    return len(json.dumps(report)) <= BUDGET


def uncommented(line):
    """`line` up to a comment, as ssh reads it; None when a quote stays open."""
    quote, before, skip = None, " ", False
    for at, char in enumerate(line):
        if skip:
            skip = False
        elif char == "\\" and line[at + 1:at + 2] in ("\\", '"', "'"):
            skip = True
        elif quote:
            quote = None if char == quote else quote
        elif char in "\"'":
            quote = char
        elif char == "#" and before in " \t=":
            return line[:at]
        before = char
    return None if quote else line


def keep(line):
    line = uncommented(line.strip())
    if line is None:
        return None
    words = line.strip().replace("=", " ", 1).split(None, 1)
    if not words or words[0].startswith("#"):
        return None
    keyword, value = words[0].lower(), words[1] if len(words) > 1 else ""
    if keyword in KEPT:
        return line.strip()
    if keyword == "proxycommand":
        return "ProxyCommand " + ("none" if value.strip().lower() == "none" else "hidden")
    if keyword == "match":
        return "Match " + ("all" if value.strip().lower() == "all" else "hidden")
    return None


def read(path):
    if not os.path.isfile(path):
        return None
    try:
        with open(path, "rb") as stream:
            data = stream.read(MAX_FILE + 1)
    except OSError:
        return None
    if len(data) > MAX_FILE:
        return None
    lines = data.decode("utf-8", "replace").splitlines()
    return "\n".join(kept for kept in map(keep, lines) if kept)


def includes(text):
    for line in text.splitlines():
        words = line.replace("=", " ", 1).split(None, 1)
        if len(words) == 2 and words[0].lower() == "include":
            try:
                yield from shlex.split(words[1], comments=True)
            except ValueError:
                pass


def config():
    text = read(os.path.join(folder, "config"))
    if text is None:
        return
    report["config"] = text
    if not fits():
        report["config"], report["cut"] = None, True
        return
    waiting, seen, files = [text], set(), 0
    while waiting:
        for argument in includes(waiting.pop(0)):
            if argument in seen or files >= MAX_FILES:
                continue
            seen.add(argument)
            pattern = os.path.join(folder, os.path.expanduser(argument))
            texts = [read(path) for path in sorted(glob.glob(pattern))[:MAX_FILES]]
            texts = [text for text in texts if text is not None]
            files += len(texts)
            if not texts:
                continue
            report["includes"].append([argument, texts])
            if fits():
                waiting.extend(texts)
            else:
                report["includes"].pop()
                report["cut"] = True


def tailscale():
    places = [os.path.join(part, "tailscale") for part in os.environ.get("PATH", "").split(":") if part]
    places += ["/opt/homebrew/bin/tailscale", "/usr/local/bin/tailscale", "/usr/bin/tailscale",
               "/Applications/Tailscale.app/Contents/MacOS/Tailscale"]
    program = next((place for place in places if os.access(place, os.X_OK) and os.path.isfile(place)), None)
    if program is None:
        return
    try:
        done = subprocess.run([program, "status", "--json"], stdin=subprocess.DEVNULL,
                              stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=4)
        status = json.loads(done.stdout)
        peers = status.get("Peer") or {}
        report["tailscale"] = {"BackendState": status.get("BackendState"), "Peer": {}}
        fields = ("DNSName", "HostName", "OS", "Online", "TailscaleIPs", "ShareeNode", "Expired")
        # The computers that answer now come first, in case not all fit.
        order = sorted(peers.values(), key=lambda peer: not peer.get("Online"))
        for number, peer in enumerate(order):
            report["tailscale"]["Peer"][str(number)] = {k: peer[k] for k in fields if k in peer}
            if not fits():
                del report["tailscale"]["Peer"][str(number)]
                report["cut"] = True
                break
    except (OSError, ValueError, AttributeError, TypeError, subprocess.SubprocessError):
        report["tailscale"] = None


def machines():
    """The list of the running `default` herdr-core, if it has one."""
    state = os.path.join(os.environ.get("XDG_STATE_HOME") or os.path.join(home, ".local/state"), "herdr-core")
    runtime = os.path.join(os.environ.get("XDG_RUNTIME_DIR") or f"/run/user/{os.getuid()}", "herdr-core")
    places = [os.path.join(runtime, "default.sock"), os.path.join(state, "default", "default.sock")]
    for place in places:
        try:
            with socket.socket(socket.AF_UNIX) as connection:
                connection.settimeout(1)
                connection.connect(place)
                with connection.makefile("rb") as replies:
                    for number, method in enumerate(("hello", "machine.list"), 1):
                        request = {"jsonrpc": "2.0", "id": number, "method": method, "params": {}}
                        connection.sendall(json.dumps(request).encode("ascii") + b"\n")
                        result = json.loads(replies.readline(MAX_FILE)).get("result")
        except (OSError, ValueError, AttributeError):
            continue
        listed = result.get("machines") if isinstance(result, dict) else result
        for machine in listed if isinstance(listed, list) else []:
            host = machine.get("host") if isinstance(machine, dict) else None
            if isinstance(host, str) and TARGET.fullmatch(host):
                report["machines"].append(host)
                if not fits():
                    report["machines"].pop()
                    report["cut"] = True
                    break
        return


config()
machines()
tailscale()
sys.stdout.write(json.dumps(report))
