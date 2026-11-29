#!/usr/bin/python3 -I
"""Receiver for the P15 receiving fixtures: the ForceCommand of a private sshd.

It is the receiving side's own record of what the client sent, not part of the
app. For every exec request it appends, to <peer>/exec.jsonl, the exact command
bytes sshd accepted (hex), the stdin bytes that arrived, how the channel ended
(exit, or the signal that cut it) and the times. It then runs the command with
/bin/sh -c and no stdin, so the client's own program is what touches the files.

<peer>/mode.txt makes the receiver misbehave on purpose, for the deadline and
EOF cases: slow:<seconds>, stderr-flood, stdout-flood, eof-first (stdout closes,
the exit never comes), hang. Anything else runs the command at once.
"""
import json
import os
import signal
import subprocess
import sys
import threading
import time

PEER = sys.argv[1]
CHILD = None


def log(record):
    record["t"] = time.time()
    with open(os.path.join(PEER, "exec.jsonl"), "a") as out:
        out.write(json.dumps(record) + "\n")


def on_signal(number, _frame):
    log({"event": "signal", "signal": signal.Signals(number).name})
    if CHILD is not None and CHILD.poll() is None:
        CHILD.kill()
    os._exit(128 + number)


for name in ("SIGHUP", "SIGTERM", "SIGPIPE"):
    signal.signal(getattr(signal, name), on_signal)

command = os.environ.get("SSH_ORIGINAL_COMMAND")
log(
    {
        "event": "exec",
        "command_hex": command.encode().hex() if command is not None else None,
        "user": os.environ.get("USER"),
        "pid": os.getpid(),
    }
)
if command is None:
    sys.exit(2)


def drain_stdin():
    count = 0
    while True:
        chunk = os.read(0, 4096)
        if not chunk:
            break
        count += len(chunk)
    log({"event": "stdin_eof", "bytes": count})


threading.Thread(target=drain_stdin, daemon=True).start()

try:
    with open(os.path.join(PEER, "mode.txt")) as handle:
        mode = handle.read().strip()
except OSError:
    mode = ""

if mode.startswith("slow:"):
    time.sleep(float(mode[5:]))
elif mode == "stderr-flood":
    os.write(2, b"F" * 200000)
elif mode == "stdout-flood":
    for _ in range(200):
        os.write(1, b"o" * 1024)
    log({"event": "end", "status": 0, "mode": mode})
    sys.exit(0)
elif mode == "eof-first":
    os.close(1)
    time.sleep(30)
    log({"event": "end", "status": 0, "mode": mode})
    sys.exit(0)
elif mode == "hang":
    time.sleep(60)

CHILD = subprocess.Popen(["/bin/sh", "-c", command], stdin=subprocess.DEVNULL)
status = CHILD.wait()
log({"event": "end", "status": status})
sys.exit(status)
