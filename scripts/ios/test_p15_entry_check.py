import importlib.util
from pathlib import Path
import tempfile
import unittest

PATH = Path(__file__).with_name("p15-entry-check.py")
spec = importlib.util.spec_from_file_location("entry_driver", PATH)
driver = importlib.util.module_from_spec(spec)
spec.loader.exec_module(driver)


class Session:
    def build_install(self, directory, source, device, bundle_args, environment, *, expected):
        self.call = (directory, source, device, bundle_args, environment, expected)
        return {"app": "/app", "installed": "/installed", "device": device, "run_id": expected["run_id"], "binding": "/binding"}


class EntryDriverTests(unittest.TestCase):
    def test_actual_build_install_keyword_and_feature_contract(self):
        session = Session()
        result = driver.build_owned(session, Path("/own/evidence"), Path("/own/source"), "device", {}, "a" * 40)
        self.assertEqual(session.call[3], ["--package", "yebisu", "--bin", "yebisu", "--features", "test-support"])
        self.assertEqual(session.call[5]["features"], ["test-support"])
        self.assertEqual(session.call[5]["target"], "aarch64-apple-ios-sim")
        self.assertEqual(set(result), {"app", "installed", "device", "run_id", "binding"})
        self.assertEqual(result["installed"], "/installed")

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
