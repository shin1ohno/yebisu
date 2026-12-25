"""List machines this computer knows: its SSH config, its tailnet, its Herdr.

Read only. It never runs ssh (a `Match exec` would run the user's commands) and
starts no server. Only the config lines that say where a machine is are sent;
what a ProxyCommand or a Match runs stays here."""
import glob
import json
import os
import re
import socket
import subprocess
import sys

BUDGET = 60000
MAX_FILE = 262144
MAX_FILES = 64
KEPT = {"host", "hostname", "user", "port", "proxyjump", "hostkeyalias", "include"}
# One word that may be an SSH target. A machine reached by a command is left out.
TARGET = re.compile(r"([!-+\--?A-~]{1,256}@)?([A-Za-z0-9._-]{1,253}|\[[0-9A-Fa-f:.]{2,45}\])(:[0-9]{1,5})?")
# Where ssh_config/syntax.rs ends a line; what is sent has only line feeds.
LINE_END = re.compile("[\n\r\u2028\u2029]")
home = os.path.expanduser("~")
folder = os.path.join(home, ".ssh")
report = {"config": None, "includes": [], "tailscale": None, "machines": [], "cut": False}


def fits():
    return len(json.dumps(report)) <= BUDGET


def words(text):
    """The words of a value and no comment, by the rules of ssh_config/syntax.rs
    (yebisu-parity), which reads them again; None when a quote stays open."""
    found, word, quote, at = [], None, None, 0
    while at < len(text):
        char, after = text[at], text[at + 1:at + 2]
        at += 1
        if char == "\\" and after and (after in "\\\"'" or (after == " " and quote is None)):
            word = (word or "") + after
            at += 1
        elif quote is not None and char == quote:
            quote = None
        elif quote is None and char in "\"'":
            quote, word = char, word or ""
        elif quote is None and char.isspace():
            if word is not None:
                found.append(word)
            word = None
        elif quote is None and char == "#" and word is None:
            break
        else:
            word = (word or "") + char
    if quote is not None:
        return None
    return found + ([] if word is None else [word])


def parts(line):
    """A line as (keyword, words); None for an empty line or a comment."""
    line = line.strip()
    if not line or line.startswith("#"):
        return None
    end = next((at for at, char in enumerate(line) if char.isspace() or char == "="), len(line))
    rest = line[end:].lstrip()
    return line[:end].lower(), words(rest[1:] if rest.startswith("=") else rest)


def keep(line):
    """The line as it is sent: its words only, or None to leave it here."""
    part = parts(line)
    if part is None or part[0] not in KEPT | {"proxycommand", "match"}:
        return None
    keyword, value = part
    if value is None:
        # Still a line with an open quote, which ends or refuses what it did.
        return keyword + ' "'
    shown = {"proxycommand": "none", "match": "all"}.get(keyword)
    if shown and [word.lower() for word in value] != [shown]:
        value = ["hidden"]
    quoted = (word.replace("\\", "\\\\").replace('"', '\\"') for word in value)
    return " ".join([keyword, *(f'"{word}"' for word in quoted)])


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
    lines = LINE_END.split(data.decode("utf-8", "replace").removeprefix("\ufeff"))
    return "\n".join(kept for kept in map(keep, lines) if kept)


def includes(text):
    for line in text.split("\n"):
        keyword, value = parts(line) or (None, None)
        if keyword == "include":
            yield from value or []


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
            # A config from Windows writes `config.d\*`; there `/` works as well.
            pattern = os.path.join(folder, os.path.expanduser(argument.replace("\\", "/")))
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
    # Windows has no user numbers.
    user = os.getuid() if hasattr(os, "getuid") else 0
    state = os.path.join(os.environ.get("XDG_STATE_HOME") or os.path.join(home, ".local/state"), "herdr-core")
    runtime = os.path.join(os.environ.get("XDG_RUNTIME_DIR") or f"/run/user/{user}", "herdr-core")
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
            # `target` is how ssh reaches it there; `host` is only what the
            # machine calls itself. One reached by a command (`via`) stays out:
            # its target is that command.
            if not isinstance(machine, dict) or machine.get("via") is not False:
                continue
            target = machine.get("target")
            if isinstance(target, str) and TARGET.fullmatch(target):
                report["machines"].append(target)
                if not fits():
                    report["machines"].pop()
                    report["cut"] = True
                    break
        return


config()
machines()
tailscale()
sys.stdout.write(json.dumps(report))
