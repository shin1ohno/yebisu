"""What this kernel does with a terminal that no herdr-core holds, to tell its doings
from those of the core and of the recorder.

kernel.py flood COPY PRINTER  numbered lines flat out: line ends with two carriage returns
kernel.py echo COUNT          programs that end at once: how many left nothing to read
kernel.py times               when the device of a terminal says it was written to last
"""
import errno
import fcntl
import os
import pty
import subprocess
import sys
import termios
import time


def start(command):
    master, slave = pty.openpty()
    child = subprocess.Popen(command, stdin=slave, stdout=slave, stderr=slave, start_new_session=True,
                             preexec_fn=lambda: fcntl.ioctl(0, termios.TIOCSCTTY, 0))
    return master, slave, child


def read(master):
    found = []
    while True:
        try:
            piece = os.read(master, 1 << 16)
        except OSError as error:
            if error.errno != errno.EIO:
                raise
            piece = b""
        if not piece:
            return b"".join(found)
        found.append(piece)


def flood(copy, printer):
    master, slave, child = start([sys.executable, printer, copy, "400000", "64", "1000", "0"])
    os.close(slave)
    found = read(master)
    child.wait()
    with open(copy, "rb") as file:
        wanted = file.read().replace(b"\n", b"\r\n")
    twice = found.count(b"\r\r\n")
    same = found.replace(b"\r\r\n", b"\r\n") == wanted
    print(f"kernel: flat out without a core: {twice} line ends with two carriage returns, otherwise "
          f"{'the same' if same else 'NOT the same'} {len(wanted)} bytes")


def echo(count):
    empty = 0
    for n in range(count):
        master, slave, child = start(["echo", f"word-{n}"])
        os.close(slave)
        empty += f"word-{n}".encode() not in read(master)
        child.wait()
        os.close(master)
    print(f"kernel: echo x {count} without a core: {empty} left nothing")


def times():
    _, slave = pty.openpty()
    path = os.ttyname(slave)

    def noted():
        return os.stat(path).st_mtime_ns // 1_000_000

    first, began = noted(), time.time_ns() // 1_000_000
    time.sleep(1)
    untouched = noted()
    os.write(slave, b"x")
    wrote = time.time_ns() // 1_000_000
    time.sleep(1)
    later = noted()
    time.sleep(1)
    again = noted()
    print(f"kernel: a terminal's device was written to {wrote - began} ms after it was asked first; it says "
          f"{untouched - first} before that, {later - began} a second behind it, {again - began} two seconds behind it")


if __name__ == "__main__":
    {"flood": flood, "echo": lambda count: echo(int(count)), "times": times}[sys.argv[1]](*sys.argv[2:])
