#!/usr/bin/env python3
"""The real app in an iPhone Simulator answers the real host program on this Mac.

    cargo build -p yebisu-bell
    python3 scripts/bell/phone_e2e.py --bell target/debug/yebisu-bell --work DIR

The script starts `yebisu-bell serve` in a directory of its own, pairs the app
with it through `yebisu-bell pair`, runs real `yebisu-bell hook claude` processes
as a pretended Claude Code, and leads the UI test HostTests, which answers their
questions in the app. What counts is what the hooks printed and the host record.

Instead of Apple a server on this machine takes the pushes, and `simctl push`
hands two of them to the Simulator. What appears then is written down only.

`--pretend` takes a small pretended app in place of the Simulator and runs on any
system: it checks everything but the app. DIR/results.json has the results,
DIR/screenshots what the Simulator showed. Exit code 1 when something was wrong.

Not covered: Face ID, Apple's push service, a locked phone, the widgets, a watch.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path
from typing import Any, Callable

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import phone_simulator as simulator  # noqa: E402
from phone_lab.cases import CASES, Unfinished, play  # noqa: E402
from phone_lab.desk import Desk  # noqa: E402
from phone_lab.host import PhoneHost  # noqa: E402
from phone_lab.pretend import PretendedApp  # noqa: E402

Json = dict[str, Any]
APP = "com.shin1ohno.yebisu.phone"
# What the app says, and what the system says about its notices and connections.
LOGGED = (f'subsystem == "{APP}" OR (process BEGINSWITH "YebisuPhone" AND (subsystem == "com.apple.UserNotifications" '
          'OR (subsystem == "com.apple.CFNetwork" AND messageType == error)))')
NAMES = [*CASES, "notices"]
# An app without a signature may not use the Keychain, where the keys of a pairing
# live. A Simulator takes one from nobody, with the app's own entitlements in it.
SIGNED = ("CODE_SIGNING_ALLOWED=YES", "CODE_SIGNING_REQUIRED=NO", "CODE_SIGN_STYLE=Manual", "CODE_SIGN_IDENTITY=-",
          "DEVELOPMENT_TEAM=", "PROVISIONING_PROFILE_SPECIFIER=")


def arguments(line: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bell", type=Path, required=True, help="the program yebisu-bell")
    parser.add_argument("--work", type=Path, required=True, help="where builds, pictures and results go")
    parser.add_argument("--pretend", action="store_true", help="a pretended app instead of the Simulator")
    parser.add_argument("--device", choices=("iphone", "ipad"), default="iphone")
    parser.add_argument("--cases", default=",".join(NAMES), help="comma-separated, of: " + ", ".join(NAMES))
    options = parser.parse_args(line)
    options.cases = [name for name in options.cases.split(",") if name]
    if unknown := [name for name in options.cases if name not in NAMES]:
        parser.error(f"unknown case {unknown[0]}")
    return options


def test_command(udid: str, work: Path, result: Path) -> list[str]:
    return ["xcodebuild", "test-without-building", "-project", str(simulator.PROJECT), "-scheme", "YebisuPhone",
            "-only-testing:YebisuPhoneUITests/HostTests", "-destination", f"id={udid}",
            "-derivedDataPath", str(work / "derived"), "-resultBundlePath", str(result), *SIGNED]


def test_environment(own: dict[str, str], desk: Path) -> dict[str, str]:
    """xcodebuild hands a variable with this prefix to the test, without the prefix."""
    return {**own, "TEST_RUNNER_YEBISU_DESK": str(desk)}


def settled(limit: float = 480, pause: float = 10, load: Callable[[], float] = lambda: os.getloadavg()[0]) -> bool:
    """Waits until the machine has digested the boot of a Simulator. For minutes
    after it a small command can take half a minute on the runner, and every time
    in the test would measure that."""
    end = time.monotonic() + limit
    while load() > 2 * (os.cpu_count() or 1):
        if time.monotonic() > end:
            return False
        time.sleep(pause)
    return True


class SimulatedApp:
    """The app under HostTests in one Simulator."""

    def __init__(self, kind: str, work: Path):
        self.work, self.result = work, work / "host.xcresult"
        listed = simulator.run("xcrun", "simctl", "list", "-j", "devices", "available",
                               capture_output=True, text=True, check=True)
        device = simulator.choose(json.loads(listed.stdout)["devices"], kind)
        if device is None:
            raise SystemExit("a Simulator is missing")
        print(kind, device["name"], device["udid"], flush=True)
        self.udid: str = device["udid"]
        self.child: subprocess.Popen[bytes] | None = None

    def prepare(self) -> None:
        simulator.run("xcodegen", "generate", "--quiet", "--spec", simulator.ROOT / "phone/project.yml", check=True)
        simulator.run("xcodebuild", "build-for-testing", "-project", simulator.PROJECT, "-scheme", "YebisuPhone",
                      "-destination", "generic/platform=iOS Simulator", "-derivedDataPath", self.work / "derived",
                      *SIGNED, "-quiet", limit=1800, check=True)
        simulator.boot(self.udid)
        print("settled" if settled() else "still busy", "after the boot", flush=True)

    def start(self, desk: Path) -> None:
        shutil.rmtree(self.result, ignore_errors=True)
        command = test_command(self.udid, self.work, self.result)
        print("+", " ".join(command), flush=True)
        self.child = subprocess.Popen(command, env=test_environment(dict(os.environ), desk))

    def is_alive(self) -> bool:
        return self.child is not None and self.child.poll() is None

    def deliver(self, payload: Json) -> bool:
        """Whether the system took the push. On a busy Mac the command can hang,
        which says nothing about the app."""
        path = self.work / f"push-{payload['push'][:8]}.json"
        path.write_text(json.dumps(payload), encoding="utf-8")
        try:
            return simulator.run("xcrun", "simctl", "push", self.udid, APP, path, limit=60).returncode == 0
        except subprocess.TimeoutExpired:
            return False

    def finish(self) -> list[str]:
        """Waits for the test's end and collects its pictures."""
        assert self.child is not None
        try:
            status = self.child.wait(300)
        except subprocess.TimeoutExpired:
            self.child.terminate()
            self.child.wait(60)
            status = -1
        shots, exported = self.work / "screenshots", self.work / "host-attachments"
        shots.mkdir(exist_ok=True)
        shutil.rmtree(exported, ignore_errors=True)
        simulator.run("xcrun", "xcresulttool", "export", "attachments", "--path", self.result, "--output-path", exported)
        manifest = exported / "manifest.json"
        if manifest.is_file():
            for source, name in simulator.pictures(json.loads(manifest.read_text())):
                shutil.copy(exported / source, shots / name)
        with open(self.work / "app.log", "wb") as log:
            # The Mac's own log has what its Simulators' processes say; inside the
            # Simulator `log` knows no user on the runner and shows nothing.
            simulator.run("log", "show", "--last", "30m", "--info", "--style", "compact", "--predicate", LOGGED,
                          stdout=log, limit=300)
        simulator.run("xcrun", "simctl", "shutdown", self.udid)
        return [] if status == 0 else [f"the UI test HostTests failed ({status})"]


class Pretended:
    """The same steps without a Simulator."""

    def __init__(self) -> None:
        self.app: PretendedApp | None = None

    def start(self, desk: Path) -> None:
        self.app = PretendedApp(desk)
        self.app.start()

    def is_alive(self) -> bool:
        return self.app is not None and self.app.is_alive()

    def deliver(self, payload: Json) -> bool:
        print(f"        a push of {len(json.dumps(payload))} characters would go to the Simulator", flush=True)
        return True

    def finish(self) -> list[str]:
        assert self.app is not None
        self.app.thread.join(30)
        failure = self.app.failure or ("it never ended" if self.app.is_alive() else None)
        return [f"the pretended app: {failure}"] if failure else []


def conduct(program: Path, work: Path, app: Any, names: list[str], begin: float) -> list[Json]:
    """One run in a new directory; returns the results of all cases."""
    # Short, because a Unix socket lies in it, and outside of `work`.
    root = Path(tempfile.mkdtemp(prefix="ybp-", dir="/tmp")).resolve()
    host = PhoneHost(root, program)
    try:
        print(host.version("yebisu-bell"), "in", root, flush=True)
        host.configure()
        host.start()
        desk = Desk(root / "desk")
        desk.is_alive = app.is_alive
        app.start(desk.folder)
        try:
            desk.begin(begin)
            results = play(host, desk, names, app.deliver)
        except Unfinished as stopped:
            results = [*stopped.results, {"case": "run", "problems": [str(stopped)], "app": {}, "seconds": 0}]
        except Exception as error:  # noqa: BLE001 - whatever it was, the results so far are kept
            results = [{"case": "run", "problems": [f"{type(error).__name__}: {error}"], "app": {}, "seconds": 0}]
        results.append({"case": "app", "problems": app.finish(), "app": {}, "seconds": 0})
        return results
    finally:
        host.close()
        for name in ("out", "state/record"):
            if (root / name).is_dir():
                shutil.copytree(root / name, work / Path(name).name, dirs_exist_ok=True)
        shutil.rmtree(root, ignore_errors=True)


def main() -> int:
    options = arguments()
    work = options.work.resolve()
    work.mkdir(parents=True, exist_ok=True)
    if options.pretend:
        app: Any = Pretended()
    else:
        app = SimulatedApp(options.device, work)
        app.prepare()
    results = conduct(options.bell.resolve(), work, app, options.cases, begin=60 if options.pretend else 600)
    (work / "results.json").write_text(json.dumps(results, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    problems = [f"{result['case']}: {problem}" for result in results for problem in result["problems"]]
    notices = next((result["app"] for result in results if result["case"] == "notices"), None)
    if notices:
        print("notices:", json.dumps(notices, ensure_ascii=False), flush=True)
    for problem in problems:
        print(f"::error::{problem}", flush=True)
    print(f"{len(results)} parts, {len(problems)} problems", flush=True)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
