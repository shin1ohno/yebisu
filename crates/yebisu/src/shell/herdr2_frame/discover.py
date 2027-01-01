"""Read terminal.list on existing POSIX herdr-core sockets (never starts one),
and what the answer deck cannot learn from them (docs/answer-deck.md)."""
import fcntl
import json
import os
import socket
import stat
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


# Foreground process -> its terminal, and agents whose terminal reports no
# status: filled while the servers are listed.
places, silent = {}, []


def agent_of(argv):
    """The agent these arguments start, or None. By them and not by the
    process name: one installed with npm runs as `node`."""
    parts = [part for part in argv[:2] if isinstance(part, str)]
    if parts and os.path.basename(parts[0]) not in ("node", "bun", "deno"):
        parts = parts[:1]
    for part in parts:
        if os.path.basename(part) == "claude" or "/@anthropic-ai/claude-code" in part:
            return "claude"
        if os.path.basename(part) == "codex" or "/@openai/codex" in part:
            return "codex"
    return None


def note_agent(session, terminal):
    foreground = terminal.get("foreground")
    if terminal.get("state") != "live" or not isinstance(foreground, dict):
        return
    places[foreground.get("pid")] = (session, terminal["address"])
    agent = agent_of(foreground.get("argv") or [])
    if agent and not terminal.get("status"):
        silent.append([session, terminal["address"], agent])


def list_terminals(session, endpoint):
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
            note_agent(session, terminal)
            row = {k: terminal[k] for k in ("address", "state", "name", "title", "status", "pid") if k in terminal}
            row["argv"] = terminal.get("argv", [])[:1]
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
        yield name, list_terminals(name, endpoint)


def small_file(path):
    """The text of a regular file of at most 64 KiB; never waits on a pipe."""
    handle = os.open(path, os.O_RDONLY | os.O_NONBLOCK | os.O_CLOEXEC)
    with open(handle, "rb") as stream:
        facts = os.fstat(handle)
        if not stat.S_ISREG(facts.st_mode) or facts.st_size > 65536:
            raise ValueError("not a small file")
        return stream.read(65536).decode("utf-8", "replace")


def runs(pid):
    try:
        os.kill(pid, 0)
    except PermissionError:
        return True
    except OSError:
        return False
    return True


def waiting():
    """The Claude Code sessions that note about themselves that they wait: in
    tmux and in the background nothing else says so."""
    folder = os.path.join(env.get("CLAUDE_CONFIG_DIR") or os.path.join(home, ".claude"), "sessions")
    if not os.path.isdir(folder):
        return
    with os.scandir(folder) as entries:
        names = [entry.path for entry in entries if entry.name.endswith(".json")]
    for path in sorted(names)[:256]:
        try:
            note = json.loads(small_file(path))
            pid = note["pid"]
            if note.get("status") != "waiting" or type(pid) is not int or pid <= 0 or not runs(pid):
                continue
        except (OSError, ValueError, KeyError, TypeError, AttributeError):
            continue
        def text(key):
            return str(note.get(key) or "")[:200]

        job = text("jobId")
        attach = note.get("kind") == "bg" and job.replace("-", "").isalnum()
        session, terminal = places.get(pid, ("", ""))
        since = note.get("statusUpdatedAt")
        yield {
            "id": text("sessionId"), "name": text("name"), "cwd": text("cwd"),
            "attach": "claude attach " + job if attach else "", "session": session, "terminal": terminal,
            "since": since if type(since) is int and since > 0 else 0,
        }


def watch_runs():
    """Whether the helper's `watch`, the client of Codex, holds its lock."""
    try:
        with open(os.path.join(home, ".local/state/yebisu-ask/watch.lock"), "rb") as held:
            try:
                fcntl.flock(held, fcntl.LOCK_SH | fcntl.LOCK_NB)
                return False
            except OSError:
                return True
    except OSError:
        return False


def is_socket(path):
    try:
        return stat.S_ISSOCK(os.stat(path).st_mode)
    except OSError:
        return False


def agents(room):
    """One line for the answer deck. It is an object, which is no session.
    `more` counts what does not fit in `room`."""
    codex = env.get("CODEX_HOME") or os.path.join(home, ".codex")
    found = {
        "helper": os.path.isfile(os.path.join(home, ".local/share/yebisu-ask/yebisu-ask")),
        "watch": watch_runs(),
        "codex": is_socket(os.path.join(codex, "app-server-control/app-server-control.sock")),
        "waiting": list(waiting()),
        "silent": silent,
        "more": 0,
    }
    while True:
        line = json.dumps({"agents": found}, ensure_ascii=True)
        if len(line) < room:
            return line
        if not (found["silent"] or found["waiting"]):
            return "{}"
        (found["silent"] or found["waiting"]).pop()
        found["more"] += 1


# The agents' line has room of its own, so no number of sessions hides it.
remaining = 40000
for name, rows in sessions():
    line = json.dumps([name, rows], ensure_ascii=True)
    if len(line) + 1 > remaining:
        line = json.dumps([name, "unknown"], ensure_ascii=True)
    if len(line) + 1 > remaining:
        break
    sys.stdout.write(line + "\n")
    remaining -= len(line) + 1
try:
    sys.stdout.write(agents(8000) + "\n")
except (OSError, ValueError, TypeError):
    pass
