"""The examiner beside a real herdr-core, with the fake recorder in between.

Needs the server's program: $HERDR_CORE, or `herdr-core` on the PATH. Without
it nothing here is checked, and the test says so: CI has no herdr-core, and
scripts/run-python-tests.py fails a module that skips a test.
"""

import contextlib
import io
import json
import os
from pathlib import Path
import shlex
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from unittest import mock

SEAL = Path(__file__).resolve().parents[1] / "recall-seal"
sys.path.insert(0, str(SEAL))

from fake.recorder import Fake  # noqa: E402
from fake.world import InProcess  # noqa: E402
from yebisu_seal import capture, compare, core, drawing, load, phrases, score  # noqa: E402
from yebisu_seal.cli import parser  # noqa: E402
from yebisu_seal.home import Home  # noqa: E402
from yebisu_seal.recorder import Recorder  # noqa: E402
from yebisu_seal.say import Refusal  # noqa: E402

CORE = os.environ.get("HERDR_CORE") or shutil.which("herdr-core")
KINDS = ("lines", "wrapped", "broken", "screen", "burst")


class Stage:
    """A core of our own with programs in it, and one fake recorder."""

    def __init__(self, defects=""):
        self.root = Path(tempfile.mkdtemp(prefix="seal-", dir="/tmp"))
        self.environment = {name: value for name, value in os.environ.items() if not name.startswith("HC_")}
        for name, short in (("XDG_RUNTIME_DIR", "r"), ("XDG_STATE_HOME", "s"), ("XDG_CONFIG_HOME", "c")):
            (self.root / short).mkdir(mode=0o700)
            self.environment[name] = str(self.root / short)
        self.environment["HC_SESSION"] = "seal"
        # Small screens keep the replays of the fake recorder quick.
        (self.root / "c" / "herdr-core").mkdir()
        (self.root / "c" / "herdr-core" / "config.toml").write_text('headless = "120x40"\n')
        self.state, self.recorded = self.root / "s" / "herdr-core", self.root / "f"
        self.recorded.mkdir()
        self.hc("run", "--name", "first", "--bg", "--", "sleep", "600")
        self.words = [sys.executable, "-B", str(SEAL / "fake" / "recorder.py"), "--state", str(self.recorded),
                      "--core-state", str(self.state)] + (["--defects", defects] if defects else [])
        self.home = self.root / "home"
        self.record()

    def record(self):
        self.recorder = subprocess.Popen([*self.words, "run"], env=self.environment)
        end = time.monotonic() + 30
        while not (self.recorded / "pid").exists() and time.monotonic() < end:
            time.sleep(0.05)

    def hc(self, *words):
        return subprocess.run([CORE, *words], env=self.environment, capture_output=True, text=True, timeout=30, check=True)

    def programs(self):
        for seed, kind in enumerate(KINDS):
            self.hc("run", "--name", kind, "--bg", "--", sys.executable, "-B", str(SEAL / "fake" / "programs.py"),
                    kind, str(seed))

    def watch(self, seconds, *more):
        return subprocess.Popen([
            sys.executable, "-I", "-B", str(SEAL), "--home", str(self.home), "--core-state", str(self.state), "--recorder",
            shlex.join(self.words), "watch", "--generated", "--hours", str(seconds / 3600), "--share", "1", "--every", "0.5",
            "--beat", "1", "--plant-every", "2", "--short-every", "3", *more], env=self.environment, stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT, text=True)

    def judge(self, defects=()):
        """The recorder as it answers after the night, in this process."""
        self.recorder.terminate()
        self.recorder.wait(10)
        home, recorder = Home(str(self.home)), InProcess(Fake(self.recorded, defects))
        recorder.name = home.periods()[-1]["build"]
        return home, recorder

    def close(self):
        self.recorder.terminate()
        self.recorder.wait(10)
        with contextlib.suppress(subprocess.SubprocessError):
            self.hc("server", "stop")
        for path in self.state.glob("*/terminals.json"):
            for terminal in json.loads(path.read_bytes())["terminals"].values():
                if terminal.get("state") == "live" and terminal.get("pid"):
                    with contextlib.suppress(ProcessLookupError):
                        os.kill(terminal["pid"], signal.SIGKILL)
        shutil.rmtree(self.root, ignore_errors=True)


def quiet(step, *arguments):
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        step(*arguments)
    return out.getvalue()


def rows(home):
    return {row["id"]: row for row in score.score(home)["rows"]}


def present(test):
    if not CORE:
        print(f"{test.id()}: NOT CHECKED, there is no herdr-core here (set HERDR_CORE)", file=sys.stderr)
    return bool(CORE)


class WatchTests(unittest.TestCase):
    def stage(self, defects=""):
        stage = Stage(defects)
        self.addCleanup(stage.close)
        return stage

    def test_a_faithful_recorder_passes_across_a_core_restart(self):
        if not present(self):
            return
        stage = self.stage()
        stage.programs()
        # A viewer with a size of its own: an old core that restarted would
        # change that size for an observer.
        person = core.Client(core.sessions(stage.state)[0][1])
        self.addCleanup(person.close)
        person.attach("lines", lambda data: None, lambda reason: None, observe=False, cols=100, rows=30)
        watching = stage.watch(26)
        end = time.monotonic() + 12
        while time.monotonic() < end:
            person.pump(0.2)
        restarted = int(time.time() * 1000)
        stage.hc("server", "restart")
        out, _ = watching.communicate(timeout=60)
        self.assertEqual(watching.returncode, 0, out)
        shutil.copytree(stage.home, stage.root / "again")
        (stage.root / "again").chmod(0o700)
        home, recorder = stage.judge()
        options = parser().parse_args(["--home", "x", "--core-state", str(stage.state), "score", "--unfinished", "--settle", "0"])
        out += quiet(compare.run, home, recorder, options) + quiet(phrases.run, home, recorder, options)
        table = rows(home)
        self.assertIn("1 core restarts", out)
        self.assertGreater(table["bytes"]["sample"], 100_000, out)
        for name in ("bytes", "extra", "probe", "secrets", "sizes", "roster", "short"):
            self.assertEqual(table[name]["value"], 0, (name, out))
        self.assertGreater(table["short"]["sample"], 3, out)
        # Our own programs were compared on both sides of the restart, and so
        # was the terminal with the viewer's size.
        self.assertEqual(table["tried_core_restart"]["value"], 1, out)
        name = {row["k"]: row["name"] for row in home.rows("watch/terminals.jsonl")}
        captured = [capture.read(path) for path in (home.path / "watch" / "captures").iterdir()]
        led = [taken for taken in captured if name[taken.facts["k"]] == "lines" and taken.facts["at"] > restarted and taken.runs]
        self.assertEqual({(taken.facts["cols"], taken.facts["rows"]) for taken in led}, {(100, 30)})
        self.assertEqual((table["screens"]["value"], table["screens"]["reason"]), (100, "more"), out)
        self.assertGreater(table["screens"]["sample"], 15, out)
        self.assertGreater(table["phrases"]["sample"], 20, out)
        misses = score.score(home)["misses"]
        self.assertEqual({reason for reason, count in misses.items() if count} - {"declared gap"}, set(), out)
        self.assertEqual(table["strange"]["value"], 0, out)
        # The same real output, kept by a recorder that loses lines and masks nothing.
        stage.home = stage.root / "again"
        home, recorder = stage.judge(("lose", "leak"))
        out = quiet(compare.run, home, recorder, options)
        failed = {name for name, row in rows(home).items() if row["would_be"] == "fail"}
        self.assertLessEqual({"bytes", "gaps", "secrets"}, failed, out)

    def test_an_observer_that_resizes_after_a_restart_is_caught(self):
        if not present(self):
            return
        stage = self.stage("resize")
        watching = stage.watch(17)
        time.sleep(7)
        stage.hc("server", "restart")
        out, _ = watching.communicate(timeout=60)
        self.assertEqual(rows(Home(str(stage.home)))["sizes"]["would_be"], "fail", out)


    def test_the_examiner_says_when_its_own_space_is_used_up(self):
        if not present(self):
            return
        stage = self.stage()
        out, _ = stage.watch(4, "--max-mb", "0").communicate(timeout=60)
        self.assertIn("nothing more is captured", out)
        self.assertIn(" 0 captured", out)


class LoadTests(unittest.TestCase):
    def load(self, defects, pairs=4, recorder=None, switch=None):
        stage = Stage(defects)
        self.addCleanup(stage.close)
        self.home = Home(str(stage.root / "home"))
        self.home.mark_generated()
        # A script of the owner's that stops and starts it.
        (stage.root / "off").write_text("#!/bin/sh\nkill $(cat {0}/pid); rm {0}/pid\n".format(stage.recorded))
        (stage.root / "on").write_text("#!/bin/sh\n{} run >/dev/null 2>&1 &\n".format(shlex.join(stage.words)))
        (stage.root / "nothing").write_text("#!/bin/sh\n")
        for name in ("off", "on", "nothing"):
            (stage.root / name).chmod(0o700)
        self.addCleanup(lambda: subprocess.run([str(stage.root / "off")], stderr=subprocess.DEVNULL, check=False))
        recorder = recorder(Fake(stage.recorded)) if recorder else Recorder(stage.words)
        switches = ["--off", str(stage.root / switch[0]), "--on", str(stage.root / switch[1])] if switch else []
        options = parser().parse_args([
            "--home", "x", "--core-state", str(stage.state), "load", "--pairs", str(pairs), "--flat-pairs", "0", "--steps", "120",
            "--rest", "0.2", *switches])
        with mock.patch.dict(os.environ, stage.environment):
            out = quiet(load.run, self.home, recorder, options)
        return rows(self.home), out

    def test_a_recorder_that_is_stopped_and_started_is_measured(self):
        if not present(self):
            return
        table, out = self.load("", 2, switch=("off", "on"))
        self.assertEqual({row["how"] for row in self.home.rows("results/load.jsonl")}, {"stopped"})
        self.assertNotEqual(table["slower"]["reason"], "paused_only", out)
        # It was away because of us, and that is written down.
        away = [row for row in self.home.rows("watch/failures.jsonl") if row["kind"] == "recorder_down"]
        self.assertEqual((len(away), all(row["at"] < row["until"] for row in away)), (2, True))

    def test_a_pause_that_does_nothing_is_refused(self):
        if not present(self):
            return

        class NoPause(Fake):
            def do_pause(self, _):
                return b""  # says yes, and goes on

        with self.assertRaises(Refusal) as refused:
            self.load("slow", 1, lambda fake: InProcess(NoPause(fake.state)))
        self.assertEqual(refused.exception.reason, "still_on")

    def test_a_stop_that_does_nothing_is_refused(self):
        if not present(self):
            return
        with mock.patch.object(load, "SWITCHED", 1.0), self.assertRaises(Refusal) as refused:
            self.load("", 1, switch=("nothing", "nothing"))
        self.assertEqual(refused.exception.reason, "still_on")

    def test_a_recorder_that_slows_programs_down_fails(self):
        if not present(self):
            return
        table, out = self.load("slow")
        self.assertEqual(table["slower"]["would_be"], "fail", out)
        self.assertEqual(table["sizes"]["value"], 0, out)

    def test_a_recorder_that_changes_the_size_fails(self):
        if not present(self):
            return
        table, out = self.load("lead", 1)
        self.assertEqual(table["sizes"]["would_be"], "fail", out)

    def test_a_recorder_that_only_listens_does_not_fail(self):
        if not present(self):
            return
        table, out = self.load("")
        self.assertEqual(table["slower"]["would_be"], "not enough data", out)
        self.assertEqual(table["sizes"]["value"], 0, out)


class ClientTests(unittest.TestCase):
    def test_the_paint_and_its_end_are_where_the_client_expects_them(self):
        if not present(self):
            return
        stage = Stage()
        self.addCleanup(stage.close)
        ((session, path),) = core.sessions(stage.state)
        self.assertEqual(session, "seal")
        client, got = core.Client(path), []
        self.addCleanup(client.close)
        client.attach("first", got.append, lambda reason: None)
        end = time.monotonic() + 5
        while not got and time.monotonic() < end:
            client.pump(0.2)
        painted = b"".join(got)
        self.assertTrue(painted.startswith(core.PAINT))
        self.assertIsNotNone(core.PAINT_END.search(painted))
        self.assertEqual(drawing.rows(painted, 40), [""] * 40)

    def test_the_drawing_says_what_stands_on_which_row(self):
        if not present(self):
            return
        stage = Stage()
        self.addCleanup(stage.close)
        client = core.Client(core.sessions(stage.state)[0][1])
        self.addCleanup(client.close)
        text = "for i in $(seq 60); do echo row $i; done; printf '%0250d\\n\\n  \\033[31m日本語\\033[0m end\\n\\n' 7; sleep 60"
        stage.hc("run", "--name", "drawn", "--bg", "--", "sh", "-c", text)
        rows_, end = [], time.monotonic() + 10
        while not any(rows_) and time.monotonic() < end:
            # Only the drawing: what is printed after it does not count.
            got = []
            stream = client.attach("drawn", got.append, lambda reason: None)
            for _ in range(5):
                client.pump(0.1)
            client.leave(stream["channel"])
            rows_ = drawing.rows(b"".join(got), 40)
        self.assertEqual((len(rows_), rows_[-5:]), (40, ["0" * 9 + "7", "", "  日本語 end", "", ""]))
        self.assertEqual(rows_[-7:-5], ["0" * 120] * 2)
        # What `terminal.read` says reaches above the screen and drops its end.
        read = client.call("terminal.read", {"terminal": "drawn", "lines": 0})["text"].split("\n")
        self.assertGreater(len([part for line in read for part in range(-(-max(1, len(line)) // 120))]), 40)


if __name__ == "__main__":
    unittest.main()
