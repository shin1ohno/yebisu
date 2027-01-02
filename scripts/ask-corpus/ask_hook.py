"""Hook stand-in used while recording. Reads the hook's stdin, then waits for an answer file.

Usage: ask_hook.py DIR MODE     MODE: ask (PermissionRequest, waits) or note (records only)
DIR/<id>.json   what the agent sent       DIR/log   one line per event
DIR/<id>.out    answer to print: {"stdout": "...", "exit": 0, "delay": 0}
"""

import json
import os
import signal
import sys
import time

folder, mode = sys.argv[1], sys.argv[2]
ident = f"{time.time_ns()}-{os.getpid()}"


def log(event, **fields):
    line = json.dumps({"t": time.time(), "hook": ident, "event": event, **fields})
    fd = os.open(f"{folder}/log", os.O_WRONLY | os.O_APPEND | os.O_CREAT, 0o644)
    os.write(fd, (line + "\n").encode())
    os.close(fd)


def on_signal(number, _frame):
    log("signal", number=number)
    os._exit(1)


for number in (signal.SIGHUP, signal.SIGINT, signal.SIGTERM):
    signal.signal(number, on_signal)
raw = sys.stdin.read()
with open(f"{folder}/{ident}.tmp", "w") as f:
    f.write(raw)
os.rename(f"{folder}/{ident}.tmp", f"{folder}/{ident}.json")
log("start", mode=mode, pid=os.getpid(), ppid=os.getppid())
if mode == "ask":
    parent = os.getppid()
    while not os.path.exists(f"{folder}/{ident}.out"):
        if os.getppid() != parent:
            log("orphan")
            sys.exit(1)
        time.sleep(0.02)
    with open(f"{folder}/{ident}.out") as f:
        answer = json.load(f)
    time.sleep(answer.get("delay", 0))
    try:
        sys.stdout.write(answer.get("stdout", ""))
        sys.stdout.flush()
        log("answered")
    except OSError as error:
        log("write_failed", error=str(error))
    os._exit(answer.get("exit", 0))
