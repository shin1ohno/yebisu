"""Read terminal.list on existing POSIX herdr-core sockets (never starts one)."""
import json
import os
import select
import socket
import sys

# With "follow": how often the list is printed, and where yebisu's end of the
# connection is (standard input is this program).
PERIOD = 5
CHANNEL = 3


def rpc(connection, replies, method, params):
    request = dict(jsonrpc="2.0", id=1, method=method, params=params)
    connection.sendall(json.dumps(request).encode("ascii") + b"\n")
    response = json.loads(replies.readline(262144))
    if response["id"] != request["id"]:
        raise ValueError("mismatched reply")
    return response["result"]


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
            row["argv"] = terminal.get("argv", [])[:1]
            # Another Herdr client pinned it (herdr-app docs/labels.md).
            labels = terminal.get("labels")
            if isinstance(labels, dict) and isinstance(labels.get("herdr.pinned"), str) and labels["herdr.pinned"]:
                row["labels"] = {"herdr.pinned": "1"}
            # What runs in it now (Close Space asks for a program, #249).
            foreground = terminal.get("foreground")
            if isinstance(foreground, dict) and "pid" in foreground:
                row["foreground"] = {
                    "pid": foreground["pid"],
                    "name": foreground.get("name", ""),
                    "argv": foreground.get("argv", [])[:1],
                }
            rows.append(row)
        return [core_id, rows, pid]
    except (OSError, ValueError, KeyError, TypeError, AttributeError):
        return "unknown"


def sessions():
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
    names = set()
    if os.path.isdir(state):
        with os.scandir(state) as entries:
            # A space may be a link to a folder on another disk.
            names.update(entry.name for entry in entries if os.path.isdir(entry.path))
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


def snapshot():
    """The list starts after the line "begin": a shell's startup file may print
    before it. The last line says whether the list is whole ("end") or was cut to
    the size yebisu reads ("cut"): a space missing from a cut list is not gone."""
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


snapshot()
# One connection carries every later list too. A byte from yebisu asks for one
# now; the end of the connection ends this program.
while sys.argv[1:] == ["follow"]:
    try:
        sys.stdout.write('"next"\n')
        sys.stdout.flush()
        if select.select([CHANNEL], [], [], PERIOD)[0] and not os.read(CHANNEL, 4096):
            break
        snapshot()
    except OSError:
        # Nothing reads any more: no message, and no second try at exit.
        os._exit(0)
