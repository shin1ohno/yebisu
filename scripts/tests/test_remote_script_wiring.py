"""Issue 240 fence: every script goes to a host through `remote_sh::command`.

sshd starts a command with the login shell, which may not read a POSIX script.
The senders are compiled by the iOS build alone, so host tests cannot call them.
"""

from pathlib import Path
import re
import unittest

SRC = Path(__file__).resolve().parents[2] / "crates/yebisu/src"
HELPER = "remote_sh.rs"
# The P15 reader sends one program with single-quoted words of its own, byte for byte.
DIALS = ["core/dial.rs", "host_settings/collector.rs"]


def users(pattern):
    """The non-test sources that use `pattern`."""
    return sorted(
        str(path.relative_to(SRC))
        for path in SRC.rglob("*.rs")
        if not path.name.endswith("_tests.rs")
        and re.search(pattern, path.read_text(encoding="utf-8"))
    )


class RemoteScriptWiringTests(unittest.TestCase):
    def test_only_the_helper_runs_a_command_on_a_host(self):
        self.assertEqual(users(r"\brun_ssh_command\("), [HELPER])
        self.assertEqual(users(r"\brun_remote\("), [])

    def test_only_the_dial_opens_an_exec_and_it_wraps_its_script(self):
        self.assertEqual(users(r"\bexec_via\("), DIALS)
        self.assertEqual(users(r"\bexec_ssh_stream\("), DIALS[:1])
        dial = (SRC / DIALS[0]).read_text(encoding="utf-8")
        self.assertIn("let command = crate::remote_sh::command(script);", dial)
        self.assertEqual(dial.count("&command"), 2)


if __name__ == "__main__":
    unittest.main()
