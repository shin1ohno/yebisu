import importlib.util
from pathlib import Path
import plistlib
import subprocess
import tempfile
import unittest
from unittest.mock import patch

PATH = Path(__file__).with_name("p15-entry-check.py")
spec = importlib.util.spec_from_file_location("entry_driver", PATH)
driver = importlib.util.module_from_spec(spec)
spec.loader.exec_module(driver)


class EntryDriverTests(unittest.TestCase):
    def test_exact_head_build_is_bound_to_installed_bundle_bytes(self):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            target = root / "target"
            app = target / "aarch64-apple-ios-sim/debug/yebisu.app"
            installed = root / "installed.app"
            for path in (app, installed):
                path.mkdir(parents=True)
                (path / "yebisu").write_bytes(b"executable")
                (path / "Info.plist").write_bytes(plistlib.dumps({"CFBundleIdentifier": "com.shin1ohno.yebisu", "CFBundleExecutable": "yebisu"}))
            calls = []
            def run(args, environment):
                calls.append(args)
                output = ""
                if args[0] == "git" and "rev-parse" in args: output = "a" * 40
                if args[0] == "bash": output = str(app)
                if "get_app_container" in args: output = str(installed)
                return subprocess.CompletedProcess(args, 0, output, "")
            with patch.object(driver, "run", side_effect=run):
                binding = driver.build_owned(root, root, "device", {"CARGO_TARGET_DIR": str(target)}, "a" * 40)
            self.assertEqual(binding["sha256"], driver.bundle_hashes(app))
            self.assertIn("structural Mach-O admission not applied", binding["scope"])
            self.assertTrue(any(call[:3] == ["xcrun", "simctl", "install"] for call in calls))
            self.assertIn("test-support", next(call for call in calls if call[0] == "bash"))
            (installed / "yebisu").write_bytes(b"different")
            with self.assertRaisesRegex(ValueError, "hashes differ"):
                driver.verify_bundles(app, installed)
            (installed / "yebisu").write_bytes(b"executable")
            (installed / "Info.plist").write_bytes(plistlib.dumps({"CFBundleIdentifier": "com.shin1ohno.yebisu", "CFBundleExecutable": "yebisu", "changed": True}))
            with self.assertRaisesRegex(ValueError, "hashes differ"):
                driver.verify_bundles(app, installed)
            (installed / "Info.plist").write_bytes(plistlib.dumps({"CFBundleIdentifier": "other", "CFBundleExecutable": "yebisu"}))
            with self.assertRaisesRegex(ValueError, "bundle identifier"):
                driver.verify_bundles(app, installed)
            (installed / "Info.plist").unlink()
            with self.assertRaises(FileNotFoundError):
                driver.verify_bundles(app, installed)

    def test_wrong_or_dirty_source_stops_before_build(self):
        for head, dirty in (("b" * 40, ""), ("a" * 40, " M source.rs")):
            calls = []
            def run(args, environment):
                calls.append(args)
                output = head if "rev-parse" in args else dirty
                return subprocess.CompletedProcess(args, 0, output, "")
            with self.subTest(head=head, dirty=dirty), patch.object(driver, "run", side_effect=run):
                with self.assertRaisesRegex(ValueError, "source head changed or checkout is dirty"):
                    driver.build_owned(Path("/unused"), Path("/unused"), "device", {}, "a" * 40)
                self.assertFalse(any(call[0] == "bash" for call in calls))

    def test_attachment_requires_one_real_export_shape(self):
        item = {"suggestedHumanReadableName": "p15-entry-ui_0_12345678-1234-1234-1234-123456789ABC.json", "exportedFileName": "report.json"}
        self.assertEqual(driver.attachment([{"attachments": [item]}], "/tmp"), Path("/tmp/report.json"))
        with self.assertRaises(ValueError): driver.attachment([{"attachments": [item, item]}], "/tmp")
        with self.assertRaises(ValueError): driver.attachment([{"attachments": []}], "/tmp")

    def test_jsonl_rejects_truncated_tail(self):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / "peer.jsonl"
            path.write_text('{"a":1}\n{"a":')
            with self.assertRaises(ValueError): driver.read_jsonl(path, 0)


if __name__ == "__main__":
    unittest.main()
