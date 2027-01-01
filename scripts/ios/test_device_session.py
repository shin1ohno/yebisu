"""Tests for `device.sh --session`, `--session-results` and device_session.py.

    python3 -I -B -m unittest discover -s scripts/ios -p 'test_device_session.py'

A fake xcrun answers devicectl's commands and copies a directory of this test
for the iPad's; provision.sh and bundle.sh only write down how they were called.
"""

import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
import tempfile
import textwrap
import unittest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import device_session  # noqa: E402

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
elif args[1:4] == ["device", "info", "apps"] and (root / "apps.json").exists():
    answer(json.loads((root / "apps.json").read_text()))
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
        for name in ("device.sh", "devicectl.py", "device_session.py", "mac.py", "mac_runs.py", "profile.py"):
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
            self.assertEqual(files, ["events.jsonl", "mac.json", "results.json"])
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


OLD = "com.example.old"
TEAM = "TEAMID1234"
# What `just ipad-session` leaves in target/disk.log, without the build.
LOG = f"""disk 2027-01-01 free_bytes=1
COMMAND ['env', 'CARGO_INCREMENTAL=1', 'bash', 'scripts/ios/device.sh', '--device', 'M5', '--bundle-id', '{BUNDLE}', '--team', '{TEAM}']
Installed {BUNDLE} on M5
EXIT 1
COMMAND ['env', 'CARGO_INCREMENTAL=1', 'bash', 'scripts/ios/device.sh', '--session', '--device', 'M5', '--bundle-id', '{BUNDLE}', '--team', '{TEAM}']
Using M5 (AAAA, UDID BBBB, connected)
Xcode provisioned {TEAM}.{BUNDLE}: /p
Bundled and signed {BUNDLE} (1) for a device with identity Apple
Installed {BUNDLE} on M5
state:      running (pid 7)
log:        /Users/o/yebisu/target/ios-device/yebisu/yebisu.jsonl
disk 2027-01-01 free_bytes=1
EXIT 0
"""
RECIPE = f"""ipad:
    python3 scripts/guarded.py env CARGO_INCREMENTAL=1 bash scripts/ios/device.sh --device M5 --bundle-id {BUNDLE} --team {TEAM}

other:
    true
"""


def entitlements(bundle_id, **more):
    return {"application-identifier": f"{TEAM}.{bundle_id}", "get-task-allow": True,
            "keychain-access-groups": [f"{TEAM}.{bundle_id}"], **more}


class InstallFacts(unittest.TestCase):
    """What is kept of an install: answers, and nothing that names anybody."""

    def setUp(self):
        temporary = tempfile.TemporaryDirectory(prefix="yebisu-install-")
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        (self.root / "justfile").write_text(RECIPE)

    def logged(self, text=LOG, pid=7):
        recipe = device_session.is_recipe
        device_session.is_recipe = lambda command: recipe(command, self.root / "justfile")
        try:
            return device_session.logged(text, pid)
        finally:
            device_session.is_recipe = recipe

    def test_the_log_answers_for_the_last_session_only(self):
        self.assertEqual(self.logged(), {
            "recipe": True, "signed": True, "provisioned": "xcode", "wanted": True, "installed": True,
            "state": "running", "log_path": True, "exit": 0})
        self.assertEqual(self.logged("nothing"), {})
        self.assertEqual(self.logged(LOG.replace("'--session', ", "")), {})

    def test_each_missing_line_is_noticed(self):
        for old, new, fact, value in (
                ("'--session', '--device'", "'--session', '--dev', '--device'", "recipe", False),
                ("Using M5 (", "Using Other (", "wanted", False),
                ("Xcode provisioned", "error: Xcode could not provision", "provisioned", "failed"),
                ("Xcode provisioned", "Using provisioning profile", "provisioned", "existing"),
                (f"Bundled and signed {BUNDLE}", "Bundled and signed com.example.x", "signed", False),
                ("state:      running (pid 7)", "state:      exited", "state", "exited"),
                ("ios-device/yebisu/yebisu.jsonl", "elsewhere/yebisu.jsonl", "log_path", False),
                ("EXIT 0", "EXIT 4", "exit", 4),
                ("EXIT 0\n", "", "exit", None)):
            self.assertEqual(self.logged(LOG.replace(old, new))[fact], value, new)
        other = LOG.replace(f"Installed {BUNDLE} on M5\nstate", "state")
        self.assertFalse(self.logged(other)["installed"], "the earlier install does not count")

    def test_a_later_install_says_nothing_of_the_one_on_record(self):
        """install.json is written at the end of an install, so a later one that
        never came so far leaves the facts of the one before."""
        later = LOG[LOG.rindex("COMMAND"):]
        failed = (later.replace("Xcode provisioned", "error: Xcode could not provision").split("Bundled")[0] + "EXIT 1\n")
        other = later.replace("pid 7", "pid 9").replace("Xcode provisioned", "Using provisioning profile")
        for after in (failed, other):
            self.assertEqual(self.logged(LOG + after), self.logged(LOG), after)
        self.assertEqual(self.logged(LOG + failed, pid=9), {}, "that install is not in the log any more")
        gone = LOG.replace("running (pid 7)", "exited")
        self.assertEqual(self.logged(gone)["state"], "exited")
        self.assertEqual(self.logged(gone + failed), {}, "nobody can say which of them exited")

    def test_two_signatures_are_compared_without_their_names(self):
        own, old = entitlements(BUNDLE), entitlements(OLD)
        facts = device_session.compare(own, old, OLD)
        self.assertEqual(facts, {"compared": True, "own_groups": "one", "identities_differ": True,
                                 "shared_groups": 0, "same_but_identity": True})
        shared = [f"{TEAM}.{BUNDLE}", f"{TEAM}.{OLD}"]
        facts = device_session.compare(entitlements(BUNDLE, **{"keychain-access-groups": shared}), old, OLD)
        self.assertEqual((facts["own_groups"], facts["shared_groups"], facts["same_but_identity"]), ("others", 1, False))
        facts = device_session.compare(entitlements(BUNDLE, **{"com.apple.extra": True}), old, OLD)
        self.assertFalse(facts["same_but_identity"])
        self.assertFalse(device_session.compare(own, own, BUNDLE)["identities_differ"])
        self.assertFalse(device_session.compare(own, None, "")["compared"])
        self.assertFalse(device_session.compare(None, old, OLD)["compared"])

    def test_an_install_is_kept_and_joined_to_the_session_it_started(self):
        target, out, work = self.root / "sessions", self.root / "out", self.root / "work"
        for folder in (out, work):
            folder.mkdir()
        (out / "launch.json").write_text(json.dumps({"result": {"process": {"processIdentifier": 7}}}))
        (out / "yebisu.jsonl").write_text('{"pid": 3}\nnot json\n{"pid": 7}\n')
        ipad = json.loads(json.dumps(IPAD))
        ipad["hardwareProperties"].update(productType="iPad16,6", marketingName="iPad Pro 13-inch (M4)")
        (work / "devices.json").write_text(json.dumps({"result": {"devices": [ipad]}}))
        apps = {"result": {"apps": [{"bundleIdentifier": OLD, "bundleVersion": "9", "version": "1.2"},
                                    {"bundleIdentifier": BUNDLE, "bundleVersion": "1", "version": "0.1"}]}}
        (work / "apps.json").write_text(json.dumps(apps))
        bundles = {BUNDLE: self.root / "new.app", OLD: self.root / "old.app"}
        for name, bundle in bundles.items():
            bundle.mkdir()
            (bundle / "signed.plist").write_bytes(plistlib.dumps(entitlements(name)))
            (bundle / "Info.plist").write_bytes(plistlib.dumps({"CFBundleVersion": "9", "CFBundleShortVersionString": "1.2"}))
        tools = self.root / "tools"
        tools.mkdir()
        (tools / "codesign").write_text('#!/bin/sh\nfor last; do :; done\ncat "$last/signed.plist"\n')
        (tools / "codesign").chmod(0o755)
        path = os.environ["PATH"]
        os.environ["PATH"] = f"{tools}{os.pathsep}{path}"
        self.addCleanup(os.environ.__setitem__, "PATH", path)
        commit = "a" * 40
        arguments = ["install", str(target), "--app", str(bundles[BUNDLE]), "--out", str(out), "--commit", commit,
                     "--device", IPAD["identifier"], "--main", commit, "--devices", str(work / "devices.json"),
                     "--before", str(work / "none.json"), "--after", str(work / "apps.json")]
        self.assertEqual(device_session.main(arguments), 0)
        kept = json.loads((target / "install.json").read_text())
        self.assertEqual(kept["apps"], {"before": None, "after": {"yebisu": True, "old": None}}, "nobody named the old app yet")
        self.assertFalse(kept["entitlements"]["compared"])
        self.assertEqual(device_session.main(["old-app", str(target), OLD, str(bundles[OLD])]), 0)
        self.assertEqual(device_session.main(arguments), 0)
        text = (target / "install.json").read_text()
        kept = json.loads(text)
        self.assertEqual((kept["launched_pid"], kept["log_pids"], kept["product"]["type"]), (7, [3, 7], "iPad16,6"))
        self.assertTrue(kept["entitlements"]["same_but_identity"] and kept["apps"]["after"]["old"])
        for name in (OLD, TEAM, "Studio iPad", IPAD["identifier"], IPAD["hardwareProperties"]["udid"]):
            self.assertNotIn(name, text)
        # An old bundle of another version is not the one on the iPad.
        (bundles[OLD] / "Info.plist").write_bytes(plistlib.dumps({"CFBundleVersion": "8", "CFBundleShortVersionString": "1.2"}))
        self.assertEqual(device_session.main(arguments), 0)
        kept = json.loads((target / "install.json").read_text())
        self.assertFalse(kept["entitlements"]["compared"])
        self.assertIn("another version", kept["entitlements"]["why"])

        copy = self.root / "copy"
        for name, pid in (("20270101T000000Z", 5), ("20270102T000000Z", 7)):
            (copy / name).mkdir(parents=True)
            (copy / name / "events.jsonl").write_text(json.dumps({"ms": 0, "seq": 1, "k": "launch", "pid": pid}) + "\n")
        (self.root / "disk.log").write_text(LOG)
        status = device_session.main(["collect", str(copy), str(target), "--log", str(self.root / "disk.log"),
                                      "--apps", str(work / "apps.json")])
        self.assertEqual(status, 0)
        facts = {name: json.loads((target / name / "mac.json").read_text()) for name in ("20270101T000000Z", "20270102T000000Z")}
        self.assertNotIn("install", facts["20270101T000000Z"], "another process started that one")
        joined = facts["20270102T000000Z"]
        self.assertEqual((joined["install"]["exit"], joined["install"]["commit"]), (0, commit))
        self.assertTrue(joined["apps_now"]["old"])

    def test_the_old_key_has_the_fingerprint_that_ssh_keygen_prints(self):
        """Without an ssh-keygen here, one that prints what OpenSSH's does."""
        key = self.root / "key"
        if shutil.which("ssh-keygen"):
            subprocess.run(["ssh-keygen", "-q", "-t", "ecdsa", "-b", "256", "-N", "", "-C", "old app", "-f", str(key)], check=True)
        else:
            (self.root / "key.pub").write_text("ecdsa-sha2-nistp256 AAAA old app\n")
            tool = self.root / "ssh-keygen"
            tool.write_text('#!/bin/sh\ngrep -q "^ecdsa" "$2" || exit 255\n'
                            f"echo '256 SHA256:{'a' * 43} old app (ECDSA)'\n")
            tool.chmod(0o755)
            path = os.environ["PATH"]
            os.environ["PATH"] = f"{self.root}{os.pathsep}{path}"
            self.addCleanup(os.environ.__setitem__, "PATH", path)
        found = device_session.fingerprint(self.root / "key.pub")
        self.assertRegex(found, r"SHA256:[A-Za-z0-9+/]{43}\Z")
        (self.root / "bad.pub").write_text("no key\n")
        self.assertIsNone(device_session.fingerprint(self.root / "bad.pub"))


if __name__ == "__main__":
    unittest.main()
