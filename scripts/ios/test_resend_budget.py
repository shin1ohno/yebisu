"""resend_budget.py: one job's proven resends and their limit (issue #142 stage 4, Owner decision 5)."""
import contextlib
import importlib.util
import io
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest

HERE = Path(__file__).parent
spec = importlib.util.spec_from_file_location("resend_budget", HERE / "resend_budget.py")
budget = importlib.util.module_from_spec(spec)
spec.loader.exec_module(budget)


def line(kind, id_="qa.p12.remote"):
    return "QA-RESEND " + json.dumps({"kind": kind, "id": id_, "reason": "proven lost", "time": 1.0})


class ParseTests(unittest.TestCase):
    def test_parse_reads_only_resend_lines(self):
        text = "\n".join(["Test Case started", line("press-retry"), "QAAX press qa.x confirmed",
                          "    t =  3.0s " + line("home-retry", "P2 after Home"), "QA-RESENDING is not a mark"])
        self.assertEqual([r["kind"] for r in budget.parse(text)], ["press-retry", "home-retry"])
        self.assertEqual(budget.parse(""), [])
        self.assertEqual(budget.parse(None), [])

    def test_a_broken_resend_line_still_counts(self):
        self.assertEqual(budget.parse("QA-RESEND {not json"), [{"kind": "unparsed", "line": "QA-RESEND {not json"}])


class JudgeTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.ledger = Path(temporary.name) / "target/sim-resends.jsonl"

    def ledger_with(self, *counts):
        for index, count in enumerate(counts):
            budget.append(self.ledger, f"check-{index}", [{"kind": "press-retry", "id": f"qa.{n}"} for n in range(count)])

    def test_up_to_the_limit_is_green_and_the_total_is_printed(self):
        for counts, total in (((0,), 0), ((1, 0), 1), ((1, 2, 0), 3)):
            with self.subTest(counts=counts):
                self.ledger.unlink(missing_ok=True)
                self.ledger_with(*counts)
                code, message = budget.judge(self.ledger)
                self.assertEqual(code, 0, message)
                self.assertIn(f"Simulator input resends in this job: {total} (limit 3)", message)

    def test_more_than_the_limit_fails_as_simulator_input_unstable(self):
        self.ledger_with(2, 0, 2)
        code, message = budget.judge(self.ledger)
        self.assertEqual(code, 1)
        self.assertTrue(message.startswith("Simulator input unstable: 4 proven resends in this job (limit 3): "), message)
        self.assertIn("check-2: press-retry qa.1", message)

    def test_whole_test_runs_sent_once_more_count_toward_the_limit(self):
        for index, kind in enumerate(budget.RUN_RETRIES * 2):
            budget.append(self.ledger, f"check-{index}", [{"kind": kind, "id": "UDID"}])
        code, message = budget.judge(self.ledger)
        self.assertEqual(code, 1)
        self.assertIn("4 proven resends in this job (limit 3)", message)

    def test_a_missing_or_empty_ledger_fails(self):
        code, message = budget.judge(self.ledger)
        self.assertEqual(code, 1)
        self.assertIn("no resend ledger", message)
        self.ledger.parent.mkdir(parents=True)
        self.ledger.write_text("")
        self.assertEqual(budget.judge(self.ledger)[0], 1)

    def test_a_test_run_sent_once_more_is_a_warning_on_the_job(self):
        script = HERE / "resend_budget.py"
        budget.append(self.ledger, "p10-check", [{"kind": "runner-retry", "id": "UDID", "reason": "class R2"}])
        budget.append(self.ledger, "p9-check", [{"kind": "press-retry", "id": "qa.x", "reason": "lost"}])
        result = subprocess.run([sys.executable, "-I", str(script), "judge", str(self.ledger)], capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual([l for l in result.stdout.splitlines() if l.startswith("::")],
                         ["::warning title=runner-retry::p10-check: class R2"])
        self.assertEqual(budget.warnings(self.ledger.with_name("missing.jsonl")), [])

    def test_a_check_with_no_resends_still_writes_its_line(self):
        resends = budget.record("sh1-152-check", "no resend here\n", ledger=self.ledger)
        self.assertEqual(resends, [])
        rows = [json.loads(row) for row in self.ledger.read_text().splitlines()]
        self.assertEqual(rows, [{"check": "sh1-152-check", "count": 0, "resends": [], "stuck": []}])

    def stuck_output(self, count):
        """What xcodebuild prints for `count` caught processes, in the format QAIdleGuard.swift prints."""
        guard = (HERE / "smoke-qa/Tests/QAIdleGuard.swift").read_text()
        template = re.search(r'format: "(QA-IDLE-.*)",\n', guard)[1].replace('\\"', '"')
        self.assertIn('late ? "LATE" : "STUCK"', guard)
        lines = [template.replace("%d", str(46036 + n)).replace("%.1f", "10.0").replace("%@", "STUCK", 1).replace("%@", "true")
                 for n in range(count)]
        return "\n".join(["    t =     1.00s Tap", *lines, lines[0].replace("STUCK", "LATE") if lines else "", ""])

    def test_a_stuck_animation_count_is_a_warning_and_not_a_resend(self):
        printed = io.StringIO()
        with contextlib.redirect_stdout(printed):
            resends = budget.record("sh1-152-check", self.stuck_output(budget.STUCK_LIMIT), ledger=self.ledger)
        self.assertEqual(resends, [])
        self.assertIn("QA-IDLE ledger: sh1-152-check 3 app process(es) with a stuck animation count", printed.getvalue())
        self.assertIn("[46036, 46037, 46038]", printed.getvalue())
        code, message = budget.judge(self.ledger)
        self.assertEqual(code, 0, "one check run")
        self.assertIn("Simulator input resends in this job: 0 (limit 3)", message)
        found = budget.warnings(self.ledger)
        self.assertEqual(len(found), 3)
        self.assertTrue(found[0].startswith("::warning title=idle-stuck::sh1-152-check: "), found[0])
        self.assertIn("app process 46036", found[0])

    def judged(self, *counts):
        """judge() for a job whose check runs caught `counts` processes each."""
        self.ledger.unlink(missing_ok=True)
        for index, count in enumerate(counts):
            budget.record(f"check-{index}", self.stuck_output(count), ledger=self.ledger)
        return budget.judge(self.ledger)

    def test_an_animation_that_never_ends_fails_the_job(self):
        """It is caught in every process, over all of the job's checks; UIKit's own fault never was."""
        code, message = self.judged(3, 0, 1)
        self.assertEqual(code, 1)
        self.assertTrue(message.startswith("App animation never ends: "), message)
        self.assertIn("4 app processes of this job, in 2 of 3 check runs (limit 3 processes", message)
        self.assertIn("check-2: 46036", message)

    def test_a_job_with_few_launches_fails_when_every_check_run_caught_one(self):
        """layout-smoke: P2, P3 and P10 each have one process that gets an event after its launch."""
        self.assertEqual(self.judged(1, 1, 1)[0], 1)
        for allowed in ((1, 1, 0), (3, 0), (1,)):
            with self.subTest(caught=allowed):
                self.assertEqual(self.judged(*allowed)[0], 0)

    def test_the_command_line_exit_code_is_the_verdict(self):
        self.ledger_with(4)
        script = HERE / "resend_budget.py"
        result = subprocess.run([sys.executable, "-I", str(script), "judge", str(self.ledger)], capture_output=True, text=True)
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("Simulator input unstable: 4 proven resends", result.stdout)

    def test_run_tee_streams_and_keeps_the_output(self):
        printed = io.StringIO()
        with contextlib.redirect_stdout(printed):
            code, output = budget.run_tee([sys.executable, "-c", "print('a'); print('" + line("pick-retry") + "')"])
        self.assertEqual(code, 0)
        self.assertEqual(output, printed.getvalue())
        self.assertEqual([r["kind"] for r in budget.parse(output)], ["pick-retry"])


if __name__ == "__main__":
    unittest.main()
