"""Exercise the fixture over an actual private PTY, never a live Herdr core."""

import fcntl
import json
import os
from pathlib import Path
import select
import struct
import subprocess
import sys
import tempfile
import termios
import time
import unittest

SCRIPT = Path(__file__).with_name("history-fixture.py")


def wait_phase(path, phase, process):
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        if path.is_file():
            data = json.loads(path.read_text())
            if data.get("phase") == phase:
                return data
            if data.get("phase") == "failed":
                raise AssertionError(data)
        if process.poll() is not None:
            raise AssertionError(f"fixture exited {process.returncode}")
        time.sleep(0.01)
    raise AssertionError(f"fixture did not reach {phase}")


class FixtureTests(unittest.TestCase):
    def test_full_60000_row_fill_has_no_wrap_or_final_newline(self):
        with tempfile.TemporaryDirectory() as root:
            master, slave = os.openpty()
            self.addCleanup(os.close, master)
            fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 200, 0, 0))
            receipt = Path(root) / "fixture.json"
            process = subprocess.Popen([sys.executable, "-I", "-B", str(SCRIPT), "--receipt", str(receipt),
                                        "--columns", "200"], stdin=slave, stdout=slave,
                                       stderr=subprocess.PIPE, close_fds=True)
            os.close(slave)
            self.addCleanup(lambda: process.kill() if process.poll() is None else None)
            wait_phase(receipt, "waiting", process)
            os.write(master, b'{"op":"init","terminal":"t7"}\n')
            wait_phase(receipt, "ready", process)
            os.write(master, b'{"op":"fill"}\n')
            expected_length = 60000 * 199 + 59999 * 2
            output = bytearray()
            deadline = time.monotonic() + 60
            while len(output) < expected_length and time.monotonic() < deadline:
                if select.select([master], [], [], 0.1)[0]:
                    output.extend(os.read(master, 65536))
            self.assertEqual(len(output), expected_length)
            lines = bytes(output).split(b"\r\n")
            self.assertEqual(len(lines), 60000)
            for ordinal, line in enumerate(lines):
                self.assertEqual(line, f"t7:{ordinal:07d}".encode().ljust(199, b" "))
            completed = wait_phase(receipt, "idle", process)
            self.assertEqual((completed["emitted"], completed["live_rows"]), (60000, 40))
            os.write(master, b'{"op":"stop"}\n')
            self.assertEqual(process.wait(timeout=10), 0)
            process.stderr.close()

    def test_exact_silent_pty_output_and_retained_geometry(self):
        for columns, live_rows in ((120, 24), (200, 40)):
            with self.subTest(columns=columns), tempfile.TemporaryDirectory() as root:
                master, slave = os.openpty()
                self.addCleanup(os.close, master)
                fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", live_rows, columns, 0, 0))
                receipt = Path(root) / "fixture.json"
                process = subprocess.Popen([sys.executable, "-I", "-B", str(SCRIPT),
                                            "--receipt", str(receipt), "--columns", str(columns),
                                            "--rows", "8"], stdin=slave, stdout=slave,
                                           stderr=subprocess.PIPE, close_fds=True)
                os.close(slave)
                self.addCleanup(lambda p=process: p.kill() if p.poll() is None else None)
                wait_phase(receipt, "waiting", process)
                self.assertFalse(select.select([master], [], [], 0.05)[0], "fixture printed before attachment")
                os.write(master, b'{"op":"init","terminal":"box/t7"}\n')
                ready = wait_phase(receipt, "ready", process)
                self.assertEqual((ready["columns"], ready["live_rows"]), (columns, live_rows))
                os.write(master, b'{"op":"fill"}\n')
                expected = b"\r\n".join(f"box/t7:{i:07d}".encode().ljust(columns - 1, b" ") for i in range(8))
                output = bytearray()
                deadline = time.monotonic() + 10
                while len(output) < len(expected) and time.monotonic() < deadline:
                    if select.select([master], [], [], 0.1)[0]:
                        output.extend(os.read(master, 65536))
                self.assertEqual(bytes(output), expected)
                result = wait_phase(receipt, "idle", process)
                self.assertEqual((result["emitted"], result["first"], result["last"]), (8, 0, 7))
                self.assertFalse(select.select([master], [], [], 0.05)[0], "fixture printed after fill")
                os.write(master, b'{"op":"stop"}\n')
                self.assertEqual(process.wait(timeout=10), 0, process.stderr.read().decode())
                process.stderr.close()

    def test_mismatched_pty_width_fails_without_printing_rows(self):
        with tempfile.TemporaryDirectory() as root:
            master, slave = os.openpty()
            self.addCleanup(os.close, master)
            fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 120, 0, 0))
            receipt = Path(root) / "fixture.json"
            process = subprocess.Popen([sys.executable, "-I", "-B", str(SCRIPT), "--receipt", str(receipt),
                                        "--columns", "200", "--rows", "8"], stdin=slave, stdout=slave,
                                       stderr=subprocess.PIPE, close_fds=True)
            os.close(slave)
            self.addCleanup(lambda: process.kill() if process.poll() is None else None)
            wait_phase(receipt, "waiting", process)
            os.write(master, b'{"op":"init","terminal":"t1"}\n')
            self.assertNotEqual(process.wait(timeout=10), 0)
            self.assertIn("columns differ", json.loads(receipt.read_text())["error"])
            process.stderr.close()
