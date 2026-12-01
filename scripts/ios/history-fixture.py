#!/usr/bin/env python3
"""Silent PTY fixture and bounded host-side control for an owned run."""

import argparse
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import select
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import termios
import time


RUN_ID = re.compile(r"[A-Za-z0-9_-]{1,64}\Z")


class FixtureExpired(Exception):
    """The absolute fixture lifetime elapsed."""


def geometry():
    rows, columns, _, _ = struct.unpack("HHHH", fcntl.ioctl(sys.stdin.fileno(), termios.TIOCGWINSZ, b"\0" * 8))
    if not rows or not columns:
        raise ValueError("PTY reported empty geometry")
    return columns, rows


def atomic_receipt(path, receipt):
    fd, temporary = tempfile.mkstemp(prefix=".fixture-", dir=path.parent)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as stream:
            json.dump(receipt, stream, sort_keys=True)
            stream.write("\n")
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(temporary, path)
    finally:
        if os.path.exists(temporary):
            os.unlink(temporary)


def wait_command(directory, run_id, sequence, timeout):
    expected = f"command-{sequence:08d}.json"
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        entries = [path for path in directory.iterdir() if not path.name.startswith(".tmp-")]
        if any(path.name != expected or not path.is_file() or path.is_symlink() for path in entries):
            raise ValueError("unknown or out-of-order control file")
        if entries:
            path = entries[0]
            if path.stat().st_size > 4096:
                raise ValueError("control command too long")
            value = json.loads(path.read_text(encoding="utf-8"))
            path.unlink()
            if (not isinstance(value, dict) or value.get("run_id") != run_id
                    or type(value.get("sequence")) is not int or value["sequence"] != sequence):
                raise ValueError("control command belongs to another run or sequence")
            return value
        time.sleep(0.05)
    raise ValueError("control command timed out")


def publish_control(directory, run_id, sequence, op, terminal=None):
    directory = Path(directory).resolve(strict=True)
    if not directory.is_dir() or not RUN_ID.fullmatch(run_id) or not 1 <= sequence <= 99999999:
        raise ValueError("invalid control destination or identity")
    if op not in ("init", "fill", "editor", "stop-editor", "input", "stop") or (op == "init") != (terminal is not None):
        raise ValueError("invalid control operation")
    value = {"run_id": run_id, "sequence": sequence, "op": op}
    if terminal is not None:
        value["terminal"] = terminal
    fd, temporary = tempfile.mkstemp(prefix=".tmp-", dir=directory)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as stream:
            json.dump(value, stream, sort_keys=True)
            stream.write("\n")
            stream.flush()
            os.fsync(stream.fileno())
        os.link(temporary, directory / f"command-{sequence:08d}.json")
    finally:
        if os.path.exists(temporary):
            os.unlink(temporary)


def write_all(data):
    view = memoryview(data)
    while view:
        count = os.write(sys.stdout.fileno(), view)
        if count <= 0:
            raise OSError("PTY write made no progress")
        view = view[count:]


def observe_input(timeout):
    """Retain bounded facts about a fresh input burst without requiring Return."""
    descriptor = sys.stdin.fileno()
    deadline = time.monotonic() + timeout
    received = bytearray()
    quiet_since = None
    while time.monotonic() < deadline:
        now = time.monotonic()
        if quiet_since is not None and now - quiet_since >= 2:
            text = received.decode("utf-8")
            return {"bytes": len(received), "sha256": hashlib.sha256(received).hexdigest(),
                    "non_ascii": any(ord(char) > 127 for char in text)}
        ready, _, _ = select.select([descriptor], [], [], max(0, min(0.25, deadline - now)))
        if ready:
            chunk = os.read(descriptor, 4097 - len(received))
            if not chunk:
                raise ValueError("fixture input stream closed")
            received.extend(chunk)
            if len(received) > 4096:
                raise ValueError("fixture input exceeds limit")
            quiet_since = time.monotonic()
    raise ValueError("fixture input timed out before a complete burst")


def relay_editor(editor, receipt_path, receipt, control_dir, run_id, sequence, timeout):
    """Relay one owned editor PTY and retain its actual alternate-screen entry."""
    editor_receipt = receipt_path.with_suffix(".editor.json")
    if editor_receipt.exists():
        raise ValueError("refuse to reuse editor evidence")
    master, slave = os.openpty()
    process = None
    outer = sys.stdin.fileno()
    old_attrs = termios.tcgetattr(outer)
    raw_attrs = termios.tcgetattr(outer)
    raw_attrs[3] &= ~(termios.ICANON | termios.ISIG)
    raw_attrs[6][termios.VMIN] = 1
    raw_attrs[6][termios.VTIME] = 0
    markers = (b"\x1b[?1049h", b"\x1b[?1047h", b"\x1b[?47h")
    tail = b""
    try:
        cols, rows = geometry()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
        termios.tcsetattr(outer, termios.TCSANOW, raw_attrs)
        process = subprocess.Popen([editor, "-u", "NONE", "-i", "NONE", "-n", "-N"],
                                   stdin=slave, stdout=slave, stderr=slave, close_fds=True)
        os.close(slave)
        slave = None
        receipt.update(phase="editor", editor_pid=process.pid, editor=editor, editor_alt_entry=False)
        atomic_receipt(receipt_path, receipt)
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if process.poll() is not None:
                raise ValueError("live editor exited before the stop command")
            entries = [path for path in control_dir.iterdir() if not path.name.startswith(".tmp-")]
            if entries:
                item = wait_command(control_dir, run_id, sequence, 1)
                if set(item) != {"run_id", "sequence", "op"} or item.get("op") != "stop-editor":
                    raise ValueError("expected stop-editor command")
                process.terminate()
                break
            ready, _, _ = select.select([outer, master], [], [], 0.05)
            if master in ready:
                data = os.read(master, 65536)
                if not data:
                    raise ValueError("live editor output closed")
                write_all(data)
                candidate = tail + data
                if not receipt["editor_alt_entry"]:
                    matched = next((marker for marker in markers if marker in candidate), None)
                    if matched is not None:
                        receipt.update(editor_alt_entry=True, editor_alt_entry_hex=matched.hex())
                        atomic_receipt(receipt_path, receipt)
                tail = candidate[-16:]
            if outer in ready:
                data = os.read(outer, 65536)
                if not data:
                    raise ValueError("fixture input stream closed")
                view = memoryview(data)
                while view:
                    count = os.write(master, view)
                    if count <= 0:
                        raise OSError("editor PTY write made no progress")
                    view = view[count:]
        else:
            raise ValueError("editor control timed out")
        deadline = time.monotonic() + 10
        while process.poll() is None and time.monotonic() < deadline:
            ready, _, _ = select.select([master], [], [], 0.05)
            if ready:
                try:
                    data = os.read(master, 65536)
                except OSError:
                    data = b""
                if data:
                    write_all(data)
        if process.poll() is None:
            raise ValueError("owned editor did not exit")
        receipt.update(phase="editor-stopped", editor_exit=process.returncode)
        with editor_receipt.open("x", encoding="utf-8") as stream:
            json.dump(receipt, stream, sort_keys=True)
            stream.write("\n")
            stream.flush()
            os.fsync(stream.fileno())
        atomic_receipt(receipt_path, receipt)
    finally:
        if process is not None and process.poll() is None:
            process.kill()
            process.wait(timeout=10)
        if slave is not None:
            os.close(slave)
        os.close(master)
        termios.tcsetattr(outer, termios.TCSANOW, old_attrs)


def run(receipt_path, run_id, columns, rows, timeout, parking):
    if not RUN_ID.fullmatch(run_id) or columns < 16 or columns > 200 or rows < 1 or rows > 60000:
        raise ValueError("fixture identity or dimensions are invalid")
    if timeout < 1 or timeout > 14400:
        raise ValueError("fixture control timeout is out of range")
    if signal.getitimer(signal.ITIMER_REAL) != (0.0, 0.0):
        raise ValueError("fixture already has a lifetime timer")
    def expired(_signal, _frame):
        raise FixtureExpired("fixture lifetime expired")
    previous = signal.signal(signal.SIGALRM, expired)
    signal.setitimer(signal.ITIMER_REAL, timeout)
    try:
        return run_bounded(receipt_path, run_id, columns, rows, timeout, parking)
    finally:
        signal.setitimer(signal.ITIMER_REAL, 0)
        signal.signal(signal.SIGALRM, previous)


def run_bounded(receipt_path, run_id, columns, rows, timeout, parking):
    receipt_path = Path(receipt_path)
    control_dir = receipt_path.with_suffix(".control")
    if not receipt_path.is_absolute() or receipt_path.exists() or control_dir.exists():
        raise ValueError("fixture receipt and control directory must be new absolute paths")
    attrs = termios.tcgetattr(sys.stdin.fileno())
    attrs[3] &= ~(termios.ECHO | termios.ECHONL)
    attrs[1] &= ~termios.OPOST
    termios.tcsetattr(sys.stdin.fileno(), termios.TCSANOW, attrs)
    control_dir.mkdir(mode=0o700)
    actual_columns, live_rows = geometry()
    receipt = {"run_id": run_id, "phase": "waiting", "emitted": 0, "error": None,
               "columns": actual_columns, "live_rows": live_rows, "control_dir": str(control_dir)}
    atomic_receipt(receipt_path, receipt)
    try:
        init = wait_command(control_dir, run_id, 1, timeout)
        terminal = init.get("terminal")
        if (set(init) != {"run_id", "sequence", "op", "terminal"} or init.get("op") != "init"
                or not isinstance(terminal, str) or not re.fullmatch(r"[!-~]{1,256}", terminal)):
            raise ValueError("invalid terminal identity handshake")
        if len(terminal.encode("ascii")) + 1 + 7 > columns - 1:
            raise ValueError("terminal prefix exceeds the fixture width")
        actual_columns, live_rows = geometry()
        if actual_columns != columns:
            raise ValueError("PTY columns differ from requested geometry")
        receipt.update(phase="parked" if parking else "ready", terminal=terminal,
                       columns=actual_columns, live_rows=live_rows)
        atomic_receipt(receipt_path, receipt)
        item = wait_command(control_dir, run_id, 2, timeout)
        if parking:
            if set(item) != {"run_id", "sequence", "op"} or item.get("op") != "stop":
                raise ValueError("unexpected parking control")
        else:
            if set(item) != {"run_id", "sequence", "op"} or item.get("op") != "fill":
                raise ValueError("expected fill command")
            if geometry() != (actual_columns, live_rows):
                raise ValueError("PTY geometry changed before fill")
            receipt["phase"] = "filling"
            atomic_receipt(receipt_path, receipt)
            for ordinal in range(rows):
                marker = f"{terminal}:{ordinal:07d}".encode("ascii")
                line = marker.ljust(columns - 1, b" ")
                write_all(line if ordinal == rows - 1 else line + b"\r\n")
            if geometry() != (actual_columns, live_rows):
                raise ValueError("PTY geometry changed during fill")
            receipt.update(phase="idle", emitted=rows, first=0, last=rows - 1)
            atomic_receipt(receipt_path, receipt)
            sequence = 3
            item = wait_command(control_dir, run_id, sequence, timeout)
            while item.get("op") in ("editor", "input"):
                if set(item) != {"run_id", "sequence", "op"}:
                    raise ValueError("unexpected input after fill")
                if item["op"] == "input":
                    if len(receipt.get("input_observations", [])) >= 2:
                        raise ValueError("too many physical input observations")
                    termios.tcflush(sys.stdin.fileno(), termios.TCIFLUSH)
                    old_attrs = termios.tcgetattr(sys.stdin.fileno())
                    raw_attrs = termios.tcgetattr(sys.stdin.fileno())
                    raw_attrs[3] &= ~termios.ICANON
                    raw_attrs[6][termios.VMIN] = 1
                    raw_attrs[6][termios.VTIME] = 0
                    termios.tcsetattr(sys.stdin.fileno(), termios.TCSANOW, raw_attrs)
                    try:
                        receipt["phase"] = "waiting-input"
                        atomic_receipt(receipt_path, receipt)
                        observation = observe_input(timeout)
                    finally:
                        termios.tcsetattr(sys.stdin.fileno(), termios.TCSANOW, old_attrs)
                    receipt.setdefault("input_observations", []).append(observation)
                    receipt["phase"] = "input-observed"
                    atomic_receipt(receipt_path, receipt)
                    sequence += 1
                    item = wait_command(control_dir, run_id, sequence, timeout)
                    continue
                editor = shutil.which("vi")
                if editor is None:
                    raise ValueError("vi is unavailable for the live editor check")
                version = subprocess.run([editor, "--version"], capture_output=True, text=True, timeout=5, check=False)
                if version.returncode != 0 or not version.stdout.startswith("VIM - Vi IMproved"):
                    raise ValueError("the available vi does not support the isolated Vim arguments")
                sequence += 1
                relay_editor(editor, receipt_path, receipt, control_dir, run_id, sequence, timeout)
                sequence += 1
                item = wait_command(control_dir, run_id, sequence, timeout)
            if set(item) != {"run_id", "sequence", "op"} or item.get("op") != "stop":
                raise ValueError("unexpected input after fill")
        receipt["phase"] = "stopped"
        atomic_receipt(receipt_path, receipt)
        return 0
    except (OSError, ValueError, FixtureExpired, json.JSONDecodeError, subprocess.SubprocessError) as error:
        receipt.update(phase="failed", error=str(error))
        atomic_receipt(receipt_path, receipt)
        return 1


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    fixture = commands.add_parser("run")
    fixture.add_argument("--receipt", required=True, type=Path)
    fixture.add_argument("--run-id", required=True)
    fixture.add_argument("--columns", required=True, type=int)
    fixture.add_argument("--rows", type=int, default=60000)
    fixture.add_argument("--timeout", type=int, default=3600)
    fixture.add_argument("--parking", action="store_true")
    control = commands.add_parser("control")
    control.add_argument("--control-dir", required=True, type=Path)
    control.add_argument("--run-id", required=True)
    control.add_argument("--sequence", required=True, type=int)
    control.add_argument("--op", required=True, choices=("init", "fill", "editor", "stop-editor", "input", "stop"))
    control.add_argument("--terminal")
    args = parser.parse_args()
    try:
        if args.command == "control":
            publish_control(args.control_dir, args.run_id, args.sequence, args.op, args.terminal)
            return 0
        return run(args.receipt, args.run_id, args.columns, args.rows, args.timeout, args.parking)
    except (OSError, ValueError, FixtureExpired) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
