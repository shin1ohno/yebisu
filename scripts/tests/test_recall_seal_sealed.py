"""Who can read the examiner's directory, who can change its program, and
which recorder it says that it examined."""

import contextlib
import hashlib
import io
import os
from pathlib import Path
import pty
import select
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

from yebisu_seal import capture, examiner, score, system  # noqa: E402
from yebisu_seal.home import Home  # noqa: E402
from yebisu_seal.recorder import Recorder  # noqa: E402
from yebisu_seal.say import Refusal  # noqa: E402
from yebisu_seal.sealing import Broken, Sealer  # noqa: E402

WORDS = "words that only I know"
OUTSIDE = {name: value for name, value in os.environ.items() if not name.startswith(("HC_", "HERDR_", "YEBISU_"))}


class RootTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(os.path.realpath(temporary.name))

    def refused(self, step, *arguments):
        with self.assertRaises(Refusal) as refused:
            step(*arguments)
        return refused.exception.reason


class SealingTests(RootTests):
    def test_nothing_in_the_directory_can_be_read(self):
        home = Home(str(self.root / "mine"), WORDS, rounds=1)
        home.append("results/phrases-private.jsonl", {"phrase": "合言葉は山と川"})
        home.put("questions/n.json", ["Which one failed?"])
        name = "watch/captures/k-1"
        writer = capture.Writer(home.open(name, os.O_WRONLY | os.O_CREAT), {"k": "address t17", "continued": True}, home.sealer, "k-1")
        for at in range(3):
            writer.data(at, b"what the terminal showed" * 100)
            writer.flush(at + 5000)
        writer.close(9, "ended")
        for path in (path for path in (self.root / "mine").rglob("*") if path.is_file()):
            data = path.read_bytes()
            for secret in ("合言葉".encode(), b"Which", b"t17", b"terminal", WORDS.encode()):
                self.assertNotIn(secret, data, path.name)
        again = Home(str(self.root / "mine"), WORDS)
        self.assertEqual([row["phrase"] for row in again.rows("results/phrases-private.jsonl")], ["合言葉は山と川"])
        self.assertEqual(again.get("questions/n.json"), ["Which one failed?"])
        self.assertEqual(capture.read(again.path / name, again.sealer).bytes, 7200)
        self.assertEqual(self.refused(Home, str(self.root / "mine"), "other words entirely"), "wrong_words")

    def test_a_changed_or_moved_piece_does_not_open(self):
        sealer = Sealer(WORDS, b"salt", 1)
        sealed = sealer.seal("here", b"forty-two")
        self.assertEqual(sealer.open("here", sealed), b"forty-two")
        self.assertNotEqual(sealed, sealer.seal("here", b"forty-two"))
        for place, piece in (("there", sealed), ("here", sealed[:-1]), ("here", b""),
                             ("here", bytes([sealed[0] ^ 1]) + sealed[1:]), ("here", sealed[:-1] + bytes([sealed[-1] ^ 1]))):
            with self.assertRaises(Broken):
                sealer.open(place, piece)

    def test_a_row_that_somebody_wrote_is_counted_and_not_believed(self):
        home = Home(str(self.root / "mine"), WORDS, rounds=1)
        home.append("results/ask.jsonl", {"right": 1})
        with open(home.path / "results/ask.jsonl", "ab") as out:
            out.write(b'{"right": 5}\n')
        self.assertEqual((list(home.rows("results/ask.jsonl")), home.damaged()), ([{"right": 1}], 1))

    def test_a_line_after_a_torn_one_is_kept(self):
        home = Home(str(self.root / "mine"), WORDS, rounds=1)
        home.append("log", {"a": 1})
        with open(home.path / "log", "ab") as out:
            out.write(b"dG9ybg")
        again = Home(str(self.root / "mine"), WORDS)
        again.append("log", {"a": 2})
        self.assertEqual(([row["a"] for row in again.rows("log")], again.damaged()), ([1, 2], 1))

    def test_a_directory_with_something_plain_in_it_is_refused(self):
        Home(str(self.root / "mine")).append("log", {})
        self.assertEqual(self.refused(Home, str(self.root / "mine"), WORDS), "not_sealed")


class WhereTests(RootTests):
    def installed(self):
        """A copy of the examiner where no agent works."""
        copy = self.root / "installed"
        shutil.copytree(SEAL, copy, ignore=shutil.ignore_patterns("__pycache__", "fake"))
        return copy

    def seal(self, where, *words, given="", **environment):
        return subprocess.run([sys.executable, "-I", "-B", str(where), *words], input=given, env={**OUTSIDE, **environment},
                              capture_output=True, text=True, check=False)

    def test_the_directory_is_typed_and_never_in_the_environment(self):
        copy, home = self.installed(), self.root / "mine"
        done = self.seal(copy, "choose", YEBISU_SEAL_HOME=str(home))
        self.assertEqual((done.returncode, home.exists()), (2, False))
        self.assertIn("every program of yours can read it", done.stderr)
        done = self.seal(copy, "choose", given=f"{home}\n{WORDS}\n")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertIn("7 nights set aside", done.stdout)
        self.assertNotIn(b"nights", (home / "nights.json").read_bytes())
        self.assertIn("not the words", self.seal(copy, "choose", given=f"{home}\nwrong words here\n").stderr)
        self.assertIn("12 characters", self.seal(copy, "choose", given=f"{home}\nshort\n").stderr)
        self.assertNotIn(str(home), done.stdout + done.stderr)

    def typed(self, copy, *lines):
        """What a person sees who types these lines at a terminal."""
        pid, terminal = pty.fork()
        if pid == 0:
            os.execve(sys.executable, [sys.executable, "-I", "-B", str(copy), "choose"], OUTSIDE)
        shown, end, lines = b"", time.monotonic() + 30, list(lines)
        while time.monotonic() < end:
            if select.select([terminal], [], [], 0.2)[0]:
                try:
                    got = os.read(terminal, 65536)
                except OSError:
                    break
                shown += got
                if got.rstrip().endswith(b":") and lines:
                    os.write(terminal, lines.pop(0).encode() + b"\n")
        os.close(terminal)
        return os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1]), shown.decode()

    def test_a_person_types_both_and_the_words_do_not_show(self):
        copy, home = self.installed(), self.root / "mine"
        code, shown = self.typed(copy, str(home), WORDS, "something else")  # the first time they are asked for twice
        self.assertEqual((code, (home / "key.json").exists()), (2, False), shown)
        code, shown = self.typed(copy, str(home), WORDS, WORDS)
        self.assertEqual(code, 0, shown)
        self.assertIn("7 nights set aside", shown)
        self.assertNotIn(WORDS, shown)
        code, shown = self.typed(copy, str(home), WORDS)
        self.assertEqual((code, "Once more" in shown), (0, False), shown)

    def test_no_process_can_see_the_directory_or_the_words(self):
        copy, home = self.installed(), self.root / "mine"
        running = subprocess.Popen([sys.executable, "-I", "-B", str(copy), "review"], stdin=subprocess.PIPE,
                                   stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=OUTSIDE)
        self.addCleanup(running.communicate)
        running.stdin.write(f"{home}\n".encode())
        running.stdin.flush()
        time.sleep(0.5)
        shown = [subprocess.run(["ps", "-ww", "-o", "args=", "-p", str(running.pid)], capture_output=True, check=True).stdout]
        if sys.platform.startswith("linux"):
            shown.append(Path(f"/proc/{running.pid}/environ").read_bytes())
        for text in shown:
            self.assertNotIn(str(home).encode(), text)

    def test_a_copy_that_agents_can_change_is_refused(self):
        self.assertTrue(examiner.in_a_checkout())
        done = self.seal(SEAL, "choose", given=f"{self.root / 'mine'}\n{WORDS}\n")
        self.assertEqual((done.returncode, (self.root / "mine").exists()), (2, False))
        self.assertIn("agents can change", done.stderr)

    def test_a_changed_examiner_starts_anew(self):
        copy, home = self.installed(), self.root / "mine"
        sealed = Home(str(home), WORDS, rounds=1)
        number = self.seal(copy, "version").stdout
        digest = subprocess.run([sys.executable, "-I", "-B", "-c", (
            f"import sys; sys.path.insert(0, {str(copy)!r}); from yebisu_seal import examiner; print(examiner.digest())")],
            capture_output=True, text=True, check=True).stdout.strip()
        self.assertIn(digest[:12], number)
        sealed.append("periods.jsonl", {"n": 1, "build": "x", "examiner": digest, "from": 0})
        for night in range(20):
            row = {"night": f"n{night}", "at": 1, "period": 1, "by": "person", "asked": 5, "kinds": {"failed": 3, "at_work": 2},
                   "right": 3, "good": {"failed": 3}, "seconds": 50.0, "minute": 60.0, "before": True}
            sealed.append("results/started.jsonl", row)
            sealed.append("results/ask.jsonl", row)

        def person():
            done = self.seal(copy, "score", given=f"{home}\n{WORDS}\n")
            self.assertIn("the examiner that judged: ", done.stdout, done.stderr)
            return next(line.split()[-1] for line in done.stdout.splitlines() if line.startswith("Questions a person")), done.stdout

        self.assertEqual(person()[0], "fail")
        table = copy / "yebisu_seal" / "score.py"
        table.write_text(table.read_text().replace("RIGHT, FOUND = 95.0", "RIGHT, FOUND = 45.0"))
        verdict, shown = person()
        self.assertEqual(verdict, "data")  # not enough of it: nothing old is judged
        self.assertIn("period 2 starts", shown)
        self.assertNotEqual(self.seal(copy, "version").stdout, number)
        self.assertEqual(self.seal(copy, "version").stdout.split()[-1], shown.split("judged: ")[1].split()[0])


NAME = f"recorder-of-test-{os.getpid()}"  # others may run a real one on this host


class BuildTests(RootTests):
    def program(self, name, text="#!/bin/sh\nexec sleep 60\n"):
        path = self.root / name
        path.write_text(text)
        path.chmod(0o700)
        return path

    def running(self, *command):
        process = subprocess.Popen(command, stdin=subprocess.DEVNULL)
        self.addCleanup(process.wait)
        self.addCleanup(process.kill)
        time.sleep(0.2)
        return process.pid

    def binary(self, name=NAME, more=b""):
        """A program of its own: a copy of `sleep`, which nobody else runs."""
        path = self.root / name
        shutil.copyfile(os.path.realpath(shutil.which("sleep")), self.root / (name + ".new"))
        with open(self.root / (name + ".new"), "ab") as out:
            out.write(more)
        (self.root / (name + ".new")).chmod(0o700)
        os.replace(self.root / (name + ".new"), path)
        return path

    def test_a_build_is_what_runs_and_not_what_lies_there(self):
        path = self.binary()
        recorder = Recorder([str(path)])
        self.assertIsNone(recorder.build())  # nothing runs, so nobody knows
        old = self.running(str(path), "60")
        with mock.patch.object(Recorder, "pid", lambda _: old):
            first = recorder.build()
            self.assertEqual(recorder.build(), first)
        self.binary(more=b"a newer build")
        new = self.running(str(path), "60")
        with mock.patch.object(Recorder, "pid", lambda _: new):
            self.assertNotEqual(recorder.build(), first)
        if sys.platform.startswith("linux"):
            self.assertEqual(system.programs(old)[0][1], hashlib.sha256(
                Path(os.path.realpath(shutil.which("sleep"))).read_bytes()).hexdigest())

    def test_behind_a_wrapper_every_program_counts(self):
        path = self.binary()
        with mock.patch.dict(os.environ, PATH=f"{self.root}:{os.environ['PATH']}"):
            recorder = Recorder(["env", NAME])
            self.assertIn(str(path), recorder.files())
            pid = self.running(str(path), "60")
            with mock.patch.object(Recorder, "pid", lambda _: pid):
                before = recorder.build()
            self.binary(more=b"a newer build")
            pid = self.running(str(path), "60")
            with mock.patch.object(Recorder, "pid", lambda _: pid):
                self.assertNotEqual(recorder.build(), before)

    def test_the_daemon_is_the_one_that_runs_our_program(self):
        shell = Path(os.path.realpath(shutil.which("sh"))).read_bytes()
        for place in ("ours", "theirs", "others"):
            path = self.root / place / NAME
            path.parent.mkdir()
            path.write_bytes(shell + place.encode())  # one program in three builds
            path.chmod(0o700)
        waits = self.root / "run"
        waits.write_text("sleep 60; true\n")

        def daemon(place):
            # The shell's own child would outlive it and hold the runner's pipe.
            process = subprocess.Popen([str(self.root / place / NAME), "run"], cwd=self.root, stdin=subprocess.DEVNULL,
                                       start_new_session=True)
            self.addCleanup(process.wait)
            self.addCleanup(os.killpg, process.pid, signal.SIGKILL)
            time.sleep(0.3)
            return process.pid

        recorder = Recorder([str(self.root / "ours" / NAME)])
        self.assertIsNone(recorder.pid())
        daemon("theirs")
        self.assertEqual(self.refused(recorder.build), "unidentified")  # it is alone, so it was meant
        daemon("others")
        self.assertIsNone(recorder.build())
        ours = daemon("ours")
        self.assertEqual(recorder.pid(), ours)

    def test_a_command_that_leads_elsewhere_is_refused(self):
        self.binary()
        pid = self.running(str(self.root / NAME), "60")
        with mock.patch.object(Recorder, "pid", lambda _: pid):
            self.assertEqual(self.refused(Recorder([str(self.program("ssh")), "host", NAME]).build), "unidentified")


class ScoreTests(RootTests):
    def test_rows_that_cannot_be_read_are_told(self):
        home = Home(str(self.root / "mine"), WORDS, rounds=1)
        home.period("x", 1)
        home.append("results/ask.jsonl", {})
        (home.path / "results/ask.jsonl").write_bytes(b"bm90IG91cnM=\n")
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            score.show(score.score(home))
        self.assertIn("1 rows of the examiner's own files could not be read", out.getvalue())


if __name__ == "__main__":
    unittest.main()
