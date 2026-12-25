"""Starts the inner half of the test where nothing of this machine can be
reached: no network but loopback, own processes, an empty /home and /root.

The last one is needed. With an empty environment alone, Claude Code found an
access token of the machine at a fixed path below /home.
"""

from __future__ import annotations

import os
import shutil
import signal
import subprocess
import sys
from pathlib import Path

INSIDE = "/home/e2e"
# Everything is opened or bound before the directories disappear. A file
# descriptor keeps the run's directory reachable, wherever it is.
SETUP = r"""
set -eu
run=$1; shift
while [ "$1" != -- ]; do : > "$run/bin/$1"; mount --bind "$2" "$run/bin/$1"; shift 2; done; shift
exec 9< "$run"
for hidden in /home /root; do mount -t tmpfs -o size=1m,mode=755 empty "$hidden"; done
[ -z "$(ls -A /home /root | grep -v ':$' | tr -d '\n')" ]
if [ -d /etc/claude-code ]; then mount -t tmpfs -o size=1m empty /etc/claude-code; fi
daemon=/tmp/cc-daemon-$(id -u); mkdir -p -m 700 "$daemon"; mount -t tmpfs -o size=1m,mode=700 empty "$daemon"
mkdir /home/e2e; mount --rbind /proc/self/fd/9 /home/e2e; exec 9<&-
cd /home/e2e
"$@" &
wait $!
"""


def loopback_up() -> None:
    """Switches ``lo`` on in the new network namespace; needs no other program."""
    import fcntl
    import socket
    import struct
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as probe:
        flags = struct.unpack("16sh", fcntl.ioctl(probe, 0x8913, struct.pack("16sh", b"lo", 0)))[1]
        fcntl.ioctl(probe, 0x8914, struct.pack("16sh", b"lo", flags | 1))


def command(run: Path, programs: dict[str, Path], arguments: list[str]) -> list[str]:
    """The whole command line; ``programs`` appear in ``bin`` under their names."""
    python = os.path.realpath(sys.executable)
    if python.startswith(("/home/", "/root/")):
        python = shutil.which("python3", path="/usr/bin:/bin") or python
    user = [] if os.geteuid() == 0 else ["--user", "--map-root-user"]
    binds = [part for name, path in programs.items() for part in (name, str(path))]
    return ["env", "-i", "PATH=/usr/sbin:/usr/bin:/sbin:/bin", "LANG=C.UTF-8", "PYTHONUNBUFFERED=1",
            "unshare", *user, "--net", "--pid", "--mount", "--propagation", "private", "--fork", "--mount-proc",
            "--kill-child", "/bin/bash", "-c", SETUP, "e2e", str(run), *binds, "--",
            python, "-I", "-B", f"{INSIDE}/scripts/e2e.py", "--inside", *arguments]


def start(run: Path, scripts: Path, programs: dict[str, Path], arguments: list[str]) -> int:
    (run / "bin").mkdir()
    (run / "scripts").mkdir()
    shutil.copy(scripts / "e2e.py", run / "scripts")
    shutil.copytree(scripts / "e2e_lab", run / "scripts" / "e2e_lab", ignore=shutil.ignore_patterns("__pycache__"))
    # A plain SIGTERM would end this process and leave the inner half running.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    inner = subprocess.Popen(command(run, programs, arguments), stdin=subprocess.DEVNULL)
    try:
        return inner.wait()
    finally:
        # `unshare` ignores gentler signals; the whole process tree ends with it.
        inner.kill()
