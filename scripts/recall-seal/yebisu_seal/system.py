"""What the host says about its processes, its disk and its last start."""

import hashlib
import os
import re
import subprocess
import sys
import time


def _ps(*arguments):
    try:
        done = subprocess.run(["ps", *arguments], capture_output=True, text=True, timeout=10, check=False)
    except (OSError, subprocess.TimeoutExpired):
        return ""
    return done.stdout


def usage(pid):
    """`(processor milliseconds, memory in MB)` of a process, or None."""
    if not pid:
        return None
    if sys.platform.startswith("linux"):
        try:
            with open(f"/proc/{int(pid)}/stat", encoding="ascii", errors="replace") as stat:
                fields = stat.read().rsplit(")", 1)[1].split()
        except (OSError, IndexError):
            return None
        ticks = int(fields[11]) + int(fields[12])
        return ticks * 1000 // os.sysconf("SC_CLK_TCK"), int(fields[21]) * os.sysconf("SC_PAGE_SIZE") / 1e6
    row = _ps("-o", "time=,rss=", "-p", str(int(pid))).split()
    if len(row) != 2:
        return None
    seconds = 0.0
    for part in re.split("[:-]", row[0]):
        seconds = seconds * 60 + float(part)
    return int(seconds * 1000), int(row[1]) * 1024 / 1e6


def find(program):
    """The process ids of every `<program> run`, by the program's name."""
    found = []
    for row in _ps("-axo", "pid=,args=").splitlines():
        pid, _, line = row.strip().partition(" ")
        words = line.split()
        if any(os.path.basename(a) == os.path.basename(program) and b == "run" for a, b in zip(words, words[1:])):
            found.append(int(pid))
    return found


def digest(path):
    whole = hashlib.sha256()
    with open(path, "rb") as program:
        while piece := program.read(1 << 20):
            whole.update(piece)
    return whole.hexdigest()


def programs(pid):
    """`(path, digest)` of the program a process runs, and of its script. The
    file may have been replaced since the process started."""
    if sys.platform.startswith("linux"):
        try:
            path = os.readlink(f"/proc/{int(pid)}/exe")
            path = path[:-10] if path.endswith(" (deleted)") else path
            # This opens what runs, not what lies there now.
            found = [(os.path.realpath(path), digest(f"/proc/{int(pid)}/exe"))]
            with open(f"/proc/{int(pid)}/cmdline", "rb") as line:
                words = line.read().decode("utf-8", "surrogateescape").split("\0")
        except OSError:
            return []
    else:
        path = _ps("-o", "comm=", "-p", str(int(pid))).strip()
        words = _ps("-o", "args=", "-p", str(int(pid))).split()
        if not os.path.isfile(path):
            return []
        found = [(os.path.realpath(path), digest(path))]
    # A framework build of macOS runs as `Python.app/Contents/MacOS/Python`.
    if os.path.basename(path).lower().startswith("python"):
        script = next((word for word in words[1:] if word.endswith(".py") and os.path.isfile(word)), None)
        found += [(os.path.realpath(script), digest(script))] if script else []
    if not sys.platform.startswith("linux") or len(found) > 1:
        # Only the file can be read here. One that is younger than the process
        # is not what runs, so it counts as another build until the restart.
        began = started(pid)
        found = [(path, content if began is None or os.stat(path).st_mtime <= began + 1 else f"replaced {int(began)}")
                 for path, content in found]
    return found


def started(pid):
    """When a process started, in seconds since the epoch."""
    match = re.fullmatch(r"(?:(?:(\d+)-)?(\d+):)?(\d+):(\d+)", _ps("-o", "etime=", "-p", str(int(pid))).strip())
    if not match:
        return None
    days, hours, minutes, seconds = (int(part or 0) for part in match.groups())
    return time.time() - (((days * 24 + hours) * 60 + minutes) * 60 + seconds)


def boot():
    """Something that changes with every start of the host."""
    try:
        with open("/proc/sys/kernel/random/boot_id", encoding="ascii") as identity:
            return identity.read().strip()
    except OSError:
        pass
    try:
        done = subprocess.run(["sysctl", "-n", "kern.bootsessionuuid"], capture_output=True, text=True, timeout=10,
                              check=False)
        return done.stdout.strip()
    except (OSError, subprocess.TimeoutExpired):
        return ""


def free_mb(path):
    while not os.path.exists(path):
        path = os.path.dirname(path) or "/"
    disk = os.statvfs(path)
    return disk.f_bavail * disk.f_frsize // 1_000_000
