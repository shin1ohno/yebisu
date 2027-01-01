"""The real installation is tried on a machine that is thrown away, and nowhere else."""

import io
import sys
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "recorder"))

import install_tests


class Where(unittest.TestCase):
    def test_it_touches_no_machine_that_somebody_keeps(self):
        for variables in ({}, {"CI": "true"}, {"RUNNER_ENVIRONMENT": "self-hosted"}):
            with (
                mock.patch.dict("os.environ", variables, clear=True),
                mock.patch.object(install_tests.subprocess, "run") as run,
                redirect_stdout(io.StringIO()) as said,
            ):
                self.assertEqual(install_tests.main(), 0)
            run.assert_not_called()
            self.assertIn("GitHub's only", said.getvalue())

    def test_a_runner_of_github_is_thrown_away(self):
        self.assertTrue(install_tests.is_thrown_away({"RUNNER_ENVIRONMENT": "github-hosted"}))


class Service(unittest.TestCase):
    def test_the_process_of_the_service(self):
        launchd = "gui/501/x = {\n\tstate = running\n\tprogram = /a/b\n\tpid = 4242\n\tlast exit code = 0\n}"
        self.assertEqual(install_tests.pid_in(launchd), 4242)
        self.assertEqual(install_tests.pid_in("MainPID=77\nLoadState=loaded\n"), 77)
        for none in ("", "MainPID=0\nLoadState=loaded", "\tstate = waiting\n"):
            self.assertEqual(install_tests.pid_in(none), 0)


if __name__ == "__main__":
    unittest.main()
