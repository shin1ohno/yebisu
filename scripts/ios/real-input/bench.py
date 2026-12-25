"""One Simulator with one installed build of the app: boot, input sources, saved hosts, launch, and the two typists.

Keys go through CoreSimulator (uikit-probe/hid/simkeys.m), touches through a UI test that stays in the Simulator
(ui/Tests/Hands.swift). Both know nothing of a scenario.
"""
from importlib import util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
PROBE = HERE.parent / "uikit-probe"
sys.path.append(str(PROBE))  # Last: the probe has a run.py too.
from client import HidTyper, Line, MODIFIERS, ProbeError, usage  # noqa: E402

BUNDLE = "com.shin1ohno.yebisu"
STATE = "Library/Application Support/herdr/gpui"
HANDS_PORT = 47012
ENVIRONMENT = {
    "YEBISU_QA_AX": "1",         # The controls and `qa.state` for accessibility.
    "YEBISU_QA_AX_FRAMES": "1",  # Their frames in `qa.state`: one query finds all of them.
    "YEBISU_REAL_INPUT": "1",    # A launch like a person's: the saved connection opens (test_build.py).
}
# What the keyboard shows once to every new user, over its keys.
INTRODUCTIONS = ("DidShowContinuousPathIntroduction", "DidShowGestureKeyboardIntroduction",
                 "KeyboardDidShowProductivityTutorial", "UIKeyboardDidShowInternationalInfoIntroduction")


class BenchError(Exception):
    """The Simulator, the app or a typist did not do what was asked: nothing is known about the app's input."""


def say(*words):
    print("REAL-INPUT", *words, flush=True)


def run(*command, check=True, **options):
    say("$", *command)
    return subprocess.run([str(word) for word in command], check=check, text=True, **options)


class Hands:
    """The UI test's socket, with its complaints as errors."""

    def __init__(self):
        self.line = Line(HANDS_PORT, timeout=180.0)

    def ask(self, cmd, **more):
        try:
            reply = self.line.ask(cmd=cmd, **more)
        except ProbeError as error:
            raise BenchError(str(error)) from error
        if reply.get("seconds", 0) > 8:
            say(f"slow {cmd}: {reply['seconds']:.1f} s")
        if reply.get("issues"):
            raise BenchError(f"{cmd} {more}: {reply['issues']}")
        return reply


class Bench:
    def __init__(self, out):
        self.out = out
        self.derived = ROOT / "target/real-input/ui"
        self.device = None
        self.container = None
        self.xctest = None
        self.hands = Hands()
        self.keys = None
        self.sources = None

    # Build and boot

    def build(self):
        run("xcodegen", "generate", "--spec", HERE / "ui/project.yml", "--project", HERE / "ui")
        log = self.out / "ui-build.log"
        with log.open("w") as stream:
            built = run("xcodebuild", "build-for-testing", "-project", HERE / "ui/RealInput.xcodeproj", "-scheme",
                        "RealInput", "-destination", "generic/platform=iOS Simulator", "-derivedDataPath",
                        self.derived, "ARCHS=arm64", "CODE_SIGNING_ALLOWED=NO", check=False, stdout=stream,
                        stderr=subprocess.STDOUT)
        if built.returncode:
            lines = log.read_text().splitlines()
            print("\n".join([line for line in lines if "error:" in line][:40] or lines[-40:]), flush=True)
            raise BenchError("the UI test does not build")
        self.tool = self.out.parent / "simkeys"
        run("xcrun", "--sdk", "macosx", "clang", "-fobjc-exceptions", "-framework", "Foundation", "-o", self.tool,
            PROBE / "hid/simkeys.m")
        self.watcher = self.out.parent / "watch.dylib"
        run("xcrun", "--sdk", "iphonesimulator", "clang", "-fobjc-arc", "-dynamiclib", "-target",
            "arm64-apple-ios26.0-simulator", "-framework", "UIKit", "-framework", "QuartzCore", "-o", self.watcher,
            HERE / "watch/Watch.m")

    def boot(self, app):
        spec = util.spec_from_file_location("ci_smoke", HERE.parent / "ci-smoke.py")
        smoke = util.module_from_spec(spec)
        spec.loader.exec_module(smoke)
        listing = json.loads(subprocess.check_output(["xcrun", "simctl", "list", "--json", "devices", "available"]))
        kind, self.runtime = smoke.select_template(listing["devices"])
        self.device = subprocess.check_output(["xcrun", "simctl", "create", "real-input", kind, self.runtime],
                                              text=True).strip()
        say("simulator", self.device, kind, self.runtime)
        run("xcrun", "simctl", "bootstatus", self.device, "-b", stdout=subprocess.DEVNULL)
        self.defaults("-g", "AppleKeyboardsExpanded", "-int", "1")
        for key in INTRODUCTIONS:
            self.defaults("com.apple.keyboard.preferences", key, "-bool", "true")
        started = time.monotonic()
        run("xcrun", "simctl", "install", self.device, app)
        say(f"installed in {time.monotonic() - started:.0f} s")
        self.container = Path(subprocess.check_output(
            ["xcrun", "simctl", "get_app_container", self.device, BUNDLE, "data"], text=True).strip())

    def defaults(self, *words):
        run("xcrun", "simctl", "spawn", self.device, "defaults", "write", *words, check=False)

    def set_sources(self, entries):
        """The input sources a person would have turned on in Settings; the next app that starts reads them."""
        if self.sources != entries:
            self.defaults("-g", "AppleKeyboards", "-array", *entries)
            self.sources = entries

    def serve(self):
        """Starts the UI test and the key sender, and waits until both answer."""
        log = (self.out / "ui-test.log").open("w")
        env = {**os.environ, "TEST_RUNNER_HANDS_PORT": str(HANDS_PORT)}
        shutil.rmtree(self.out.parent / "hands.xcresult", ignore_errors=True)
        self.xctest = subprocess.Popen(
            ["xcodebuild", "test-without-building", "-project", str(HERE / "ui/RealInput.xcodeproj"), "-scheme",
             "RealInput", "-destination", f"id={self.device}", "-derivedDataPath", str(self.derived),
             "-resultBundlePath", str(self.out.parent / "hands.xcresult"), "CODE_SIGNING_ALLOWED=NO",
             "-only-testing:RealInput/Hands/testServe"], stdout=log, stderr=subprocess.STDOUT, env=env)
        end = time.monotonic() + 420
        while True:
            if self.xctest.poll() is not None or time.monotonic() > end:
                tail = (self.out / "ui-test.log").read_text().splitlines()[-30:]
                raise BenchError("the UI test never answered:\n" + "\n".join(tail))
            try:
                self.hands.line.connect(1)
                self.hands.ask("hello")
                break
            except (ProbeError, BenchError):
                time.sleep(2)
        try:
            self.keys = HidTyper(self.tool, self.device, dict(os.environ))
        except ProbeError as error:
            raise BenchError(str(error)) from error

    # The app

    def terminate(self):
        subprocess.run(["xcrun", "simctl", "terminate", self.device, BUNDLE], capture_output=True, check=False)

    def write_state(self, machines, space="default"):
        """What the app keeps from an earlier use: the saved hosts, their keys, and the connection to open again."""
        state = self.container / STATE
        if state.exists():
            shutil.rmtree(state)
        (state / "ssh").mkdir(parents=True)
        targets = [machine.target for machine in machines]
        hosts = {"version": 1, "targets": targets, "selected": targets[0],
                 "names": {machine.target: machine.name for machine in machines}}
        (state / "yebisu-hosts.json").write_text(json.dumps(hosts))
        (state / "ssh/known_hosts").write_text("".join(machine.known_host() for machine in machines))
        open_ones = [{"host": machine.target, "kind": machine.kind,
                      "space": space if machine.kind == "herdr2" else None} for machine in machines]
        record = {"version": 1, "selected": open_ones[0], "others": open_ones[1:]}
        (state / "yebisu-connections.json").write_text(json.dumps(record))

    def launch(self, more):
        self.hands.ask("launch", env={**ENVIRONMENT, "DYLD_INSERT_LIBRARIES": str(self.watcher), **more})

    def state(self):
        """`qa.state`, or {} while there is none."""
        text = self.hands.ask("state").get("qa")
        return json.loads(text) if text else {}

    def wait(self, what, check, limit=20.0, every=0.15):
        """The first `qa.state` for which `check` is true."""
        end = time.monotonic() + limit
        while True:
            state = self.state()
            if state and check(state):
                return state
            if time.monotonic() > end:
                raise BenchError(f"{what}: not within {limit:.0f} s; {brief(state)}")
            time.sleep(every)

    def shot(self, name):
        run("xcrun", "simctl", "io", self.device, "screenshot", self.out / f"{name}.png", check=False,
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    def callbacks(self, name):
        """The file watch/Watch.m wrote since the launch, as `callbacks/NAME.jsonl`; None when there is none."""
        source = self.container / "Documents/real-input-watch.jsonl"
        if not source.is_file():
            return None
        target = self.out / "callbacks" / f"{name}.jsonl"
        target.parent.mkdir(exist_ok=True)
        shutil.copy(source, target)
        source.unlink()
        return target

    def typing_record(self, name):
        """The app's own record of its last calls to the input core, as NAME.typing.txt; the old build has none."""
        record = self.container / "Documents/real-input-typing.txt"
        if not record.is_file():
            return
        ask = record.with_suffix(".ask")
        ask.touch()
        end = time.monotonic() + 3
        while ask.exists() and time.monotonic() < end:
            time.sleep(0.1)
        if not ask.exists():
            shutil.copy(record, self.out / f"{name}.typing.txt")
        ask.unlink(missing_ok=True)

    def keep_screen(self, name):
        """What was there when a scenario did not pass: a picture, `qa.state`, the accessibility tree and the app's
        typing record."""
        self.shot(name)
        self.typing_record(name)
        try:
            seen = {"state": self.state(), "tree": self.hands.ask("tree").get("elements"),
                    "system": self.hands.ask("tree", springboard=True).get("elements")}
        except (BenchError, ValueError) as error:
            seen = {"error": str(error)}
        (self.out / f"{name}.json").write_text(json.dumps(seen, ensure_ascii=False, indent=0) + "\n")

    def pauses(self):
        """How exact the time between two keys was: a pace is only what the machine made of it."""
        return self.keys.pauses() if self.keys else "no hardware keys"

    def close(self):
        if self.keys:
            self.keys.close()
        if self.xctest and self.xctest.poll() is None:
            try:
                self.hands.line.socket.sendall(b'{"cmd": "quit"}\n')
                self.xctest.wait(60)
            except (AttributeError, OSError, subprocess.TimeoutExpired):
                self.xctest.terminate()
        if self.device:
            reports = Path.home() / "Library/Logs/DiagnosticReports"
            for crash in reports.glob("yebisu*"):
                shutil.copy(crash, self.out)
            run("xcrun", "simctl", "shutdown", self.device, check=False)
            run("xcrun", "simctl", "delete", self.device, check=False)


def brief(state):
    """What of `qa.state` says why nothing happened."""
    names = ("screen", "sheet", "menu", "connected", "surface", "host", "core", "input_pane", "keyboard", "texts",
             "active", "palette")
    shown = {name: state.get(name) for name in names if name in state}
    if isinstance(shown.get("palette"), dict):
        shown["palette"] = shown["palette"].get("open")
    return json.dumps(shown, ensure_ascii=False)[:900]


__all__ = ["Bench", "BenchError", "MODIFIERS", "ProbeError", "brief", "run", "say", "usage"]
