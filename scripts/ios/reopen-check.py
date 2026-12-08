#!/usr/bin/env python3
"""Closes yebisu's window in the Simulator and opens it again, twice, as a Mac does.

  just ios-reopen
  reopen-check.py [--app PATH] [--out DIR]

On a Mac the red button closes the window and leaves the process running, and a click on the Dock
icon then connects a new scene. iPadOS ends the process instead, so reopen-replay.m, loaded into
the unmodified Simulator app, tells the app's scene delegate what a Mac would. The app runs with
the mock Herdr 2 core. Pass, after the launch and after each of the two reopens:

- one more window opened, in the same process, and it shows a connected terminal (qa.state);
- one typed letter reached the mock core, once, in the same terminal;
- one view answered each lifecycle phase and attached the terminal once, so the view of the closed
  window is gone.

--app takes a bundle that scripts/ios/bundle.sh built instead of building one. $HERDR_IOS_SIMULATOR
names the Simulator. A replay proves neither the Mac's own events nor Ctrl, Cmd or IME input:
docs/mac-check.md has the check for those.
"""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

_live_spec = importlib.util.spec_from_file_location("live_jsonl", Path(__file__).with_name("live_jsonl.py"))
live_jsonl = importlib.util.module_from_spec(_live_spec)
_live_spec.loader.exec_module(live_jsonl)

ROOT = Path(__file__).resolve().parents[2]
BUNDLE = "com.shin1ohno.yebisu"
OPENED = "yebisu GPUI window opened"
# One letter for the launch and one for each reopen.
LETTERS = "qxz"
# What each living view records; iPadOS may add a short Inactive, Active pair of its own.
VISITS = ["Foreground"] + ["Background", "Foreground"] * (len(LETTERS) - 1)
ENVIRONMENT = {
    "YEBISU_CORE_QA": "1",  # the mock core
    "YEBISU_QA_AX": "1",  # qa.state
    "YEBISU_SMOKE_OBSERVE": "1",  # app-stderr.log and p0-smoke.jsonl
    "YEBISU_AGENT_MENU_QA": "1",  # agent-menu-core.jsonl: the core's requests
}
STDERR, RECORDS, WIRE, CORE = "app-stderr.log", "p0-smoke.jsonl", "p9-core-wire.jsonl", "agent-menu-core.jsonl"


def ready(state):
    """Whether qa.state shows a connected terminal that takes input."""
    return (state.get("screen") == "terminal" and state.get("connected") is True and state.get("active") is True
            and state.get("surface") is not None and state.get("input_pane") is not None)


def letters_typed(wire):
    """Where each letter of LETTERS arrived: {letter: [terminal, ...]}, one entry per arrival."""
    found = {letter: [] for letter in LETTERS}
    for record in wire:
        for byte in record.get("bytes") or []:
            if chr(byte) in found:
                found[chr(byte)].append(record.get("terminal"))
    return found


def problems(stderr, records, wire, core):
    """What the app's files say against a pass, after the launch and every reopen."""
    found = []
    opened = stderr.count(OPENED)
    if opened != len(LETTERS):
        found.append("%d windows opened, expected %d" % (opened, len(LETTERS)))
    typed = letters_typed(wire)
    terminals = {terminal for arrivals in typed.values() for terminal in arrivals}
    if any(len(arrivals) != 1 for arrivals in typed.values()) or len(terminals) != 1:
        found.append("each letter must arrive once in one terminal: %s" % json.dumps(typed))
    phases = [record.get("phase") for record in records if record.get("kind") == "lifecycle"]
    twice = any(phase == after for phase, after in zip(phases, phases[1:]))
    if twice or [phase for phase in phases if phase in VISITS] != VISITS:
        found.append("one view must answer each lifecycle phase: %s" % json.dumps(phases))
    attached = [record.get("terminal") for record in core if record.get("method") == "terminal.attach"]
    for terminal in sorted(map(str, terminals)):
        if attached.count(terminal) != len(LETTERS):
            found.append("%s attached %d times, expected %d" % (terminal, attached.count(terminal), len(LETTERS)))
    return found


def jsonl(path):
    """The complete records of a file the app may still be writing; none without a file."""
    return live_jsonl.read_records(path) if path.exists() else []


def output(*command):
    return subprocess.run(command, check=True, text=True, stdout=subprocess.PIPE).stdout.strip()


class App:
    """The app on the Simulator with the replay library loaded."""

    def __init__(self, device, documents, commands):
        self.device, self.documents, self.commands = device, documents, commands

    def ask(self, command):
        answer = self.commands / (command + ".done")
        answer.unlink(missing_ok=True)
        (self.commands / (command + ".command")).touch()
        self.until(answer.exists, 10, "the app did not answer %r" % command)
        return answer.read_text()

    def state(self):
        return json.loads(self.ask("state") or "{}")

    def until(self, done, seconds, failure):
        deadline = time.monotonic() + seconds
        while not (result := done()):
            if time.monotonic() > deadline:
                raise RuntimeError(failure() if callable(failure) else failure)
            time.sleep(0.1)
        return result

    def opened(self):
        path = self.documents / STDERR
        return path.read_text().count(OPENED) if path.exists() else 0

    def not_ready(self, step):
        state = self.state()
        shown = {key: state.get(key) for key in ("screen", "connected", "active", "surface", "input_pane")}
        return "%s: %s; windows opened so far: %d" % (
            step, "not a connected terminal: %s" % json.dumps(shown) if state else "no window is shown", self.opened())

    def use(self, step, letter):
        """Waits for a connected terminal, types the letter and returns the process that shows it."""
        self.until(lambda: ready(self.state()), 20, lambda: self.not_ready(step))
        # The text input becomes first responder shortly after the terminal shows; only "ok" typed.
        self.until(lambda: self.ask("type-" + letter) == "ok", 10,
                   lambda: "%s: no text input has the focus: %s" % (step, self.ask("type-" + letter)))
        self.until(lambda: letters_typed(jsonl(self.documents / WIRE))[letter], 10,
                   "%s: the typed %r did not reach the mock core" % (step, letter))
        time.sleep(1)  # room for a second arrival
        pid = self.state().get("launch")
        print("REOPEN %s: connected in process %s; %r reached the mock core" % (step, pid, letter), flush=True)
        return pid


def check(app, screenshot):
    pids = [app.use("launch", LETTERS[0])]
    screenshot("launch")
    for number, letter in enumerate(LETTERS[1:], 1):
        step = "reopen-%d" % number
        for command in ("close", "open"):
            if (answer := app.ask(command)) != "ok":
                raise RuntimeError("%s: %s: %s" % (step, command, answer))
            if command == "close":
                app.until(lambda: not app.state(), 10, step + ": the closed window is still shown")
        try:
            pids.append(app.use(step, letter))
        finally:
            screenshot(step)
    if len(set(pids)) != 1:
        raise RuntimeError("the process changed: %s" % pids)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--app", type=Path, help="an app bundle to run instead of building one")
    parser.add_argument("--out", type=Path, default=ROOT / "target/ios-reopen" / time.strftime("%Y%m%d-%H%M%S"))
    args = parser.parse_args()
    out = args.out.resolve()
    commands = out / "commands"
    commands.mkdir(parents=True)
    bundle = args.app or output("bash", str(ROOT / "scripts/ios/bundle.sh"), "--package", "yebisu", "--bin", "yebisu").splitlines()[-1]
    library = out / "reopen-replay.dylib"
    output("xcrun", "--sdk", "iphonesimulator", "clang", "-fobjc-arc", "-dynamiclib", "-target", "arm64-apple-ios26.0-simulator",
           "-framework", "UIKit", "-framework", "Foundation", str(ROOT / "scripts/ios/reopen-replay.m"), "-o", str(library))
    device = output("bash", "-c", 'source "$1"; ios_sim_boot "$HERDR_IOS_SIMULATOR"', "-", str(ROOT / "scripts/ios/lib.sh"))
    terminate = ["xcrun", "simctl", "terminate", device, BUNDLE]
    subprocess.run(terminate, capture_output=True)
    output("xcrun", "simctl", "install", device, str(bundle))
    documents = Path(output("xcrun", "simctl", "get_app_container", device, BUNDLE, "data")) / "Documents"
    files = [documents / name for name in (STDERR, RECORDS, WIRE, CORE)]
    for path in files:
        path.unlink(missing_ok=True)
    environment = {**ENVIRONMENT, "DYLD_INSERT_LIBRARIES": str(library), "REOPEN_REPLAY_DIR": str(commands)}
    subprocess.run(["xcrun", "simctl", "launch", device, BUNDLE], check=True,
                   env={**os.environ, **{"SIMCTL_CHILD_" + key: value for key, value in environment.items()}})

    def screenshot(name):
        subprocess.run(["xcrun", "simctl", "io", device, "screenshot", str(out / (name + ".png"))], capture_output=True)

    failures = []
    try:
        check(App(device, documents, commands), screenshot)
    except RuntimeError as error:
        failures.append(str(error))
    finally:
        # The app's files are read and copied only after it stopped.
        subprocess.run(terminate, capture_output=True)
        for path in files:
            if path.exists():
                shutil.copy(path, out)
    if not failures:
        failures = problems((out / STDERR).read_text(), *(jsonl(out / name) for name in (RECORDS, WIRE, CORE)))
    for failure in failures:
        print("REOPEN FAIL", failure, flush=True)
    print("REOPEN %s %s" % ("FAIL" if failures else "PASS", out), flush=True)
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
