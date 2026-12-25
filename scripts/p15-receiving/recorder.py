#!/usr/bin/python3 -I
"""Receiver for the P15 receiving fixtures: the ForceCommand of a private sshd.

It is the receiving side's own record of what the client sent, not part of the
app. For every exec request it appends, to <peer>/exec.jsonl, the exact command
bytes sshd accepted (hex), the stdin bytes that arrived, how the channel ended
(exit, or the signal that cut it) and the times. It then runs the command with
/bin/sh -c and no stdin, so the client's own program is what touches the files.

A command in the adapter's one shape (remote_sh.rs: `/bin/sh -c 'eval "$(printf
%b "$1")"' sh '<word>'`, where the word prints `exec /usr/bin/python3 -I -S -B
-c '<program>' '<argument>'`, literal words and single-quoted strings only, so
sh would run exactly that argv) is run as that same interpreter and flags, with a
Python audit hook installed before the program starts. Every audit event the
program raises is appended as an "audit" record: for "open" the flags and
whether they could write (O_WRONLY, O_RDWR, O_CREAT, O_TRUNC, O_APPEND, O_EXCL,
or a w/a/x/+ mode). That is how the oracle sees open flags and write, create,
rename, delete, chmod, exec and signal attempts that leave the files unchanged.
It is an in-process trace of the program's Python calls, not a kernel syscall
trace (that needs root here). Any other command is recorded as untraced and run
with /bin/sh -c; the oracle refuses an untraced run.

<peer>/mode.txt makes the receiver misbehave on purpose, for the deadline and
EOF cases: slow:<seconds>, stderr-flood, stdout-flood, eof-first (stdout closes,
the exit never comes), hang. Anything else runs the command at once.
"""
import json
import os
import re
import shlex
import signal
import subprocess
import sys
import threading
import time

PEER = sys.argv[1]
CHILD = None
INTERPRETER = ["/usr/bin/python3", "-I", "-S", "-B", "-c"]
WRITE_FLAGS = (os.O_WRONLY | os.O_RDWR | os.O_CREAT | os.O_TRUNC | os.O_APPEND |
               os.O_EXCL)
# Runs inside the traced interpreter. The hook only formats and os.write()s,
# which raise no audit event of their own.
TRACER = """
import os, sys
fd = int(sys.argv[1])
program = sys.argv[2]
def hook(name, args):
    try:
        flags = mode = ''
        if name == 'open':
            if len(args) > 2 and isinstance(args[2], int):
                flags = str(args[2])
            if len(args) > 1 and isinstance(args[1], str):
                mode = args[1]
        os.write(fd, ('%s\\t%s\\t%s\\n' % (name, flags, mode)).encode())
    except Exception:
        os.write(fd, b'hook-failure\\t\\t\\n')
sys.addaudithook(hook)
sys.argv = ['-c'] + sys.argv[3:]
exec(compile(program, '<string>', 'exec'), {'__name__': '__main__'})
"""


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



def quote(text):
    return "'" + text.replace("'", "'\\''") + "'"


EVAL = "/bin/sh -c 'eval \"$(printf %b \"$1\")\"' sh '"
ESCAPES = {"\\0134": "\\", "\\0047": "'", "\\0041": "!", "\\0012": "\n"}


def script_of(command):
    """The script inside remote_sh.rs `command`, or None for anything it does
    not write: another escape, or a character it would have escaped."""
    if not (command.startswith(EVAL) and command.endswith("'")):
        return None
    word = command[len(EVAL):-1]
    escape = r"\\(?:0134|0047|0041|0012)"
    if not re.fullmatch(r"(?:%s|[^\\'!\n])*" % escape, word):
        return None
    return re.sub(escape, lambda found: ESCAPES[found[0]], word)


def reader_argv(command):
    """The program and argument of a command in the adapter's shape, or None."""
    text = script_of(command)
    if text is None:
        return None
    try:
        words = shlex.split(text, posix=True)
    except ValueError:
        return None
    if len(words) != 8 or words[:6] != ["exec"] + INTERPRETER:
        return None
    program, argument = words[6], words[7]
    if "exec /usr/bin/python3 -I -S -B -c %s %s" % (quote(program),
                                                    quote(argument)) != text:
        return None
    return program, argument


def audit_record(line):
    name, _, rest = line.partition("\t")
    flags, _, mode = rest.partition("\t")
    record = {"event": "audit", "name": name}
    if name == "open":
        number = int(flags) if flags.isdigit() else None
        record["flags"] = number
        record["mode"] = mode
        record["write"] = (number is None and not mode) or bool(
            (number or 0) & WRITE_FLAGS) or any(c in mode for c in "wax+")
    return record


def follow(read_end):
    pending = b""
    with os.fdopen(read_end, "rb") as stream:
        for chunk in iter(lambda: stream.read1(4096), b""):
            pending += chunk
            *lines, pending = pending.split(b"\n")
            for line in lines:
                log(audit_record(line.decode(errors="replace")))


argv = reader_argv(command)
if argv is None:
    log({"event": "run", "traced": False})
    CHILD = subprocess.Popen(["/bin/sh", "-c", command], stdin=subprocess.DEVNULL)
    status = CHILD.wait()
else:
    read_end, write_end = os.pipe()
    tracer = threading.Thread(target=follow, args=(read_end,))
    tracer.start()
    log({"event": "run", "traced": True})
    CHILD = subprocess.Popen(INTERPRETER + [TRACER, str(write_end)] + list(argv),
                             stdin=subprocess.DEVNULL, pass_fds=(write_end,))
    os.close(write_end)
    status = CHILD.wait()
    tracer.join(5)
log({"event": "end", "status": status})
sys.exit(status)
