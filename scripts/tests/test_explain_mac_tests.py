"""scripts/explain-mac-tests.py: after a failed `just test` on macOS the job says why each test failed.

A stand-in for a libtest binary fails, crashes and hangs as told, so this needs no Mac.
"""
import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import re
import signal
import sys
import tempfile
import textwrap
import unittest
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
CI = (ROOT / ".github/workflows/ci.yml").read_text()
spec = importlib.util.spec_from_file_location("explain_mac_tests", ROOT / "scripts/explain-mac-tests.py")
explain = importlib.util.module_from_spec(spec)
spec.loader.exec_module(explain)

# Runs its tests by name as libtest does: the reasons come at the end, after a crash they never do.
BINARY = '''\
#!{python} -I
import os, pathlib, sys, time
tests = {tests!r}
if "--list" in sys.argv:
    print("".join(name + ": test\\n" for name in tests), end="")
    sys.exit()
asked = [a for a in sys.argv[1:] if not a.startswith("--")]
run = [name for name in tests if name in asked]
print("\\nrunning", len(run), "tests" if len(run) != 1 else "test", flush=True)
failed = []
alone = len(run) == 1 or "--test-threads=1" in sys.argv
for name in run:
    what = tests[name]
    if alone:
        print("test", name, "... a line of its own", flush=True)
    if what == "crash":
        os.kill(os.getpid(), {segv})
    if what == "hang":
        time.sleep(60)
    if what == "busy":
        # Fails when it runs beside itself.
        with (pathlib.Path(__file__).parent / "runs").open("a") as runs:
            runs.write("x")
            runs.flush()
            what = "fail" if runs.tell() > 1 else "ok"
    print(*[] if alone else ["test", name, "..."], "FAILED" if what == "fail" else "ok", flush=True)
    failed += [name] * (what == "fail")
if failed:
    print("\\nfailures:\\n")
    for name in failed:
        print("----", name, "stdout ----\\n::error::why", name, "failed\\n")
print("\\ntest result:", "FAILED." if failed else "ok.", len(run) - len(failed), "passed;", len(failed),
      "failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\\n")
sys.exit(101 if failed else 0)
'''

PROBE = "disk 2026-12-25T11:26:{second}+0000 free_bytes=1 free_GiB=100.000 late_s=0.0 load1=3.00 memory=unavailable\n"


def log(*parts, status=101):
    """As scripts/guarded.py writes it: a probe can come in the middle of a line."""
    return (PROBE.format(second="01") + "COMMAND ['cargo', 'fetch', '--locked']\nEXIT 0\n"
            + PROBE.format(second="02") + "COMMAND ['cargo', 'test', '--locked', '--workspace']\n"
            + "".join(parts) + f"EXIT {status}\n")


def section(name, lines, end=""):
    return f"     Running unittests src/main.rs (target/debug/deps/{name})\n\nrunning {lines.count('... ')} tests\n{lines}{end}"


class Case(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.reports = self.root / "DiagnosticReports"
        self.reports.mkdir()

    def binary(self, name, tests):
        path = self.root / "target/debug/deps" / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(BINARY.format(python=sys.executable, tests=tests, segv=int(signal.SIGSEGV)))
        path.chmod(0o755)
        return f"target/debug/deps/{name}"

    def explain(self, text, binaries, **limits):
        printed = io.StringIO()
        limits = {"COPIES": 3, **limits}
        with contextlib.redirect_stdout(printed), mock.patch.multiple(explain, **limits), \
                mock.patch.object(explain.Reports.show, "__defaults__", (0, 0)):
            summary = explain.explain(text, lambda: dict.fromkeys(binaries, self.root), self.root,
                                      self.root / "out", self.reports)
        return summary, printed.getvalue()


class ExplainTests(Case):
    def test_a_crash_hides_no_failure_text_and_no_later_test(self):
        app = self.binary("yebisu-1", {"a::fails": "fail", "a::fine": "ok", "b::crashes": "crash", "b::later": "fail",
                                       "c::last": "fail", "c::well": "ok"})
        other = self.binary("yebisu_et-2", {"x::one": "ok", "x::two": "fail"})
        done = "test a::fails ... FAILED\ntest a::fine ... " + PROBE.format(second="03") + "ok\n"
        end = f"error: test failed\n  process didn't exit successfully: `{app}` (signal: 11, SIGSEGV: invalid memory reference)\n"
        text = log(section("yebisu-1", done + "test b::crashes ... ", "\n" + end))
        summary, printed = self.explain(text, [app, other])
        self.assertEqual(summary, {"a::fails": "alone it failed", "b::crashes": "crashed (SIGSEGV)", "b::later": "failed",
                                   "c::last": "failed", "x::two": "failed"})
        for name in ("a::fails", "b::later", "c::last", "x::two"):
            self.assertIn(f"why {name} failed", printed)
        # A test's own output is no command to the runner.
        self.assertNotRegex(printed, r"(?m)^\s*::error")

    def test_a_test_that_fails_only_beside_others_says_why(self):
        app = self.binary("yebisu-1", {"a::busy": "busy"})
        end = "\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1s\n"
        summary, printed = self.explain(log(section("yebisu-1", "test a::busy ... FAILED\n", end)), [app])
        self.assertRegex(summary["a::busy"], r"^alone it passed; of 3 at once [23] did not$")
        self.assertIn("why a::busy failed", printed)

    def test_a_test_that_hangs_ends_at_the_limit(self):
        app = self.binary("yebisu-1", {"a::hangs": "hang", "b::next": "ok"})
        text = log(section("yebisu-1", "test a::hangs ... ", "\nerror: it was stopped\n"))
        summary, printed = self.explain(text, [app], GROUP=6)
        self.assertEqual(summary, {"a::hangs": "did not end in time"})
        self.assertIn("b: 1 ran, 0 failed\n", printed)

    def test_a_group_that_only_takes_long_goes_on(self):
        ran = []

        class Slow:
            def run(self, arguments, _limit):
                ran.append(arguments)
                names = arguments[arguments.index("--exact") + 1:]
                output = f"running {len(names)} tests\ntest {names[0]} ... ok\n"
                last = "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured\n"
                return (0, output + last) if len(names) == 1 else (None, output)

        with contextlib.redirect_stdout(io.StringIO()):
            found = explain.rest(Slow(), ["a::one", "a::three", "a::two"], None, explain.time.monotonic() + 60)
        self.assertEqual(found, ({}, []))
        self.assertEqual([len(arguments) for arguments in ran], [4, 3, 2])  # Never --test-threads=1.

    def test_what_does_not_fit_in_the_time_is_named(self):
        app = self.binary("yebisu-1", {"a::fails": "fail", "b::never": "ok"})
        text = log(section("yebisu-1", "test a::fails ... FAILED\ntest b::never ... ", "\n"))
        summary, printed = self.explain(text, [app], AGAIN=0, REST=0)
        self.assertEqual(summary, {"a::fails": "no time to run it again"})
        self.assertIn("No time for 1 tests of: b", printed)

    def test_a_log_without_a_failed_cargo_test_runs_nothing(self):
        for text in ("", log(status=0), log(status=0) + "COMMAND ['cargo', 'check']\nEXIT 101\n"):
            summary, printed = self.explain(text, [])
            self.assertEqual(summary, {})
            self.assertIn("the Rust tests are not what failed", printed)
        self.assertIn("before it ran a test", self.explain(log("error: could not compile\n"), [])[1])

    def test_a_test_that_runs_its_own_binary_ends_nothing(self):
        lines = "test a::one ... ok\n\nrunning 1 test\ntest a::two ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0\n"
        self.assertFalse(explain.finished("running 3 tests\n" + lines))
        whole = "running 3 tests\n" + lines + "test result: FAILED. 1 passed; 1 failed; 1 ignored; 0 measured\n"
        self.assertTrue(explain.finished(whole))


class ReportTests(Case):
    REPORT = {"exception": {"type": "EXC_BAD_ACCESS", "signal": "SIGSEGV", "subtype": "KERN_INVALID_ADDRESS at 0x0"},
              "asi": {"libsystem_malloc.dylib": ["freed twice"]}, "faultingThread": 1,
              "usedImages": [{"name": "yebisu-1"}, {"name": "libsystem_c.dylib"}],
              "threads": [{"name": "main", "frames": [{"imageIndex": 1, "imageOffset": 4}]},
                          {"name": "guard::quits", "triggered": True, "frames": [
                              {"imageIndex": 0, "symbol": "quit", "symbolLocation": 8, "sourceFile": "test_context.rs",
                               "sourceLine": 245}, {"imageIndex": 1, "imageOffset": 255}]}]}

    def write(self, name, body=None):
        (self.reports / name).write_text('{"app_name":"yebisu-1"}\n' + json.dumps(body or self.REPORT))

    def test_the_crashed_thread_is_printed_and_the_report_kept(self):
        app = self.binary("yebisu-1", {"a::quits": "ok"})
        self.write("yebisu-1-2026-12-25-112056.ips")
        self.write("SpringBoard-2026-12-25-112056.ips")
        printed = self.explain(log(section("yebisu-1", "test a::quits ... ", "\n")), [app])[1]
        for line in ("EXC_BAD_ACCESS SIGSEGV KERN_INVALID_ADDRESS at 0x0", "libsystem_malloc.dylib: freed twice", "thread guard::quits",
                     "  0 yebisu-1 quit + 8 (test_context.rs:245)", "  1 libsystem_c.dylib 0xff"):
            self.assertIn(line + "\n", printed)
        self.assertNotIn("thread main", printed)
        self.assertNotIn("::group::Crash report SpringBoard", printed)
        self.assertTrue((self.root / "out/crash-reports/yebisu-1-2026-12-25-112056.ips").exists())

    def test_a_report_older_than_the_run_is_not_shown(self):
        app = self.binary("yebisu-1", {"a::quits": "ok"})
        self.write("yebisu-old.ips")
        os.utime(self.reports / "yebisu-old.ips", (1_000_000_000, 1_000_000_000))
        printed = self.explain(log(section("yebisu-1", "test a::quits ... ", "\n")), [app])[1]
        self.assertNotIn("yebisu-old", printed)
        self.assertIn("No crash report in", printed)

    def test_a_report_that_cannot_be_read_says_so(self):
        for text in ("", "{}", "{}\n[]", '{}\n{"threads": []}'):
            (self.reports / "yebisu.ips").write_text(text)
            lines = explain.crash_reports.crashed_thread(self.reports / "yebisu.ips")
            self.assertEqual(len(lines), 1)
            self.assertTrue(lines[0].startswith("unreadable report: "), lines)


class WorkflowTests(unittest.TestCase):
    def test_the_job_explains_a_failure_and_stays_failed(self):
        job = re.search(r"^  check-mac-tests:\n(.*?)(?=^  [a-z][a-z0-9-]*:\n)", CI, re.S | re.M)[1]
        steps = re.split(r"^      - ", re.sub(r"^\s*#.*\n", "", job, flags=re.M), flags=re.M)[1:]
        names = [step.split("\n", 1)[0] for step in steps]
        self.assertEqual(names[-3:], ["name: Test", "name: Explain the failure", "name: Upload the failure"])
        test, reason, upload = steps[-3:]
        self.assertEqual(test, "name: Test\n        run: just test\n")
        self.assertEqual(reason, textwrap.dedent("""\
            name: Explain the failure
                    if: failure()
                    timeout-minutes: 17
                    run: python3 scripts/explain-mac-tests.py
            """))
        self.assertIn("        if: failure()\n        uses: actions/upload-artifact@v4\n", upload)
        for path in ("target/mac-tests/", "target/disk.log"):
            self.assertIn(f"            {path}\n", upload)
        # Both parts and the wait for reports fit in the step, and the step in the job.
        self.assertLess(explain.AGAIN + explain.REST + 60, 17 * 60)


if __name__ == "__main__":
    unittest.main()
