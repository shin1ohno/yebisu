"""What the helper keeps on this host, its settings, and the processes around it."""

import json
import os
import pwd
import shutil
import stat
import subprocess
import time

DEFAULTS = {"recommend": {"enabled": False, "model": None, "exclude_paths": [], "max_per_day": 60,
                          "max_usd_per_run": 0.20}}


class CoreError(Exception):
    """herdr-core refused a call, or cannot be reached."""

    def __init__(self, kind):
        super().__init__(kind)
        self.kind = kind


def folder(*parts):
    """A folder only its owner can read, every part of it."""
    path = os.path.join(parts[0], ".local", "state", "yebisu-ask")
    for part in ("", *parts[1:]):
        path = os.path.join(path, part) if part else path
        os.makedirs(path, mode=0o700, exist_ok=True)
    return path


def state_dir(*parts):
    return folder(os.path.expanduser("~"), *parts)


def lock_dir(core_id):
    """Where the slots of one core are locked. The same for every helper of this user, whatever its
    environment says, so that two of them cannot both think that they own a slot."""
    return folder(pwd.getpwuid(os.getuid()).pw_dir, "locks", os.path.basename(str(core_id)) or "core")


def log(event, error=None):
    """One bounded line. Never what an agent asked: only where an error arose."""
    if error is not None:
        trace, places = error.__traceback__, []
        while trace is not None:
            places.append(f"{trace.tb_frame.f_code.co_name}:{trace.tb_lineno}")
            trace = trace.tb_next
        kind = error.kind if isinstance(error, CoreError) else type(error).__name__
        event = f"{event}: {kind} at {' '.join(places[-4:])}"
    try:
        path = os.path.join(state_dir(), "log")
        if os.path.exists(path) and os.path.getsize(path) > 256 * 1024:
            os.replace(path, path + ".1")
        with open(path, "a", encoding="utf-8") as out:
            out.write(f"{time.strftime('%Y-%m-%dT%H:%M:%S')} {os.getpid()} {event}\n")
    except OSError:
        pass


def write_file(path, text, mode=0o600):
    """Whole or not at all, through a symlink, keeping an existing file's mode."""
    path = os.path.realpath(path)
    if os.path.exists(path):
        mode = stat.S_IMODE(os.stat(path).st_mode)
    draft = f"{path}.{os.getpid()}.tmp"
    text = text if isinstance(text, bytes) else text.encode("utf-8")
    with open(os.open(draft, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, mode), "wb") as out:
        out.write(text)
    os.chmod(draft, mode)
    os.replace(draft, path)


def config():
    value = json.loads(json.dumps(DEFAULTS))
    path = os.path.join(os.path.expanduser("~"), ".config", "yebisu-ask", "config.json")
    try:
        with open(path, encoding="utf-8") as source:
            given = json.load(source)
        for section, known in value.items():
            for key, default in known.items():
                own = given.get(section, {}).get(key, default)
                if default is None or type(own) is type(default) or (type(default) is float and type(own) is int):
                    known[key] = own
    except FileNotFoundError:
        pass
    except (OSError, ValueError, AttributeError) as error:
        log("config not read, defaults used", error)
    return value


def programs(name):
    """Every program of this name, those on PATH first. A command given to ssh gets a PATH without the user's own folders."""
    found = {}
    for folder in os.environ.get("PATH", "").split(os.pathsep) + [os.path.expanduser(place) for place in (
            "~/.local/bin", "~/.claude/local", "~/.cargo/bin", "/opt/homebrew/bin", "/usr/local/bin")]:
        path = shutil.which(name, path=folder) if folder else None
        if path:
            found.setdefault(os.path.realpath(path), path)
    return list(found.values())


def running(pid):
    try:
        os.kill(pid, 0)
        return True
    except PermissionError:
        return True
    except (OSError, OverflowError, TypeError):
        return False


def shown(pid, *columns):
    """What `ps` says of a process, the same on Linux and macOS. The last column may hold spaces."""
    ask = [part for column in columns for part in ("-o", f"{column}=")]
    try:
        line = subprocess.run(["ps", *ask, "-p", str(pid)], capture_output=True, text=True, timeout=5).stdout
    except (OSError, subprocess.SubprocessError):
        return None
    found = line.strip().split(None, len(columns) - 1)
    return found if len(found) == len(columns) else None


def agent_process():
    """The agent that runs this hook: Claude Code names itself, else the parent past any shell."""
    given = os.environ.get("CLAUDE_PID", "")
    if given.isdigit() and running(int(given)):
        return int(given)
    pid = os.getppid()
    for _ in range(4):
        found = shown(pid, "ppid", "comm")
        if found is None or os.path.basename(found[1]).lstrip("-") not in ("sh", "bash", "dash", "zsh", "env"):
            break
        pid = int(found[0])
    return pid


def foreground_group(pid):
    """The process group in the foreground of this process's own terminal, or None without one."""
    found = shown(pid, "tpgid")
    group = int(found[0]) if found and found[0].lstrip("-").isdigit() else 0
    return group if group > 0 else None
