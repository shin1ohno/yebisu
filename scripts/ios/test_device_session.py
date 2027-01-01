"""Tests for `device.sh --session`, `--session-results` and device_session.py.

    python3 -I -B -m unittest discover -s scripts/ios -p 'test_device_session.py'

A fake xcrun answers devicectl's commands and copies a directory of this test
for the iPad's; provision.sh and bundle.sh only write down how they were called.
"""

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import textwrap
import unittest

HERE = Path(__file__).resolve().parent
REPOSITORY = HERE.parents[1]
BUNDLE = "com.shin1ohno.yebisu"
IPAD = {
    "identifier": "AAAAAAAA-0000-0000-0000-000000000001",
    "connectionProperties": {"pairingState": "paired", "tunnelState": "connected"},
    "deviceProperties": {"name": "Studio iPad", "developerModeStatus": "enabled"},
    "hardwareProperties": {"deviceType": "iPad", "platform": "iOS", "reality": "physical",
                           "udid": "00000000-000000000000000A"},
}
XCRUN = r'''#!/usr/bin/env python3
import json, os, pathlib, shutil, sys
args = sys.argv[1:]
root = pathlib.Path(os.environ["SESSION_TEST_ROOT"])
with open(root / "calls.jsonl", "a") as log:
    log.write(json.dumps(args) + "\n")
def option(name):
    return args[args.index(name) + 1]
def answer(document):
    pathlib.Path(option("--json-output")).write_text(json.dumps(document))
if args[1:3] == ["list", "devices"]:
    answer(json.loads((root / "devices.json").read_text()))
elif args[1:4] == ["device", "copy", "from"]:
    source = root / "container" / option("--source")
    failure = os.environ.get("SESSION_TEST_COPY_ERROR")
    if failure or not source.exists():
        code = int(failure or "7000")
        answer({"error": {"code": code}})
        print(f"ERROR: CoreDeviceError error {code}", file=sys.stderr)
        sys.exit(1)
    target = pathlib.Path(option("--destination"))
    if os.environ.get("SESSION_TEST_NESTED"):
        target = target / source.name
    if source.is_dir():
        shutil.copytree(source, target)
    else:
        shutil.copy(source, target)
    answer({"info": {"outcome": "success"}})
elif args[1:4] == ["device", "process", "launch"]:
    answer({"result": {"process": {"processIdentifier": 7}}})
elif args[1:4] == ["device", "info", "processes"]:
    answer({"result": {"runningProcesses": [{"processIdentifier": 7}]}})
elif args[1:4] == ["device", "install", "app"]:
    answer({"result": {}})
else:
    sys.exit(64)
'''


class DeviceSessionTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(prefix="yebisu-session-")
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        tools = self.root / "tools"
        tools.mkdir()
        (tools / "xcrun").write_text(XCRUN)
        (tools / "xcrun").chmod(0o755)
        (self.root / "devices.json").write_text(json.dumps({"result": {"devices": [IPAD]}}))
        self.container = self.root / "container"
        environment = {key: value for key, value in os.environ.items()
                       if not key.startswith(("HERDR_IOS_", "YEBISU_", "GIT_"))}
        self.env = {**environment, "PATH": f"{tools}{os.pathsep}{os.environ['PATH']}",
                    "SESSION_TEST_ROOT": str(self.root), "GIT_CONFIG_GLOBAL": os.devnull,
                    "GIT_CONFIG_NOSYSTEM": "1"}
        self.tree = self.scripted_tree()

    def scripted_tree(self):
        """A committed checkout whose provision.sh and bundle.sh log their arguments and commit."""
        tree = self.root / "tree"
        scripts = tree / "scripts/ios"
        scripts.mkdir(parents=True)
        for name in ("device.sh", "devicectl.py", "device_session.py"):
            shutil.copy(HERE / name, scripts / name)
        location = tree / "crates/yebisu/src/log-location.txt"
        location.parent.mkdir(parents=True)
        shutil.copy(REPOSITORY / "crates/yebisu/src/log-location.txt", location)
        log = self.container / location.read_text().strip()
        log.parent.mkdir(parents=True)
        log.write_text("{}\n")
        for name, output in (("provision.sh", "/isolated/profile"), ("bundle.sh", "/isolated/app")):
            (scripts / name).write_text(textwrap.dedent(f'''
                python3 -c 'import json, os, sys
                print(json.dumps([sys.argv[1:], os.environ.get("YEBISU_COMMIT")]))' \\
                  {name} "$@" >>"$SESSION_TEST_ROOT/scripts.jsonl"
                echo {output}
            ''').replace("\n    ", "\n"))
        (tree / ".gitignore").write_text("target/\n")
        self.git(tree, "init", "-q")
        self.git(tree, "add", "-A")
        self.git(tree, "-c", "user.name=t", "-c", "user.email=t@example.invalid", "commit", "-qm", "t")
        return tree

    def git(self, tree, *args):
        return subprocess.run(["git", "-C", str(tree), *args], env=self.env, check=True,
                              capture_output=True, text=True).stdout.strip()

    def run_device(self, *args):
        return subprocess.run(["bash", str(self.tree / "scripts/ios/device.sh"), *args],
                              env=self.env, text=True, capture_output=True, check=False)

    def build(self, *args):
        result = self.run_device("--team", "TEAMID1234", "--bundle-id", BUNDLE, "--wait", "0", *args)
        lines = (self.root / "scripts.jsonl").read_text().splitlines()
        bundle, commit = [json.loads(line) for line in lines if json.loads(line)[0][0] == "bundle.sh"][-1]
        return result, bundle, commit

    def device_calls(self, *prefix):
        path = self.root / "calls.jsonl"
        calls = [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []
        return [call for call in calls if call[1:1 + len(prefix)] == list(prefix)]

    def record(self, name, finished=True, status="pass"):
        session = self.container / "Documents/device-check" / name
        (session / "owner").mkdir(parents=True)
        (session / "owner/yebisu-settings.json").write_text("{}")
        (session / "events.jsonl").write_text('{"ms":0,"seq":1,"k":"launch","pid":1}\n')
        (session / "results.json").write_text(json.dumps({
            "build": {"commit": "0123456789abcdef", "environment": "device"},
            "finished": finished, "claims": [], "items": [{"item": "a", "status": status}],
        }))
        return session

    def test_a_session_build_has_the_feature_and_the_clean_commit(self):
        result, bundle, commit = self.build("--session")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(bundle[bundle.index("--features") + 1], "device-check")
        self.assertEqual(bundle[bundle.index("--bundle-id") + 1], BUNDLE)
        self.assertIn("--release", bundle)
        self.assertEqual(commit, self.git(self.tree, "rev-parse", "HEAD"))
        self.assertTrue(self.device_calls("device", "install", "app"))

    def test_changes_no_commit_holds_are_named(self):
        with (self.tree / "scripts/ios/devicectl.py").open("a") as script:
            script.write("\n")
        result, _, commit = self.build("--session")
        self.assertEqual(commit, self.git(self.tree, "rev-parse", "HEAD") + "-dirty")
        self.assertIn("uncommitted", result.stderr)

    def test_a_normal_build_has_none_of_it(self):
        result, bundle, commit = self.build()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotIn("--features", bundle)
        self.assertIsNone(commit)

    def test_a_session_without_a_commit_is_not_built(self):
        shutil.rmtree(self.tree / ".git")
        result = self.run_device("--session", "--team", "TEAMID1234")
        self.assertEqual(result.returncode, 1)
        self.assertIn("needs the commit", result.stderr)
        self.assertFalse((self.root / "scripts.jsonl").exists())

    def test_a_session_does_not_go_with_a_built_app(self):
        result = self.run_device("--session", "--app", str(self.root))
        self.assertEqual(result.returncode, 2)
        self.assertFalse(self.device_calls())

    def test_results_are_collected_without_the_owners_settings(self):
        self.record("20260101T000000Z", finished=False, status="fail")
        self.record("20260102T000000Z")
        target = self.root / "collected"
        kept = target / "20250101T000000Z"
        kept.mkdir(parents=True)
        for nested in ("", "1"):
            self.env["SESSION_TEST_NESTED"] = nested
            result = self.run_device("--session-results", str(target))
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(result.stdout.splitlines(), [
                "20260101T000000Z: unfinished, device, commit 0123456789ab, 1 fail",
                "20260102T000000Z: finished, device, commit 0123456789ab, 1 pass",
            ])
            self.assertEqual(sorted(path.name for path in target.iterdir()),
                             ["20250101T000000Z", "20260101T000000Z", "20260102T000000Z"])
            files = sorted(path.name for path in (target / "20260102T000000Z").iterdir())
            self.assertEqual(files, ["events.jsonl", "results.json"])
        copy = self.device_calls("device", "copy", "from")[0]
        self.assertEqual(copy[copy.index("--source") + 1], "Documents/device-check")
        self.assertEqual(copy[copy.index("--domain-identifier") + 1], BUNDLE)
        for command in ("install", "process"):
            self.assertFalse(self.device_calls("device", command), "only a copy")

    def test_a_session_on_the_ipad_replaces_its_older_copy_whole(self):
        session = self.record("20260101T000000Z", finished=False)
        (session / "state.json").write_text("{}")
        target = self.root / "collected"
        self.assertEqual(self.run_device("--session-results", str(target)).returncode, 0)
        self.assertTrue((target / "20260101T000000Z/state.json").exists())
        (session / "state.json").unlink()
        self.assertEqual(self.run_device("--session-results", str(target)).returncode, 0)
        self.assertFalse((target / "20260101T000000Z/state.json").exists())

    def test_no_session_yet_and_a_failed_copy_are_told_apart(self):
        target = self.root / "collected"
        result = self.run_device("--session-results", str(target))
        self.assertEqual(result.returncode, 1)
        self.assertIn("no device session is on", result.stderr)
        self.env["SESSION_TEST_COPY_ERROR"] = "4000"
        result = self.run_device("--session-results", str(target))
        self.assertEqual(result.returncode, 1)
        self.assertIn("could not copy", result.stderr)
        self.assertNotIn("no device session", result.stderr)
        self.assertFalse(target.exists())

    def test_unreadable_results_are_said_and_kept(self):
        session = self.record("20260101T000000Z")
        (session / "results.json").write_text("{")
        target = self.root / "collected"
        result = self.run_device("--session-results", str(target))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("results unreadable", result.stdout)
        self.assertTrue((target / "20260101T000000Z/events.jsonl").exists())


class RecipeTests(unittest.TestCase):
    def recipe(self, header):
        lines = (REPOSITORY / "justfile").read_text().splitlines()
        return lines[lines.index(header) + 1].strip()

    def test_a_session_build_differs_from_ipad_only_in_the_session(self):
        self.assertEqual(self.recipe("ipad-session:").replace(" --session", ""), self.recipe("ipad:"))
        self.assertIn('--session-results "$PWD/target/device-check"', self.recipe("ipad-session-results:"))

    def test_the_app_writes_where_the_script_reads(self):
        runner = (REPOSITORY / "crates/yebisu/src/device_check/runner.rs").read_text()
        self.assertIn('.join("Documents").join("device-check")', runner)
        self.assertIn("--source Documents/device-check", (HERE / "device.sh").read_text())


if __name__ == "__main__":
    unittest.main()
