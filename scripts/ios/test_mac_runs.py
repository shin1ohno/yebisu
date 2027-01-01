"""Tests for mac_runs.py: what the log of `just mac` is read for, and what is kept.

    python3 -B -m unittest discover -s scripts/ios -p 'test_mac_runs.py'
"""
import contextlib
import datetime
import io
import json
import os
from pathlib import Path
import plistlib
import sys
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import device_session  # noqa: E402
import mac_runs  # noqa: E402

UDID = "0000ABCD-000A1B2C3D4E5F60"
CALL = "COMMAND ['env', 'CARGO_INCREMENTAL=1', 'bash', 'scripts/ios/mac.sh', '--bundle-id', 'com.shin1ohno.yebisu', '--team', 'TEAMID1234'"
REGISTER = CALL + ", '--register-device', '--register-only']"
INSTALL = CALL + ", '--wait', '5']"
USING = f"Using this Mac (Provisioning UDID {UDID})"
SIGNED = "Bundled and signed com.shin1ohno.yebisu (1) for a device with identity Apple Development: Owner Name"
MOVING = "Moving /Applications/yebisu.app to the Trash; macOS asks you to authenticate"
REFUSED = ("error: just mac failed at step install: Finder did not move /Applications/yebisu.app to the Trash "
           "(authentication canceled or Finder failed); nothing was installed, run 'just mac' again")
STILL = ("error: just mac failed at step install: /Applications/yebisu.app is still installed after Finder reported "
         "success; nothing was installed")
INSTALLED = "Installed com.shin1ohno.yebisu as /Applications/yebisu.app/Wrapper/yebisu.app"


def log(*commands):
    return "\n".join(line for command in commands for line in command) + "\n"


class Runs(unittest.TestCase):
    def test_each_run_is_read_by_itself(self):
        whole = [INSTALL, USING, SIGNED, "disk 2027-01-01 free_bytes=1", MOVING, MOVING.replace("yebisu.app", "yebisu 2.app"),
                 INSTALLED, "EXIT 0"]
        refused = [INSTALL, USING, SIGNED, MOVING, "execution error: Not authorized (-1743)", REFUSED, "EXIT 3"]
        still = [INSTALL, USING, SIGNED, MOVING, STILL, "EXIT 3"]
        other = ["COMMAND ['cargo', 'test']", INSTALLED, "EXIT 1"]
        found = mac_runs.runs(log(whole, other, refused, still))
        self.assertEqual([(one["exit"], one["moved"], one["not_moved"], one["still_there"], one["installed"]) for one in found],
                         [(0, 2, 0, False, True), (3, 0, 1, False, False), (3, 0, 0, True, False)])
        self.assertEqual([one["not_allowed"] for one in found], [False, True, False])
        self.assertEqual([one["failed_at"] for one in found], [None, "install", "install"])
        self.assertTrue(all(one["signed"] for one in found))

    def test_two_commands_at_once_leave_the_end_open(self):
        other = ["COMMAND ['cargo', 'test']", "EXIT 1", "EXIT 0"]
        found = mac_runs.blocks(log([INSTALL, SIGNED], other))
        self.assertEqual([status for _, _, status in found], [None, None])
        # One that was killed has no end, and the next one is whole.
        found = mac_runs.blocks(log([INSTALL], [INSTALL, "EXIT 0"]))
        self.assertEqual([status for _, _, status in found], [None, 0])


class Kept(unittest.TestCase):
    """The whole way, with a made `security`, `osascript`, `sysctl` and Trash."""

    def setUp(self):
        temporary = tempfile.TemporaryDirectory(prefix="yebisu-mac-runs-")
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.profile = self.root / "one profile.mobileprovision"
        tools = self.root / "tools"
        tools.mkdir()
        scripts = {"security": 'for last; do :; done\ncat "$last"\n', "osascript": "echo 3\n",
                   "sysctl": 'case "$2" in hw.model) echo Mac16,10 ;; *) echo 26.1 ;; esac\n'}
        for name, body in scripts.items():
            (tools / name).write_text("#!/bin/sh\n" + body)
            (tools / name).chmod(0o755)
        path = os.environ["PATH"]
        os.environ["PATH"] = f"{tools}{os.pathsep}{path}"
        self.addCleanup(os.environ.__setitem__, "PATH", path)
        self.tools = tools

    def provisioned(self, *devices):
        now = datetime.datetime.now()
        self.profile.write_bytes(plistlib.dumps({
            "Name": "x", "UUID": "u", "TeamIdentifier": ["TEAMID1234"], "ExpirationDate": now + datetime.timedelta(days=9),
            "CreationDate": now, "ProvisionedDevices": list(devices), "DeveloperCertificates": [b"x"],
            "Entitlements": {"application-identifier": "TEAMID1234.com.shin1ohno.yebisu", "get-task-allow": True}}))

    def registration(self):
        return log([REGISTER, USING, f"profile: {self.profile}", "EXIT 0"])

    def test_the_profile_is_asked_whether_it_lists_this_mac(self):
        self.assertIsNone(mac_runs.runs(self.registration())[0]["lists_this_mac"], "no such file")
        self.provisioned("0000ABCD-0000000000000000")
        self.assertIs(mac_runs.runs(self.registration())[0]["lists_this_mac"], False)
        self.provisioned(UDID)
        self.assertIs(mac_runs.runs(self.registration())[0]["lists_this_mac"], True)

    def test_answers_and_counts_are_kept_and_no_name(self):
        self.provisioned(UDID)
        written = self.root / "disk.log"
        written.write_text(self.registration() + log([INSTALL, USING, SIGNED, MOVING, INSTALLED, "EXIT 0"]))
        said = iter(["y", "n", "", "what"])
        folder = mac_runs.keep(self.root / "out", written, lambda question: next(said), now=0)
        self.assertEqual(folder.name, "19700101T000000Z")
        facts = json.loads((folder / "mac.json").read_text())
        self.assertEqual(facts["answers"], {"asked_first": True, "asked_again": False, "authenticated": None, "did_more": None})
        self.assertEqual((facts["trash"], len(facts["runs"])), (3, 2))
        results = json.loads((folder / "results.json").read_text())
        self.assertEqual((results["build"]["model"], results["build"]["environment"]), ("Mac16,10", "mac"))
        self.assertRegex(results["build"]["commit"], r"[0-9a-f]{40}(-dirty)?\Z")
        text = (folder / "mac.json").read_text() + (folder / "results.json").read_text()
        for name in (UDID, "TEAMID1234", "Owner", "/Applications", str(self.root)):
            self.assertNotIn(name, text)

    def test_a_trash_that_cannot_be_counted_is_not_empty(self):
        for body in ("exit 1\n", "echo nothing\n"):
            (self.tools / "osascript").write_text("#!/bin/sh\n" + body)
            self.assertIsNone(mac_runs.in_the_trash())

    def test_without_a_run_nobody_is_asked(self):
        written = self.root / "disk.log"
        written.write_text("COMMAND ['cargo', 'test']\nEXIT 0\n")
        with contextlib.redirect_stderr(io.StringIO()) as said:
            self.assertEqual(device_session.main(["mac", str(self.root / "out"), "--log", str(written)]), 1)
        self.assertIn("no run of just mac", said.getvalue())
        self.assertFalse((self.root / "out").exists())


if __name__ == "__main__":
    unittest.main()
