#!/usr/bin/env python3
"""Records how UIKit calls a custom text view, on a disposable iPad Simulator (README.md).

Builds the probe app and the typing UI test, boots a new Simulator with the input sources of KEYBOARDS, runs the
scenarios of scenarios.py and leaves in --out: one JSONL file per phase, report.txt (the same, readable),
keyboards.json (each source's language and key labels), screenshots, logs and summary.json.

It reports what happened; it judges nothing. It fails only when it could not record.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import threading
import time

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path[:0] = [str(HERE), str(HERE.parent)]
from client import (APP_PORT, App, copy_trace, HidTyper, KeyTyper, Line, NAMED, ProbeError, SoftTyper,  # noqa: E402
                    PREFIXES, TYPER_PORT)
import report  # noqa: E402
import scenarios  # noqa: E402

BUNDLE = "com.shin1ohno.yebisu.uikit-probe"
KEYBOARDS = (
    "en_US@sw=QWERTY;hw=Automatic",
    "ja_JP-Romaji@sw=QWERTY-Japanese;hw=Automatic",
    "ko_KR@sw=Korean;hw=Automatic",
    "zh_Hans-Pinyin@sw=Pinyin-Simplified;hw=Automatic",
    "zh_Hant-Zhuyin@sw=Zhuyin;hw=Automatic",
    "ja_JP-Kana@sw=Kana;hw=Automatic",
    "fr_FR@sw=AZERTY-French;hw=Automatic",
    "en_AU@sw=QWERTY;hw=USInternational-PC",
)


def say(*words):
    print("PROBE", *words, flush=True)


def run(*command, check=True, **options):
    say("$", *command)
    return subprocess.run([str(word) for word in command], check=check, text=True, **options)


class Bench:
    """One Simulator, the app and the typers."""

    def __init__(self, out, deadline):
        self.out, self.deadline = out, deadline
        self.derived = ROOT / "target/uikit-probe/build"
        self.device = None
        self.app = App()
        self.xctest = None
        self.line = Line(TYPER_PORT, timeout=180.0)
        self.typers = {}
        self.failures = []
        self.done = []

    # Build and boot

    def build(self):
        run("xcodegen", "generate", "--spec", HERE / "project.yml", "--project", HERE)
        log = self.out / "build.log"
        with log.open("w") as stream:
            built = run("xcodebuild", "build-for-testing", "-project", HERE / "UIKitProbe.xcodeproj", "-scheme",
                        "UIKitProbe", "-destination", "generic/platform=iOS Simulator", "-derivedDataPath",
                        self.derived, "ARCHS=arm64", "CODE_SIGNING_ALLOWED=NO", check=False, stdout=stream,
                        stderr=subprocess.STDOUT)
        if built.returncode:
            lines = log.read_text().splitlines()
            print("\n".join([line for line in lines if "error:" in line][:60] or lines[-60:]), flush=True)
            raise ProbeError("the probe does not build")
        tool = self.out.parent / "simkeys"
        made = run("xcrun", "--sdk", "macosx", "clang", "-fobjc-exceptions", "-framework", "Foundation", "-o", tool,
                   HERE / "hid/simkeys.m", check=False, capture_output=True)
        say("simkeys", "built" if made.returncode == 0 else made.stderr)
        self.tool = tool if made.returncode == 0 else None

    def boot(self):
        from importlib import util
        spec = util.spec_from_file_location("ci_smoke", HERE.parent / "ci-smoke.py")
        smoke = util.module_from_spec(spec)
        spec.loader.exec_module(smoke)
        listing = json.loads(subprocess.check_output(["xcrun", "simctl", "list", "--json", "devices", "available"]))
        kind, runtime = smoke.select_template(listing["devices"])
        self.device = subprocess.check_output(["xcrun", "simctl", "create", "uikit-probe", kind, runtime],
                                              text=True).strip()
        self.runtime = runtime
        say("simulator", self.device, kind, runtime)
        run("xcrun", "simctl", "bootstatus", self.device, "-b", stdout=subprocess.DEVNULL)
        self.sources(KEYBOARDS)
        self.defaults("-g", "AppleKeyboardsExpanded", "-int", "1")
        for key in ("DidShowContinuousPathIntroduction", "DidShowGestureKeyboardIntroduction",
                    "KeyboardDidShowProductivityTutorial", "UIKeyboardDidShowInternationalInfoIntroduction"):
            self.defaults("com.apple.keyboard.preferences", key, "-bool", "true")
        shown = run("xcrun", "simctl", "spawn", self.device, "defaults", "read", "-g", "AppleKeyboards",
                    check=False, capture_output=True)
        say("AppleKeyboards", " ".join(shown.stdout.split()))
        self.layouts()
        product = self.derived / "Build/Products/Debug-iphonesimulator/UIKitProbe.app"
        run("xcrun", "simctl", "install", self.device, product)

    def sources(self, entries):
        """The input sources a person would have turned on in Settings; read by the next app that starts."""
        self.defaults("-g", "AppleKeyboards", "-array", *entries)

    def defaults(self, *words):
        run("xcrun", "simctl", "spawn", self.device, "defaults", "write", *words, check=False)

    def layouts(self):
        """Keeps the runtime's own lists of software and hardware layout names."""
        listing = json.loads(subprocess.check_output(["xcrun", "simctl", "list", "--json", "runtimes"]))
        root = next((entry.get("runtimeRoot") for entry in listing["runtimes"]
                     if entry["identifier"] == self.runtime), None)
        say("runtime root", root)
        if not root:
            return
        target = self.out / "layouts"
        target.mkdir(exist_ok=True)
        for name in ("en", "ja", "ko", "zh", "fr"):
            source = Path(root) / f"System/Library/TextInput/TextInput_{name}.bundle/Info.plist"
            if source.is_file():
                run("plutil", "-convert", "json", "-o", target / f"{name}.json", source, check=False)

    def serve(self):
        """Starts the typing UI test and waits until it answers."""
        log = (self.out / "xctest.log").open("w")
        env = {**os.environ, "TEST_RUNNER_PROBE_TYPER_PORT": str(TYPER_PORT)}
        self.xctest = subprocess.Popen(
            ["xcodebuild", "test-without-building", "-project", str(HERE / "UIKitProbe.xcodeproj"), "-scheme",
             "UIKitProbe", "-destination", f"id={self.device}", "-derivedDataPath", str(self.derived),
             "-resultBundlePath", str(self.out.parent / "typer.xcresult"), "CODE_SIGNING_ALLOWED=NO",
             "-only-testing:UIKitProbeTyper/TyperServer/testServe"], stdout=log, stderr=subprocess.STDOUT, env=env)
        end = time.monotonic() + 420
        while time.monotonic() < end:
            if self.xctest.poll() is not None:
                break
            try:
                self.line.connect(1)
                self.line.ask(cmd="hello")
                say("typer answers")
                self.typers["touch"] = SoftTyper(self.line)
                self.typers["typekey"] = KeyTyper(self.line)
                return
            except ProbeError:
                time.sleep(2)
        tail = (self.out / "xctest.log").read_text().splitlines()[-30:]
        self.fail("typer", "the typing test never answered:\n" + "\n".join(tail))

    def inject(self):
        if not self.tool:
            return self.fail("simkeys", "did not build")
        try:
            self.typers["hid"] = HidTyper(self.tool, self.device, dict(os.environ))
            say("simkeys", *self.typers["hid"].banner)
        except ProbeError as error:
            self.fail("simkeys", str(error))
            kit = Path(os.environ["DEVELOPER_DIR"]) / "Library/PrivateFrameworks/SimulatorKit.framework/SimulatorKit"
            names = run("nm", "-gU", kit, check=False, capture_output=True).stdout.splitlines()
            say("SimulatorKit HID names", *[line.split()[-1] for line in names if "HID" in line][:80])

    # Phases

    def fail(self, where, what):
        say("FAILED", where, what)
        self.failures.append({"where": where, "what": what})

    def launch(self):
        self.app.close()
        run("xcrun", "simctl", "terminate", self.device, BUNDLE, check=False, stderr=subprocess.DEVNULL)
        if "touch" in self.typers:
            self.line.ask(cmd="launch", env={"PROBE_PORT": str(APP_PORT)})
        else:
            run("xcrun", "simctl", "launch", self.device, BUNDLE,
                env={**os.environ, "SIMCTL_CHILD_PROBE_PORT": str(APP_PORT)})
        self.app.connect(60)

    def shot(self, name):
        run("xcrun", "simctl", "io", self.device, "screenshot", self.out / f"{name}.png", check=False,
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    def begin(self, name, mode, switch=False):
        """A fresh view as first responder with the input source `mode`.

        The probe asks for it by overriding `textInputMode` until the view has it. That is no choice of the
        person's, and UIKit forgets it when the view resigns. With `switch`, Control-Space chooses it instead."""
        self.app.ask(cmd="scenario", name=name, mode=None if switch else mode)
        state = self.app.settle(0, quiet=300, least=0.5)
        self.app.ask(cmd="want", mode=None)
        for _ in range(3 if switch else 0):
            if (state["mode"]["identifier"] or "").startswith(mode):
                break
            before = self.app.ask(cmd="note", text="choose the source")["seq"]
            self.typers["hid"].key("space", ["control"])
            state = self.app.settle(before, quiet=600)
        identifier = state["mode"]["identifier"] or ""
        if not identifier.startswith(mode):
            self.fail(name, f"wanted the source {mode}, got {state['mode']}")
        return state

    def keyboards(self):
        """Each source's language and the software keyboard's labels."""
        found = {"modes": self.app.ask(cmd="modes")["modes"], "software": {}}
        say("active input modes", json.dumps(found["modes"], ensure_ascii=False))
        for entry in KEYBOARDS:
            mode = entry.split("@")[0]
            state = self.begin(f"E0.{mode}", mode)
            time.sleep(1.5)
            elements = self.typers["touch"].load(mode) if "touch" in self.typers else []
            found["software"][mode] = {"mode": state["mode"], "app_language": state["app_language"],
                                       "elements": elements}
            say("keyboard", mode, json.dumps(state["mode"]), "labels",
                json.dumps([item["label"] or item["id"] for item in elements], ensure_ascii=False))
            self.shot(f"keyboard-{mode}")
        (self.out / "keyboards.json").write_text(json.dumps(found, ensure_ascii=False, indent=1) + "\n")

    def phase(self, name, typer, wanted, minutes=60.0, switch=False):
        if typer not in self.typers:
            return self.fail(name, f"there is no typer {typer}")
        say("PHASE", name, len(wanted), "scenarios")
        trace = None
        part = 0
        loaded = None
        end = min(self.deadline, time.monotonic() + minutes * 60)
        for scenario, mode, steps in wanted:
            if time.monotonic() > end:
                self.fail(name, f"out of time before {scenario}")
                break
            try:
                if trace is None:
                    self.launch()
                    trace, part = self.app.state()["path"], part + 1
                self.begin(f"{typer}/{scenario}", mode, switch)
                if typer == "touch" and loaded != mode:
                    time.sleep(1.0)
                    self.typers[typer].load(mode)
                    loaded = mode
                Play(self, self.typers[typer], scenario).steps(steps)
                self.done.append(f"{typer}/{scenario}")
            except ProbeError as error:
                self.fail(f"{typer}/{scenario}", str(error))
                if not self.alive():
                    if trace:
                        copy_trace(trace, self.out / f"{name}-{part}.jsonl")
                    trace = None
        if trace:
            copy_trace(trace, self.out / f"{name}-{part}.jsonl")

    def switched(self, mode, names):
        """The groups `names` with English and `mode` as the only sources, chosen by Control-Space."""
        entry = next(entry for entry in KEYBOARDS if entry.startswith(mode))
        self.sources([KEYBOARDS[0], entry])
        self.phase("switched-" + mode, "hid", groups(names), switch=True)
        self.sources(KEYBOARDS)

    def alive(self):
        try:
            self.app.state()
            return True
        except ProbeError:
            return False

    def finish(self):
        if "hid" in self.typers:
            say("simkeys", self.typers["hid"].pauses())
            self.typers["hid"].close()
        if self.xctest and self.xctest.poll() is None:
            try:
                self.line.socket.sendall(b'{"cmd": "quit"}\n')
                self.xctest.wait(60)
            except (AttributeError, OSError, subprocess.TimeoutExpired):
                self.xctest.terminate()
        bundle = self.out.parent / "typer.xcresult"
        if bundle.exists():
            with (self.out / "xcresult-summary.json").open("w") as stream:
                run("xcrun", "xcresulttool", "get", "test-results", "summary", "--path", bundle, check=False,
                    stdout=stream)
        if self.device:
            reports = Path.home() / "Library/Logs/DiagnosticReports"
            for crash in reports.glob("UIKitProbe*"):
                shutil.copy(crash, self.out)
            run("xcrun", "simctl", "shutdown", self.device, check=False)
            run("xcrun", "simctl", "delete", self.device, check=False)


class Play:
    """Carries out one scenario's steps."""

    def __init__(self, bench, typer, name):
        self.bench, self.app, self.typer, self.name = bench, bench.app, typer, name
        # While the main thread sleeps, a note would wait for it and the keys after it would come too late.
        self.asleep = False
        self.tapping = None

    def steps(self, words):
        for word in words.split():
            if word.startswith("@"):
                verb, *rest = word[1:].split(":")
                getattr(self, "do_" + verb)(*rest)
            else:
                mods = []
                while len(word) > 1 and word[0] in PREFIXES:
                    mods.append(PREFIXES[word[0]])
                    word = word[1:]
                self.typed("key " + "-".join([*mods, word]), lambda name=word, held=mods: self.typer.key(name, held))
        if self.tapping:
            self.tapping.join(30)
        self.app.settle(0, quiet=400)

    def typed(self, note, send):
        before = self.app.ask(cmd="note", text=note)["seq"]
        send()
        return self.app.settle(before)

    def do_down(self, name):
        self.app.ask(cmd="note", text="down " + name)
        self.typer.down(name)

    def do_up(self, name):
        self.typed("up " + name, lambda: self.typer.up(name))

    def do_hold(self, name, seconds):
        def hold():
            if hasattr(self.typer, "hold"):
                self.typer.hold(name, float(seconds))
            else:
                self.typer.down(name)
                time.sleep(float(seconds))
                self.typer.up(name)
        self.typed(f"hold {name} {seconds}", hold)

    def do_burst(self, text):
        self.app.ask(cmd="note", text="burst " + text)
        for letter in text:
            self.typer.key(letter)

    def do_act(self, name):
        before = self.app.state()["seq"]
        self.app.ask(cmd="act", name=name)
        self.app.settle(before)

    def do_arm(self, hook, action, when):
        self.app.ask(cmd="arm", hook=hook, name=action, when=when)

    def do_fast(self, text):
        if not self.asleep:
            self.app.ask(cmd="note", text="fast " + text)
        self.typer.fast(self.keys(text))

    @staticmethod
    def keys(text):
        """`gksrm,return,!j`: a part that names a key, or has a modifier, is one key; `%300` waits
        300 ms; any other part is letters."""
        return [key for part in text.split(",")
                for key in ([part] if part in NAMED or part[0] in (*PREFIXES, "%") else part)]

    def do_paced(self, milliseconds, text):
        self.app.ask(cmd="note", text=f"paced {milliseconds} {text}")
        self.typer.paced(self.keys(text), int(milliseconds))

    def do_stall(self, milliseconds):
        self.app.ask(cmd="note", text="stall " + milliseconds)
        self.app.ask(cmd="stall", ms=float(milliseconds))
        self.asleep = True

    def do_trace(self):
        self.app.ask(cmd="trace")

    def do_queries(self):
        self.app.ask(cmd="queries", on=True)

    def do_screentap(self):
        self.app.close()  # The app cannot answer while it sleeps.
        reply = self.bench.line.ask(cmd="screentap", x=440, y=380)
        say("screentap", self.name, f"{reply['seconds']:.2f} s", reply.get("problem", ""), *reply.get("issues", []))

    def do_tapsoon(self):
        """XCUITest's own tap, started now and not waited for: it may come while the main thread sleeps."""
        self.tapping = threading.Thread(target=lambda: say("slowtap", self.name, self.bench.line.ask(
            cmd="slowtap", x=440, y=380)), daemon=True)
        self.tapping.start()

    def do_native(self):
        before = self.app.ask(cmd="native")["seq"]
        self.app.settle(before - 1)

    def do_keep(self, mode):
        self.app.ask(cmd="keep", mode=mode)

    def do_consume(self, mode):
        self.app.ask(cmd="consume", mode=mode)

    def do_echo(self, mode):
        self.app.ask(cmd="echo", mode=mode)

    def do_wait(self, milliseconds):
        time.sleep(int(milliseconds) / 1000)
        self.asleep = False

    def do_tree(self):
        self.bench.shot(self.name)
        if "touch" not in self.bench.typers:
            return
        elements = self.bench.line.ask(cmd="tree").get("elements", [])
        (self.bench.out / f"tree-{self.name}.json").write_text(json.dumps(elements, ensure_ascii=False, indent=0))

    def do_pick(self, label):
        elements = self.bench.line.ask(cmd="tree").get("elements", [])
        self.bench.shot(self.name)
        (self.bench.out / f"tree-{self.name}.json").write_text(json.dumps(elements, ensure_ascii=False, indent=0))
        found = [item for item in elements if item["label"].split(",")[0].strip() == label
                 and not item["id"].startswith("probe.")]
        if not found:
            raise ProbeError(f"no candidate {label}")
        self.typed("pick " + label, lambda: self.bench.typers["touch"].point("tap", found[-1]["frame"]))

    def do_globe(self):
        frames = self.bench.typers["touch"].frames
        name = next((text for text in ("Next keyboard", "Next Keyboard", "Emoji") if text in frames), None)
        if name is None:
            raise ProbeError(f"no globe key: {sorted(frames)}")
        self.typed("globe", lambda: self.bench.typers["touch"].point("tap", frames[name]))


def groups(names):
    """The scenarios of comma-separated group names; GROUP/PART takes those with PART in their name."""
    found = []
    for name in names.split(","):
        group, _, part = name.partition("/")
        found += [scenario for scenario in scenarios.GROUPS[group] if part in scenario[0]]
    return found


def carry_out(bench, phase, touch_minutes):
    """One word of --phases: WHAT or WHAT:GROUPS, or switched:SOURCE:GROUPS."""
    what, *rest = phase.split(":")
    if what == "keyboards":
        bench.launch()
        bench.keyboards()
    elif what == "touch":
        parts = rest[0].split(",") if rest else [""]
        wanted = [item for item in scenarios.touches() if any(part in item[0] for part in parts)]
        bench.phase("touch", "touch", wanted, minutes=touch_minutes)
    elif what == "touch-syllable":
        bench.phase("touch-syllable", "touch", scenarios.TOUCH_SYLLABLE, minutes=touch_minutes)
    elif what == "touch-deletes":
        bench.phase("touch-deletes", "touch", scenarios.TOUCH_DELETES, minutes=touch_minutes)
    elif what == "touch-hangul":
        bench.phase("touch-hangul", "touch", scenarios.TOUCH_HANGUL, minutes=touch_minutes)
    elif what == "typekey":
        bench.phase("typekey", "typekey", scenarios.TYPEKEY)
    elif what == "switched":
        bench.switched(*rest)
    elif what == "hid" and "hid" in bench.typers:
        bench.phase("hid-" + (rest[0].replace(",", "+").replace("/", "~") if rest else "all"), "hid",
                    groups(rest[0]) if rest else scenarios.HARDWARE)
    elif what == "hid":
        # No separate downs and ups without the injector, but typeKey still answers the rest.
        wanted = groups(rest[0]) if rest else scenarios.HARDWARE
        bench.phase("typekey-hid", "typekey", [item for item in wanted if not any(
            step in item[2] for step in ("@down", "@hold", "@burst", "@fast"))])
    else:
        raise ProbeError(f"no phase {phase}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=ROOT / "target/uikit-probe/evidence")
    parser.add_argument("--minutes", type=float, default=36, help="stop starting scenarios after this long")
    parser.add_argument("--touch-minutes", type=float, default=9, help="the same for the software keyboard phase")
    parser.add_argument("--phases", default="keyboards touch hid typekey",
                        help="in this order: keyboards, touch[:PART OF A NAME,...], touch-hangul, touch-syllable, "
                             "touch-deletes, "
                             "typekey, hid[:GROUP,...], switched:SOURCE:GROUP,... (the groups are scenarios.GROUPS)")
    args = parser.parse_args()
    out = args.out.resolve()
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    shutil.rmtree(out.parent / "typer.xcresult", ignore_errors=True)
    bench = Bench(out, time.monotonic() + args.minutes * 60)
    try:
        bench.build()
        bench.boot()
        bench.serve()
        bench.inject()
        for phase in args.phases.split():
            carry_out(bench, phase, args.touch_minutes)
    except (ProbeError, subprocess.CalledProcessError) as error:
        bench.fail("bench", str(error))
    finally:
        bench.finish()
        traces = sorted(out.glob("*.jsonl"))
        text, evidence = report.render(traces)
        (out / "report.txt").write_text(text)
        summary = {"commit": os.environ.get("GITHUB_SHA"), "run": os.environ.get("GITHUB_RUN_ID"),
                   "runtime": getattr(bench, "runtime", None), "scenarios": bench.done, "failures": bench.failures,
                   "evidence": evidence}
        (out / "summary.json").write_text(json.dumps(summary, ensure_ascii=False, indent=1) + "\n")
        say("scenarios", len(bench.done), "failures", len(bench.failures))
        for failure in bench.failures:
            say("  ", failure["where"], failure["what"].splitlines()[0])
    sys.exit(0 if bench.done else 1)


if __name__ == "__main__":
    main()
