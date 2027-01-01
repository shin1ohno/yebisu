"""A program in a real pseudo-terminal, for what runs outside Herdr.

There is no terminal emulator in Python's library, so this one has no screen.
It gives the printed text without control sequences and without blanks, which is
enough to wait for words; Herdr draws the screens of the other tests.
"""

from __future__ import annotations

import fcntl
import os
import pty
import re
import select
import signal
import struct
import termios
import threading
import time

KEYS = {"enter": "\r", "esc": "\x1b", "up": "\x1b[A", "down": "\x1b[B", "tab": "\t", "ctrl-c": "\x03"}
CONTROL = re.compile(
    rb"\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)"  # titles, links
    rb"|\x1b[P_^][^\x1b]*\x1b\\"  # device strings
    rb"|\x1b\[[0-?]*[ -/]*[@-~]"  # cursor, colours, modes
    rb"|\x1b[ -/]*[0-~]"
    rb"|[\x00-\x08\x0b-\x1f\x7f]")
MOST = 4 * 1024 * 1024


def words(raw: bytes) -> str:
    """Printed text in the order of printing; control sequences are gone."""
    return CONTROL.sub(b"", raw).decode("utf-8", "replace")


def squeezed(text: str) -> str:
    """Without blanks: programs move the cursor where a person sees a space."""
    return re.sub(r"\s+", "", text)


class Terminal:
    def __init__(self, argv: list[str], env: dict[str, str], cwd: str, rows: int = 40, cols: int = 120):
        self.raw = bytearray()
        self.changed = threading.Condition()
        self.status: int | None = None
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            try:
                os.chdir(cwd)
                os.execve(argv[0], argv, env)
            finally:
                os._exit(127)
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
        self.closing = threading.Event()
        self.reader = threading.Thread(target=self._read, daemon=True)
        self.reader.start()

    def _read(self) -> None:
        while not self.closing.is_set():
            try:
                ready, _, _ = select.select([self.fd], [], [], 0.1)
                data = os.read(self.fd, 65536) if ready else None
            except (OSError, ValueError):
                return
            if data is None:
                continue
            if not data:
                return
            with self.changed:
                self.raw += data
                del self.raw[:-MOST]
                self.changed.notify_all()

    def mark(self) -> int:
        """What is printed after this moment can be asked for with ``since``."""
        with self.changed:
            return len(self.raw)

    def text(self, since: int = 0) -> str:
        with self.changed:
            return words(bytes(self.raw[since:]))

    def wait(self, wanted: str, timeout: float = 15.0, since: int = 0) -> bool:
        """Wait until ``wanted`` was printed, whatever blanks are in it."""
        wanted, end = squeezed(wanted), time.monotonic() + timeout
        with self.changed:
            while wanted not in squeezed(words(bytes(self.raw[since:]))):
                left = end - time.monotonic()
                if left <= 0:
                    return False
                self.changed.wait(min(left, 0.2))
            return True

    def send(self, *keys: str) -> int:
        """Named keys or literal text, each as its own write; the time of the last one."""
        when = 0
        for key in keys:
            os.write(self.fd, KEYS.get(key, key).encode())
            when = time.time_ns()
            time.sleep(0.05)
        return when

    def is_alive(self) -> bool:
        if self.status is None:
            try:
                pid, status = os.waitpid(self.pid, os.WNOHANG)
            except ChildProcessError:
                pid, status = self.pid, 0
            self.status = status if pid else None
        return self.status is None

    def wait_end(self, timeout: float) -> bool:
        end = time.monotonic() + timeout
        while self.is_alive() and time.monotonic() < end:
            time.sleep(0.02)
        return not self.is_alive()

    def close(self) -> None:
        if self.is_alive():
            os.kill(self.pid, signal.SIGKILL)
            self.wait_end(2)
        if self.closing.is_set():
            return
        # The reader ends first. The system gives the number of a closed file to the
        # next one that is opened, and the reader would go on and take its data.
        self.closing.set()
        self.reader.join()
        os.close(self.fd)
