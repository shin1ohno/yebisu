"""Exercise the fixture over an actual private PTY, never a live Herdr core."""

import fcntl
import hashlib
import json
import os
from pathlib import Path
import select
import shutil
import struct
import subprocess
import sys
import tempfile
import termios
import time
import unittest

SCRIPT = Path(__file__).with_name("history-fixture.py")


def wait_phase(path, phase, process, *, drain_fd=None, timeout=10):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if path.is_file():
            data = json.loads(path.read_text())
            if data.get("phase") == phase:
                return data
            if data.get("phase") == "failed":
                raise AssertionError(data)
        if process.poll() is not None:
            raise AssertionError(f"fixture exited {process.returncode}")
        if drain_fd is not None and select.select([drain_fd], [], [], 0)[0]:
            os.read(drain_fd, 65536)
        time.sleep(0.01)
    raise AssertionError(f"fixture did not reach {phase}")


def control(receipt, sequence, op, terminal=None):
    argv = [sys.executable, "-I", "-B", str(SCRIPT), "control", "--control-dir",
            str(receipt.with_suffix(".control")), "--run-id", "run-1",
            "--sequence", str(sequence), "--op", op]
    if terminal is not None:
        argv += ["--terminal", terminal]
    result = subprocess.run(argv, capture_output=True, text=True, timeout=10)
    if result.returncode:
        raise AssertionError(result.stderr)


class FixtureTests(unittest.TestCase):
    def test_lifetime_is_one_bound_across_all_control_phases(self):
        with tempfile.TemporaryDirectory() as root:
            master, slave = os.openpty()
            self.addCleanup(os.close, master)
            fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 120, 0, 0))
            receipt = Path(root) / "fixture.json"
            process = subprocess.Popen([sys.executable, "-I", "-B", str(SCRIPT), "run", "--run-id", "run-1",
                                        "--receipt", str(receipt), "--columns", "120", "--rows", "1", "--timeout", "3"],
                                       stdin=slave, stdout=slave, stderr=subprocess.PIPE, close_fds=True)
            os.close(slave)
            self.addCleanup(lambda: process.kill() if process.poll() is None else None)
            wait_phase(receipt, "waiting", process)
            time.sleep(0.75)
            control(receipt, 1, "init", "t1")
            wait_phase(receipt, "ready", process)
            time.sleep(0.75)
            control(receipt, 2, "fill")
            wait_phase(receipt, "idle", process, drain_fd=master)
            self.assertEqual(process.wait(timeout=2.2), 1)
            process.stderr.close()
            state = json.loads(receipt.read_text())
            self.assertEqual((state["phase"], state["error"]), ("failed", "fixture lifetime expired"))

    def test_lifetime_interrupts_a_blocked_pty_write(self):
        with tempfile.TemporaryDirectory() as root:
            master, slave = os.openpty()
            self.addCleanup(os.close, master)
            fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 120, 0, 0))
            receipt = Path(root) / "fixture.json"
            process = subprocess.Popen([sys.executable, "-I", "-B", str(SCRIPT), "run", "--run-id", "run-1",
                                        "--receipt", str(receipt), "--columns", "120", "--rows", "60000", "--timeout", "3"],
                                       stdin=slave, stdout=slave, stderr=subprocess.PIPE, close_fds=True)
            os.close(slave)
            self.addCleanup(lambda: process.kill() if process.poll() is None else None)
            wait_phase(receipt, "waiting", process)
            control(receipt, 1, "init", "t1")
            wait_phase(receipt, "ready", process)
            control(receipt, 2, "fill")
            wait_phase(receipt, "filling", process)
            self.assertEqual(process.wait(timeout=5), 1)
            process.stderr.close()
            state = json.loads(receipt.read_text())
            self.assertEqual((state["phase"], state["error"]), ("failed", "fixture lifetime expired"))

    def test_disposable_pty_input_is_scoped_bounded_and_hashed(self):
        with tempfile.TemporaryDirectory() as root:
            master, slave = os.openpty()
            self.addCleanup(os.close, master)
            fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 120, 0, 0))
            receipt = Path(root) / "fixture.json"
            process = subprocess.Popen([sys.executable, "-I", "-B", str(SCRIPT), "run", "--run-id", "run-1",
                                        "--receipt", str(receipt), "--columns", "120", "--rows", "1"],
                                       stdin=slave, stdout=slave, stderr=subprocess.PIPE, close_fds=True)
            os.close(slave)
            self.addCleanup(lambda: process.kill() if process.poll() is None else None)
            wait_phase(receipt, "waiting", process)
            control(receipt, 1, "init", "t1")
            wait_phase(receipt, "ready", process)
            control(receipt, 2, "fill")
            self.assertTrue(select.select([master], [], [], 10)[0])
            os.read(master, 4096)
            wait_phase(receipt, "idle", process)
            for sequence, typed, non_ascii in ((3, "日本語".encode(), True), (4, b"keyboard", False)):
                control(receipt, sequence, "input")
                wait_phase(receipt, "waiting-input", process)
                os.write(master, typed)
                result = wait_phase(receipt, "input-observed", process)["input_observations"][-1]
                self.assertEqual(result, {"bytes":len(typed), "sha256":hashlib.sha256(typed).hexdigest(),
                                          "non_ascii":non_ascii})
                self.assertFalse(select.select([master], [], [], 0.05)[0], "input was echoed")
            control(receipt, 5, "stop")
            self.assertEqual(process.wait(timeout=10), 0)
            process.stderr.close()

    @unittest.skipUnless(shutil.which("vi"), "vi is unavailable")
    def test_live_editor_runs_in_owned_pty_and_stops_on_control(self):
        with tempfile.TemporaryDirectory() as root:
            master, slave = os.openpty()
            self.addCleanup(os.close, master)
            fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 120, 0, 0))
            receipt = Path(root) / "fixture.json"
            process = subprocess.Popen([sys.executable, "-I", "-B", str(SCRIPT), "run", "--run-id", "run-1",
                                        "--receipt", str(receipt), "--columns", "120", "--rows", "1"],
                                       stdin=slave, stdout=slave, stderr=subprocess.PIPE, close_fds=True,
                                       env={**os.environ, "TERM": "xterm-256color"})
            os.close(slave)
            self.addCleanup(lambda: process.kill() if process.poll() is None else None)
            wait_phase(receipt, "waiting", process)
            control(receipt, 1, "init", "t1")
            wait_phase(receipt, "ready", process)
            control(receipt, 2, "fill")
            self.assertTrue(select.select([master], [], [], 10)[0])
            self.assertTrue(os.read(master, 4096).startswith(b"t1:0000000"))
            wait_phase(receipt, "idle", process)
            control(receipt, 3, "editor")
            running = wait_phase(receipt, "editor", process)
            self.assertGreater(running["editor_pid"], 0)
            output = bytearray()
            deadline = time.monotonic() + 10
            while b"\x1b[?1049h" not in output and time.monotonic() < deadline:
                if select.select([master], [], [], .1)[0]: output.extend(os.read(master, 65536))
            self.assertIn(b"\x1b[?1049h", output)
            observed = wait_phase(receipt, "editor", process)
            deadline = time.monotonic() + 10
            while not observed.get("editor_alt_entry") and time.monotonic() < deadline:
                time.sleep(.01)
                observed = json.loads(receipt.read_text())
            self.assertTrue(observed["editor_alt_entry"])
            self.assertEqual(observed["editor_alt_entry_hex"], b"\x1b[?1049h".hex())
            self.assertEqual((observed["run_id"], observed["terminal"]), ("run-1", "t1"))
            os.write(master, b"iowned-editor\x1b")
            displayed = bytearray()
            deadline = time.monotonic() + 10
            while b"owned-editor" not in displayed and time.monotonic() < deadline:
                if select.select([master], [], [], .1)[0]: displayed.extend(os.read(master, 65536))
            self.assertIn(b"owned-editor", displayed)
            control(receipt, 4, "stop-editor")
            stopped = wait_phase(receipt, "editor-stopped", process, drain_fd=master, timeout=20)
            self.assertIsInstance(stopped["editor_exit"], int)
            self.assertTrue(stopped["editor_alt_entry"])
            self.assertEqual(stopped["editor_alt_entry_hex"], b"\x1b[?1049h".hex())
            self.assertEqual(json.loads(receipt.with_suffix(".editor.json").read_text()), stopped)
            with self.assertRaises(ProcessLookupError): os.kill(running["editor_pid"], 0)
            control(receipt, 5, "stop")
            self.assertEqual(process.wait(timeout=10), 0)
            self.assertEqual(json.loads(receipt.with_suffix(".editor.json").read_text())["phase"], "editor-stopped")
            process.stderr.close()

    def test_wrong_run_and_control_timeout_fail_without_terminal_output(self):
        for case in ("wrong-run", "unknown", "timeout"):
            # Only `timeout` waits for the lifetime to end; the others end when
            # their command arrives, which a slow machine may delay.
            lifetime = "1" if case == "timeout" else "30"
            with self.subTest(case=case), tempfile.TemporaryDirectory() as root:
                master, slave = os.openpty()
                self.addCleanup(os.close, master)
                fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 120, 0, 0))
                receipt = Path(root) / "fixture.json"
                process = subprocess.Popen([sys.executable, "-I", "-B", str(SCRIPT), "run",
                                            "--run-id", "run-1", "--receipt", str(receipt),
                                            "--columns", "120", "--rows", "8", "--timeout", lifetime],
                                           stdin=slave, stdout=slave, stderr=subprocess.PIPE, close_fds=True)
                os.close(slave)
                self.addCleanup(lambda p=process: p.kill() if p.poll() is None else None)
                wait_phase(receipt, "waiting", process)
                if case == "wrong-run":
                    result = subprocess.run([sys.executable, "-I", "-B", str(SCRIPT), "control",
                                             "--control-dir", str(receipt.with_suffix(".control")),
                                             "--run-id", "other-run", "--sequence", "1",
                                             "--op", "init", "--terminal", "t1"],
                                            capture_output=True, text=True, timeout=10)
                    self.assertEqual(result.returncode, 0, result.stderr)
                elif case == "unknown":
                    directory = receipt.with_suffix(".control")
                    temporary = directory / ".tmp-test"
                    temporary.write_text(json.dumps({"run_id": "run-1", "sequence": 1,
                                                     "op": "unknown", "terminal": "t1"}))
                    temporary.replace(directory / "command-00000001.json")
                self.assertNotEqual(process.wait(timeout=int(lifetime) + 10), 0)
                failure = json.loads(receipt.read_text())
                self.assertEqual(failure["phase"], "failed")
                if case == "timeout":
                    self.assertIn(failure["error"], ("fixture lifetime expired", "control command timed out"))
                else:
                    message = {"wrong-run": "another run", "unknown": "invalid terminal"}[case]
                    self.assertIn(message, failure["error"])
                self.assertEqual(failure["emitted"], 0)
                process.stderr.close()

    def test_full_60000_row_fill_has_no_wrap_or_final_newline(self):
        with tempfile.TemporaryDirectory() as root:
            master, slave = os.openpty()
            self.addCleanup(os.close, master)
            fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 200, 0, 0))
            receipt = Path(root) / "fixture.json"
            process = subprocess.Popen([sys.executable, "-I", "-B", str(SCRIPT), "run", "--run-id", "run-1", "--receipt", str(receipt),
                                        "--columns", "200"], stdin=slave, stdout=slave,
                                       stderr=subprocess.PIPE, close_fds=True)
            os.close(slave)
            self.addCleanup(lambda: process.kill() if process.poll() is None else None)
            wait_phase(receipt, "waiting", process)
            control(receipt, 1, "init", "t7")
            wait_phase(receipt, "ready", process)
            control(receipt, 2, "fill")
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
            control(receipt, 3, "stop")
            self.assertEqual(process.wait(timeout=10), 0)
            process.stderr.close()

    def test_exact_silent_pty_output_and_retained_geometry(self):
        for columns, live_rows in ((120, 24), (200, 40)):
            with self.subTest(columns=columns), tempfile.TemporaryDirectory() as root:
                master, slave = os.openpty()
                self.addCleanup(os.close, master)
                fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", live_rows, columns, 0, 0))
                receipt = Path(root) / "fixture.json"
                process = subprocess.Popen([sys.executable, "-I", "-B", str(SCRIPT), "run", "--run-id", "run-1",
                                            "--receipt", str(receipt), "--columns", str(columns),
                                            "--rows", "8"], stdin=slave, stdout=slave,
                                           stderr=subprocess.PIPE, close_fds=True)
                os.close(slave)
                self.addCleanup(lambda p=process: p.kill() if p.poll() is None else None)
                wait_phase(receipt, "waiting", process)
                self.assertFalse(select.select([master], [], [], 0.05)[0], "fixture printed before attachment")
                control(receipt, 1, "init", "box/t7")
                ready = wait_phase(receipt, "ready", process)
                self.assertEqual((ready["columns"], ready["live_rows"]), (columns, live_rows))
                control(receipt, 2, "fill")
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
                control(receipt, 3, "stop")
                self.assertEqual(process.wait(timeout=10), 0, process.stderr.read().decode())
                process.stderr.close()

    def test_mismatched_pty_width_fails_without_printing_rows(self):
        with tempfile.TemporaryDirectory() as root:
            master, slave = os.openpty()
            self.addCleanup(os.close, master)
            fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 120, 0, 0))
            receipt = Path(root) / "fixture.json"
            process = subprocess.Popen([sys.executable, "-I", "-B", str(SCRIPT), "run", "--run-id", "run-1", "--receipt", str(receipt),
                                        "--columns", "200", "--rows", "8"], stdin=slave, stdout=slave,
                                       stderr=subprocess.PIPE, close_fds=True)
            os.close(slave)
            self.addCleanup(lambda: process.kill() if process.poll() is None else None)
            wait_phase(receipt, "waiting", process)
            control(receipt, 1, "init", "t1")
            self.assertNotEqual(process.wait(timeout=10), 0)
            self.assertIn("columns differ", json.loads(receipt.read_text())["error"])
            process.stderr.close()
