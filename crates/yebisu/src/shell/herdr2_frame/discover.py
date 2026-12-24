"""Read terminal.list on existing POSIX herdr-core sockets (never starts one)."""
import json
import os
import socket
import sys

env = os.environ
home = env["HOME"]
state = os.path.join(env.get("XDG_STATE_HOME") or os.path.join(home, ".local/state"), "herdr-core")
config = os.path.join(env.get("XDG_CONFIG_HOME") or os.path.join(home, ".config"), "herdr-core/config.toml")
runtime = env.get("XDG_RUNTIME_DIR") or f"/run/user/{os.getuid()}"
runtime = os.path.join(runtime, "herdr-core") if os.path.isdir(runtime) else None
selected = (env.get("HC_SESSION") or "default").strip() or "default"
override = env.get("HC_SOCKET")
if not override and os.path.isfile(config):
    try:
        import tomllib

        with open(config, "rb") as stream:
            override = tomllib.load(stream).get("socket")
    except (ImportError, ValueError, OSError):
        pass

def rpc(connection, replies, method, params):
    request = dict(jsonrpc="2.0", id=1, method=method, params=params)
    connection.sendall(json.dumps(request).encode("ascii") + b"\n")
    response = json.loads(replies.readline(262144))
    if response["id"] != request["id"]:
        raise ValueError("mismatched reply")
    return response["result"]


def command(argv):
    """What yebisu reads of a command line (`core/running.rs`): the program,
    and for one that runs another (a shell, an interpreter, `agent`) its
    first arguments, each cut to the end that names it."""
    if not isinstance(argv, list) or not argv:
        return []
    name = str(argv[0]).rsplit("/", 1)[-1].lstrip("-")
    runs = name.endswith("sh") or name.startswith("python") or name in ("agent", "bun", "deno", "node", "nodejs", "nu")
    cut = lambda arg: arg[-120:] if arg.startswith("/") else arg[:120]
    return [str(argv[0])] + [cut(str(arg)) for arg in argv[1 : 6 if runs else 1]]


def list_terminals(endpoint):
    """[core id, terminals, pid]; None when no server is there (no socket, or
    nothing listens); "unknown" when one may be there but did not answer."""
    try:
        with socket.socket(socket.AF_UNIX) as connection:
            connection.settimeout(0.6)
            try:
                connection.connect(endpoint)
            except (FileNotFoundError, ConnectionRefusedError):
                return None
            with connection.makefile("rb") as replies:
                core_id = rpc(connection, replies, "hello", {})["core"]["id"]
                terminals = rpc(connection, replies, "terminal.list", {"all": False})["terminals"]
                pid = rpc(connection, replies, "server.status", {}).get("pid")
        rows = []
        for terminal in terminals:
            row = {k: terminal[k] for k in ("address", "state", "name", "title", "status", "pid", "parent") if k in terminal}
            row["argv"] = command(terminal.get("argv"))
            # Another Herdr client pinned or named it (herdr-app docs/labels.md).
            labels = terminal.get("labels")
            labels = labels if isinstance(labels, dict) else {}
            kept = {k: labels[k] for k in ("badge.count", "badge.tone")
                    if isinstance(labels.get(k), str) and len(labels[k]) <= 16}
            for mark in ("herdr.pinned", "herdr.mute"):
                if isinstance(labels.get(mark), str) and labels[mark]:
                    kept[mark] = "1"
            if isinstance(labels.get("herdr.name"), str):
                kept["herdr.name"] = labels["herdr.name"][:160]
            if kept:
                row["labels"] = kept
            # What runs in it now (Close Space asks for a program, #249).
            foreground = terminal.get("foreground")
            if isinstance(foreground, dict) and "pid" in foreground:
                row["foreground"] = {
                    "pid": foreground["pid"],
                    "name": foreground.get("name", ""),
                    "argv": command(foreground.get("argv")),
                }
            rows.append(row)
        return [core_id, rows, pid]
    except (OSError, ValueError, KeyError, TypeError, AttributeError):
        return "unknown"


def sessions():
    names = set()
    if os.path.isdir(state):
        with os.scandir(state) as entries:
            names.update(entry.name for entry in entries if entry.is_dir(follow_symlinks=False))
    if runtime and os.path.isdir(runtime):
        with os.scandir(runtime) as entries:
            names.update(
                entry.name[:-5]
                for entry in entries
                if entry.name.endswith(".sock") and not entry.name.endswith(".holder.sock")
                and ".holder." not in entry.name
            )
    if override:
        names.add(selected)
    for name in sorted(names):
        if name == selected and override:
            endpoint = override
        elif runtime:
            endpoint = os.path.join(runtime, name + ".sock")
        else:
            endpoint = os.path.join(state, name, name + ".sock")
        yield name, list_terminals(endpoint)


# The list starts after the line "begin": a shell's startup file may print
# before it. The last line says whether the list is whole ("end") or was cut to
# the size yebisu reads ("cut"): a space missing from a cut list is not gone.
sys.stdout.write('\n"begin"\n')
last = "end"
remaining = 48000 - len('\n"begin"\n"end"\n')
for name, rows in sessions():
    line = json.dumps([name, rows], ensure_ascii=True)
    if len(line) + 1 > remaining:
        line = json.dumps([name, "unknown"], ensure_ascii=True)
    if len(line) + 1 > remaining:
        last = "cut"
        break
    sys.stdout.write(line + "\n")
    remaining -= len(line) + 1
sys.stdout.write(json.dumps(last) + "\n")
