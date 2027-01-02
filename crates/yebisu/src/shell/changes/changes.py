"""Read the git changes of a folder for yebisu, and never write anything.

Arguments: "list" and a folder, or "diff" and a checkout top, a path in it, the
old name of that path (may be empty) and "new" for an untracked file; all but the
first word are hex, so host text is never shell text. This file has no single
quote and no backslash: it travels inside one single-quoted shell word.
"""
import collections
import os
import select
import shutil
import stat
import subprocess
import sys
import time

NUL = bytes(1)
END = time.monotonic() + 8.0
DEPTH = 3
REPOSITORIES = 32
ENTRIES = 20000
LIST_LIMIT = 262144
REPOSITORY_LIMIT = 65536
DIFF_LIMIT = 262144
SKIP = {b"node_modules", b"target", b"vendor", b"venv", b"Library"}
ENV = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
ENV.update(
    GIT_OPTIONAL_LOCKS="0",
    GIT_TERMINAL_PROMPT="0",
    GIT_LITERAL_PATHSPECS="1",
    # A partial clone must not fetch what a diff lacks.
    GIT_NO_LAZY_FETCH="1",
    GIT_ALLOW_PROTOCOL="none",
)
# An empty fsmonitor is off for every git; before 2.36 "false" named a program.
SAFE = ["core.fsmonitor=", "core.hooksPath=/dev/null", "diff.autoRefreshIndex=false",
        "diff.relative=false", "diff.external=", "status.renames=true"]
out = sys.stdout.buffer


def git(top, settings, args, limit, seconds):
    """(output, cut, exit status); the status is None when git was stopped."""
    command = ["git", "--no-pager", "-C", top]
    for setting in SAFE + settings:
        command += ["-c", setting]
    end = min(END, time.monotonic() + seconds)
    child = subprocess.Popen(command + args, env=ENV, stdin=subprocess.DEVNULL,
                             stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    data, cut, late = bytearray(), False, False
    source = child.stdout.fileno()
    while not cut and not late:
        left = end - time.monotonic()
        if left <= 0 or not select.select([source], [], [], left)[0]:
            late = True
            break
        part = os.read(source, 65536)
        if not part:
            break
        data += part
        cut = len(data) > limit
    if cut or late:
        child.kill()
    child.stdout.close()
    try:
        status = child.wait(timeout=1)
    except subprocess.TimeoutExpired:
        child.kill()
        status, late = child.wait(), True
    return bytes(data[:limit]), cut or late, None if late else status


def settings(top):
    """What switches the filter programs of this repository off, and whether it
    hides untracked files; None when a filter cannot be switched off."""
    found, cut, status = git(top, [], ["config", "-z", "--get-regexp", "^(filter|status)[.]"], 65536, 2)
    if cut or status not in (0, 1):
        return None
    names, hidden = set(), False
    for entry in found.split(NUL):
        key, _, value = entry.partition(bytes([10]))
        if key == b"status.showuntrackedfiles":
            hidden = value.lower() in (b"no", b"false", b"0", b"off")
        elif key.startswith(b"filter.") and b"." in key[7:]:
            names.add(key[7:].rpartition(b".")[0])
    if any(b"=" in name for name in names):
        return None
    off = []
    for name in sorted(names):
        for part in (b".clean=", b".smudge=", b".process=", b".required=false"):
            off.append(b"filter." + name + part)
    return off, hidden


def repositories(folder):
    """The checkout that holds the folder, then those below it."""
    found = []
    top, cut, status = git(folder, [], ["rev-parse", "--show-toplevel"], 8192, 2)
    if status == 0 and not cut and top[:-1]:
        found.append(top[:-1])
    elif os.path.lexists(os.path.join(folder, b".git")):
        found.append(folder)
    queue, seen = collections.deque([(folder, 1)]), 0
    while queue:
        here, depth = queue.popleft()
        names = []
        try:
            with os.scandir(here) as entries:
                for entry in entries:
                    seen += 1
                    if seen > ENTRIES or time.monotonic() > END - 4:
                        return found, True
                    if (not entry.name.startswith(b".") and entry.name not in SKIP
                            and entry.is_dir(follow_symlinks=False)):
                        names.append(entry.name)
        except OSError:
            continue
        for name in sorted(names):
            path = os.path.join(here, name)
            if os.path.lexists(os.path.join(path, b".git")):
                if len(found) == REPOSITORIES:
                    return found, True
                found.append(path)
            elif depth < DEPTH:
                queue.append((path, depth + 1))
    return found, False


def status(top):
    known = settings(top)
    if known is None:
        return b"failed", b""
    off, hidden = known
    data, cut, code = b"", True, None
    for untracked in ["no"] if hidden else ["all", "normal"]:
        data, cut, code = git(top, off, [
            "status", "--porcelain=v1", "-z", "--branch", "--ignore-submodules=dirty",
            "--untracked-files=" + untracked], REPOSITORY_LIMIT, 3)
        if code is not None:
            break
    if not cut and code != 0:
        return b"failed", b""
    if cut:
        data = data[:data.rfind(NUL) + 1]
    return b"cut" if cut else b"", data


def send(*fields):
    for field in fields:
        out.write(field + NUL)


def list_changes(folder):
    folder = os.path.realpath(os.path.expanduser(folder))
    if not os.path.isdir(folder):
        return send(b"missing")
    send(b"ok", folder)
    found, more = repositories(folder)
    room = LIST_LIMIT
    for top in found:
        note, data = status(top) if time.monotonic() < END else (b"failed", b"")
        if len(data) > room:
            note, data = b"cut", data[:data.rfind(NUL, 0, room) + 1]
        room -= len(data)
        send(b"R", top, note, b"%d" % len(data))
        out.write(data)
    send(b"E", b"more" if more else b"")


def untracked(full):
    kind = os.lstat(full).st_mode
    if stat.S_ISLNK(kind):
        return b"link", False, os.readlink(full)
    if stat.S_ISDIR(kind):
        return b"folder", False, b""
    if not stat.S_ISREG(kind):
        return b"other", False, b""
    with open(os.open(full, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as source:
        data = source.read(DIFF_LIMIT + 1)
    return b"new", len(data) > DIFF_LIMIT, data[:DIFF_LIMIT]


def tracked(top, path, old):
    known = settings(top)
    if known is None:
        return b"failed", False, b""
    base = "HEAD"
    if git(top, [], ["rev-parse", "--verify", "--quiet", "HEAD"], 200, 2)[2] != 0:
        # No commit yet: compare with the empty tree. This writes no object.
        name, _, code = git(top, [], ["hash-object", "-t", "tree", "/dev/null"], 200, 2)
        if code != 0:
            return b"failed", False, b""
        base = name.strip()
    data, cut, code = git(top, known[0], [
        "diff", "--no-ext-diff", "--no-textconv", "--no-color", "--ignore-submodules=dirty",
        "--submodule=short", "-M", "-U3", base, "--"] + [name for name in (old, path) if name],
        DIFF_LIMIT, 6)
    return b"diff" if cut or code == 0 else b"failed", cut, data


def show_diff(top, path, old, new):
    try:
        if new == b"new":
            kind, cut, data = untracked(os.path.join(top, path))
        else:
            kind, cut, data = tracked(top, path, old)
    except FileNotFoundError:
        kind, cut, data = b"gone", False, b""
    except OSError:
        kind, cut, data = b"failed", False, b""
    send(kind, b"cut" if cut else b"", b"%d" % len(data))
    out.write(data)


values = [bytes.fromhex(value) for value in sys.argv[2:]]
send(b"yebisu-changes")
if shutil.which("git") is None:
    send(b"nogit")
elif sys.argv[1] == "list":
    list_changes(*values)
else:
    show_diff(*values)
out.flush()
