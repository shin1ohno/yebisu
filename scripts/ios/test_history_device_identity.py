"""Source and Cargo artifact binding tests using compiler-shaped messages."""

import importlib.util
import json
import os
from pathlib import Path
import plistlib
import subprocess
import tempfile
import unittest
from unittest.mock import patch

SPEC = importlib.util.spec_from_file_location(
    "history_device_identity", Path(__file__).with_name("history_device_identity.py")
)
identity = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(identity)


class SourceTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name).resolve()
        subprocess.run(["git", "init", "-q", str(self.root)], check=True)
        subprocess.run(["git", "-C", str(self.root), "config", "user.email", "test@example.invalid"], check=True)
        subprocess.run(["git", "-C", str(self.root), "config", "user.name", "Test"], check=True)
        (self.root / "tracked").write_text("one")
        subprocess.run(["git", "-C", str(self.root), "add", "tracked"], check=True)
        subprocess.run(["git", "-C", str(self.root), "commit", "-qm", "initial"], check=True)

    def test_dirty_and_untracked_inputs_are_rejected(self):
        snapshot = identity.source_snapshot(self.root)
        (self.root / "untracked").write_text("extra")
        with self.assertRaisesRegex(ValueError, "untracked"):
            identity.check_source(snapshot)
        (self.root / "untracked").unlink()
        (self.root / "tracked").write_text("two")
        with self.assertRaisesRegex(ValueError, "dirty"):
            identity.check_source(snapshot)

    def test_fork_manifest_and_lock_must_agree(self):
        (self.root / "Cargo.toml").write_text(
            '[workspace.dependencies]\nsheprd-core-client = '
            '{ git = "https://example.invalid/fork", rev = "abc" }\n'
        )
        lock = self.root / "Cargo.lock"
        lock.write_text('[[package]]\nname = "sheprd-core-client"\n'
                        'source = "git+https://example.invalid/fork?rev=abc#abc"\n')
        self.assertEqual(identity.fork_revision(self.root), "abc")
        lock.write_text(lock.read_text().replace("#abc", "#def"))
        with self.assertRaisesRegex(ValueError, "resolution differ"):
            identity.fork_revision(self.root)

    def test_source_snapshot_detects_assume_unchanged_content(self):
        snapshot = identity.source_snapshot(self.root)
        subprocess.run(["git", "-C", str(self.root), "update-index", "--assume-unchanged", "tracked"], check=True)
        (self.root / "tracked").write_text("changed behind index")
        with self.assertRaisesRegex(ValueError, "differs from the git index"):
            identity.check_source(snapshot)
        with self.assertRaisesRegex(ValueError, "differs from the git index"):
            identity.source_snapshot(self.root)

    def test_build_binding_rejects_mutated_input_after_cargo(self):
        (self.root / "Cargo.toml").write_text(
            '[workspace.dependencies]\nsheprd-core-client = '
            '{ git = "https://example.invalid/fork", rev = "abc" }\n'
        )
        (self.root / "Cargo.lock").write_text(
            '[[package]]\nname = "sheprd-core-client"\n'
            'source = "git+https://example.invalid/fork?rev=abc#abc"\n'
        )
        subprocess.run(["git", "-C", str(self.root), "add", "Cargo.toml", "Cargo.lock"], check=True)
        subprocess.run(["git", "-C", str(self.root), "commit", "-qm", "manifest"], check=True)
        binding = identity.begin_build(self.root)
        (self.root / "tracked").write_text("changed during Cargo")
        with self.assertRaisesRegex(ValueError, "dirty"):
            identity.finish_build(binding, [], self.root / "missing")

    def test_artifact_selected_from_actual_device_cargo_message(self):
        executable = self.root / "target/aarch64-apple-ios/release/yebisu"
        executable.parent.mkdir(parents=True)
        executable.write_bytes(b"device binary")
        target = {"name": "yebisu", "kind": ["bin"],
                  "src_path": str(self.root / "crates/yebisu/src/main.rs")}
        message = {"reason": "compiler-artifact", "target": target,
                   "manifest_path": str(self.root / "crates/yebisu/Cargo.toml"),
                   "package_id": (self.root / "crates/yebisu").as_uri().replace("file:", "path+file:") + "#yebisu@1.0.0",
                   "profile": {"test": False}, "executable": str(executable)}
        lines = [json.dumps(message)]
        self.assertEqual(identity.select_artifact(lines, self.root, executable)["executable"], str(executable))
        with self.assertRaisesRegex(ValueError, "exactly one"):
            identity.select_artifact(lines + lines, self.root, executable)
        simulator = self.root / "target/aarch64-apple-ios-sim/release/yebisu"
        simulator.parent.mkdir(parents=True)
        simulator.write_bytes(b"simulator binary")
        message["executable"] = str(simulator)
        with self.assertRaisesRegex(ValueError, "release device artifact"):
            identity.select_artifact([json.dumps(message)], self.root, simulator)
        message["executable"] = str(executable)
        message["target"]["src_path"] = str(self.root / "foreign.rs")
        with self.assertRaisesRegex(ValueError, "foreign source"):
            identity.select_artifact([json.dumps(message)], self.root, executable)


class RuntimeBindingTests(unittest.TestCase):
    def test_bundle_adapter_refuses_simulator_for_history_build(self):
        with tempfile.TemporaryDirectory() as root:
            tools = Path(root) / "tools"
            tools.mkdir()
            plutil = tools / "plutil"
            plutil.write_text("#!/bin/sh\nprintf '17.0\\n'\n")
            plutil.chmod(0o755)
            environment = {**os.environ, "PATH": str(tools) + os.pathsep + os.environ["PATH"],
                           "YEBISU_HISTORY_BUILD_DIR": root}
            script = Path(__file__).with_name("bundle.sh")
            result = subprocess.run(["bash", str(script), "--bin", "yebisu"],
                                    env=environment, capture_output=True, text=True, timeout=20)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("requires the yebisu release device binary", result.stderr)
            self.assertFalse((Path(root) / "build-start.json").exists())

    def test_signed_receipt_rejects_bundle_metadata_changes(self):
        with tempfile.TemporaryDirectory() as root:
            directory = Path(root).resolve()
            app = directory / "yebisu.app"
            app.mkdir()
            (app / "yebisu").write_bytes(b"signed executable")
            binding = {"app": str(app), "source_snapshot": {}, "macho_uuid": "UUID",
                       "bundle_id": "com.shin1ohno.yebisu", "app_sha": "a" * 40,
                       "fork_revision": "b" * 40, "target": "aarch64-apple-ios"}
            (directory / "build-artifact.json").write_text(json.dumps(binding))
            plist = app / "Info.plist"
            plist.write_bytes(plistlib.dumps({"CFBundleIdentifier": binding["bundle_id"]}))
            identity.stamp_plist(plist, binding)
            args = ["signed", "--directory", str(directory), "--app", str(app)]
            with patch.object(identity, "check_source"), patch.object(identity, "macho_uuid", return_value="UUID"), \
                    patch.object(identity.subprocess, "run"):
                self.assertEqual(identity.main(args), 0)
                self.assertTrue((directory / "build-signed.json").is_file())
                (directory / "build-signed.json").unlink()
                changed = plistlib.loads(plist.read_bytes())
                changed["YebisuHistoryGitSHA"] = "wrong"
                plist.write_bytes(plistlib.dumps(changed))
                with self.assertRaisesRegex(ValueError, "metadata differs"):
                    identity.main(args)

    def test_stamps_the_actual_plist_and_rejects_other_bundles(self):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / "Info.plist"
            path.write_bytes(plistlib.dumps({"CFBundleIdentifier": "com.shin1ohno.yebisu"}))
            binding = {"app_sha": "a" * 40, "fork_revision": "b" * 40,
                       "target": "aarch64-apple-ios"}
            identity.stamp_plist(path, binding)
            result = plistlib.loads(path.read_bytes())
            self.assertEqual(result["YebisuHistoryGitSHA"], binding["app_sha"])
            self.assertEqual(result["YebisuHistoryForkRevision"], binding["fork_revision"])
            path.write_bytes(plistlib.dumps({"CFBundleIdentifier": "wrong"}))
            with self.assertRaisesRegex(ValueError, "bundle identifier"):
                identity.stamp_plist(path, binding)

    def test_each_identity_mismatch_is_rejected(self):
        binding = {"app_sha": "a" * 40, "fork_revision": "b" * 40,
                   "bundle_id": "com.shin1ohno.yebisu", "executable_sha256": "c" * 64,
                   "macho_uuid": "uuid"}
        installed = dict(binding)
        runtime = {**binding, "target": "aarch64-apple-ios"}
        identity.verify_runtime(binding, installed, runtime)
        for field in ("app_sha", "fork_revision", "bundle_id"):
            with self.subTest(field=field):
                bad = {**runtime, field: "wrong"}
                with self.assertRaisesRegex(ValueError, field):
                    identity.verify_runtime(binding, installed, bad)
        for field in ("executable_sha256", "macho_uuid"):
            with self.subTest(field=field):
                bad = {**installed, field: "wrong"}
                with self.assertRaisesRegex(ValueError, field):
                    identity.verify_runtime(binding, bad, runtime)
        with self.assertRaisesRegex(ValueError, "physical device"):
            identity.verify_runtime(binding, installed, {**runtime, "target": "aarch64-apple-ios-sim"})
