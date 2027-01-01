"""Issue 240 fence: every script goes to a host through `remote_sh::command`.

sshd starts a command with the login shell, which may not read a POSIX script.
The senders are compiled by the iOS build alone, so host tests cannot call them.
"""

from pathlib import Path
import re
import unittest

SRC = Path(__file__).resolve().parents[2] / "crates/yebisu/src"
HELPER = "core/remote.rs"
# The settings reader opens its own exec, on the route its dial resolved.
DIALS = ["core/dial.rs", "host_settings/collector.rs"]
# A photo for a Herdr 1 host goes over a stream of its own.
UPLOAD = "shell/compose_sheet/host_files.rs"
# A file or folder a person tapped is longer than the helper's 64 KiB.
FILES = "host_files/ssh.rs"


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
        # The SDK's own call has the helper's name: only its path tells them apart.
        sdk = r"sheprd_client::(\{[^}]*\b)?run_ssh_command\b"
        self.assertEqual(users(sdk), [HELPER])
        bare = r"(?<!remote::)(?<!sheprd_client::)(?<!fn )\brun_ssh_command\("
        self.assertEqual(users(bare), [])
        self.assertEqual(users(r"\brun_remote\("), [])

    def test_the_helper_wraps_its_script(self):
        helper = (SRC / HELPER).read_text(encoding="utf-8")
        self.assertEqual(helper.count("let command = crate::remote_sh::command(script);"), 2)
        self.assertEqual(helper.count("sheprd_client::run_ssh_command("), 1)
        self.assertIn("sheprd_client::run_ssh_command(host, &command,", helper)
        self.assertEqual(helper.count("sheprd_client::exec_ssh_stream("), 1)
        self.assertIn("sheprd_client::exec_ssh_stream(host, &command)", helper)
        # Neither reaches the network for the demo's host.
        for call in ("run_ssh_command", "exec_ssh_stream"):
            before = helper.split(f"sheprd_client::{call}(host")[0]
            self.assertIn("refuse_demo(host)", before.rsplit("pub(", 1)[1])

    def test_only_these_open_an_exec_and_each_wraps_its_script(self):
        self.assertEqual(users(r"\bexec_via\("), DIALS)
        self.assertEqual(users(r"\bexec_ssh_stream\("), [DIALS[0], HELPER, FILES, UPLOAD])
        upload = (SRC / UPLOAD).read_text(encoding="utf-8")
        self.assertIn("let command = crate::remote_sh::command(&command(", upload)
        self.assertEqual(upload.count("&command)"), 1)
        reader = (SRC / "host_settings/command.rs").read_text(encoding="utf-8")
        self.assertIn("let command = crate::remote_sh::command(&script);", reader)
        self.assertEqual(reader.count("Ok(command)"), 1)
        files = (SRC / FILES).read_text(encoding="utf-8")
        self.assertIn("let command = crate::remote_sh::command(script);", files)
        self.assertEqual(files.count("&command)"), 1)
        self.assertIn("refuse_demo(host)", files.split("sheprd_client::exec_ssh_stream(")[0])
        dial = (SRC / DIALS[0]).read_text(encoding="utf-8")
        self.assertIn("let command = crate::remote_sh::command(script);", dial)
        self.assertEqual(dial.count("&command"), 2)


if __name__ == "__main__":
    unittest.main()
