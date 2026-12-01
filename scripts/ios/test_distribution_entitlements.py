"""Signed IPA reporting, with portable fixtures and actual macOS ad-hoc signing."""
from datetime import datetime
import hashlib
import importlib.util
import json
from pathlib import Path
import plistlib
import shutil
import stat
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
import zipfile

SCRIPT = Path(__file__).with_name("distribution.py")
SPEC = importlib.util.spec_from_file_location("distribution", SCRIPT)
d = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(d)
ENTITLEMENTS = {
    "application-identifier": "FIXTURE.com.example.entitlements",
    "com.apple.developer.team-identifier": "FIXTURE",
    "get-task-allow": False,
    "keychain-access-groups": ["FIXTURE.com.example.entitlements", "FIXTURE.extra"],
    "fixture-nested": {"日本語": [True, 7, "value"]},
}


def archive_app(app, ipa):
    with zipfile.ZipFile(ipa, "w") as archive:
        for path in app.rglob("*"):
            if path.is_file():
                archive.write(path, Path("Payload") / app.name / path.relative_to(app))


def stage(ipa):
    return subprocess.run([sys.executable, "-I", "-B", str(SCRIPT), "entitlements",
                           "--ipa", str(ipa)], capture_output=True, text=True, timeout=120)


class ParsingTests(unittest.TestCase):
    def test_xml_and_binary_preserve_every_key_and_value(self):
        for fmt in (plistlib.FMT_XML, plistlib.FMT_BINARY):
            with self.subTest(format=fmt):
                self.assertEqual(d.parse_signed_entitlements(plistlib.dumps(ENTITLEMENTS, fmt=fmt)),
                                 ENTITLEMENTS)

    def test_absent_malformed_and_non_dictionary_entitlements_fail(self):
        for data in (b"", b"not a plist", b"<plist><dict>",
                     plistlib.dumps({}), plistlib.dumps(["unexpected"])):
            with self.subTest(data=data), self.assertRaises(ValueError):
                d.parse_signed_entitlements(data)

    def test_table_has_every_key_value_in_sorted_order(self):
        table = d.entitlements_table(ENTITLEMENTS)
        expected = ["## Signed app entitlements", "", "| Key | Value |", "| --- | --- |"]
        for key, value in sorted(ENTITLEMENTS.items()):
            expected.append(f"| ` {json.dumps(key, ensure_ascii=False)} ` | "
                            f"` {json.dumps(value, ensure_ascii=False, sort_keys=True)} ` |")
        self.assertEqual(table, "\n".join(expected) + "\n\n")

    def test_table_escapes_pipes_backticks_newlines_and_html(self):
        self.assertEqual(d.entitlement_cell("a|b\n`<tag>"), '`` "a\\|b\\n`<tag>" ``')
        self.assertEqual(d.entitlement_cell("``"), '``` "``" ```')
        self.assertEqual(len(d.entitlements_table({"a|b\n`": "**<x>**\n|"}).splitlines()), 6)

    def test_plist_data_and_dates_have_lossless_tagged_values(self):
        values = {"data": b"\x00\xff", "date": datetime(2026, 11, 30, 1, 2, 3)}
        parsed = d.parse_signed_entitlements(plistlib.dumps(values))
        table = d.entitlements_table(parsed)
        self.assertIn('` {"$data": "AP8="} `', table)
        self.assertIn('` {"$date": "2026-11-30T01:02:03"} `', table)


class ExtractionTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.ipa = self.root / "fixture.ipa"

    def write_ipa(self, names):
        with zipfile.ZipFile(self.ipa, "w") as archive:
            for name in names:
                archive.writestr(name, b"fixture")

    def test_private_extraction_codesign_arguments_cleanup_and_unchanged_input(self):
        self.write_ipa(["Payload/fixture.app/Info.plist", "Payload/fixture.app/fixture"])
        digest = hashlib.sha256(self.ipa.read_bytes()).hexdigest()
        extracted = []

        def codesign(argv, **kwargs):
            app = Path(argv[-1])
            extracted.append(app.parents[1])
            self.assertEqual(stat.S_IMODE(app.parents[1].stat().st_mode), 0o700)
            self.assertEqual(argv[:-1], ["codesign", "-d", "--entitlements", "-", "--xml"])
            self.assertEqual(kwargs, {"capture_output": True, "timeout": 120})
            self.assertEqual((app / "fixture").read_bytes(), b"fixture")
            return subprocess.CompletedProcess(argv, 0, stdout=plistlib.dumps(ENTITLEMENTS),
                                               stderr=b"withheld codesign diagnostic")

        with patch.object(d, "run", side_effect=codesign) as run:
            self.assertEqual(d.ipa_entitlements(self.ipa), ENTITLEMENTS)
        run.assert_called_once()
        self.assertFalse(extracted[0].exists())
        self.assertEqual(hashlib.sha256(self.ipa.read_bytes()).hexdigest(), digest)

    def test_missing_ipa_fails_through_cli(self):
        result = stage(self.ipa)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertIn("IPA is missing", result.stderr)

    def test_zero_multiple_nested_and_non_directory_apps_fail_through_cli(self):
        for names in (["README"], ["Payload/a.app/file", "Payload/b.app/file"],
                      ["Elsewhere/a.app/file"], ["Payload/a.app"],
                      ["Payload/a.app/file", "Payload/empty.app/"]):
            with self.subTest(names=names):
                self.write_ipa(names)
                result = stage(self.ipa)
                self.assertNotEqual(result.returncode, 0)
                self.assertEqual(result.stdout, "")
                self.assertIn("exactly one Payload/*.app", result.stderr)

    def test_archive_traversal_is_rejected(self):
        for name in ("../escaped", "/absolute", "Payload/../escaped", r"Payload\escaped"):
            with self.subTest(name=name):
                self.write_ipa([name])
                with patch.object(d, "run") as run, self.assertRaisesRegex(ValueError, "unsafe member"):
                    d.ipa_entitlements(self.ipa)
                run.assert_not_called()

    def test_codesign_failures_and_missing_entitlements_cleanup_without_diagnostics(self):
        self.write_ipa(["Payload/fixture.app/Info.plist"])
        extracted = []

        def codesign(argv, **kwargs):
            extracted.append(Path(argv[-1]).parents[1])
            if failure is not None:
                raise failure
            return subprocess.CompletedProcess(argv, 0, stdout=b"", stderr=b"do not print")

        for failure in (subprocess.CalledProcessError(1, ["codesign"], stderr=b"do not print"),
                        subprocess.TimeoutExpired(["codesign"], 120), FileNotFoundError(), None):
            with self.subTest(failure=failure), patch.object(d, "run", side_effect=codesign):
                with self.assertRaises(ValueError) as error:
                    d.ipa_entitlements(self.ipa)
                self.assertNotIn("do not print", str(error.exception))
                self.assertFalse(extracted[-1].exists())


@unittest.skipUnless(sys.platform == "darwin", "requires actual clang and codesign on macOS")
class SignedBundleTests(unittest.TestCase):
    def test_real_signed_ipa_unsigned_and_no_entitlements(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            app = root / "fixture.app"
            executable = app / "Contents/MacOS/fixture"
            executable.parent.mkdir(parents=True)
            (app / "Contents/Info.plist").write_bytes(plistlib.dumps({
                "CFBundleExecutable": "fixture", "CFBundleIdentifier": "com.example.entitlements",
                "CFBundlePackageType": "APPL", "CFBundleVersion": "1",
            }))
            source = root / "fixture.c"
            source.write_text("int main(void) { return 0; }\n")
            subprocess.run(["xcrun", "clang", str(source), "-o", str(executable)],
                           check=True, capture_output=True)
            entitlement_file = root / "entitlements.plist"
            entitlement_file.write_bytes(plistlib.dumps(ENTITLEMENTS))
            subprocess.run(["codesign", "--force", "--sign", "-", "--timestamp=none",
                            "--entitlements", str(entitlement_file), str(app)],
                           check=True, capture_output=True)
            subprocess.run(["codesign", "--verify", "--strict", str(app)],
                           check=True, capture_output=True)
            ipa = root / "signed.ipa"
            archive_app(app, ipa)
            result = stage(ipa)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(result.stdout, d.entitlements_table(ENTITLEMENTS))
            self.assertNotIn("Executable=", result.stdout + result.stderr)
            print("Real ad-hoc signed IPA: CLI reported every expected entitlement.")

            for case in ("no-entitlements", "unsigned"):
                with self.subTest(case=case):
                    if case == "no-entitlements":
                        subprocess.run(["codesign", "--force", "--sign", "-", "--timestamp=none",
                                        str(app)], check=True, capture_output=True)
                    else:
                        subprocess.run(["codesign", "--remove-signature", str(app)],
                                       check=True, capture_output=True)
                        shutil.rmtree(app / "Contents/_CodeSignature", ignore_errors=True)
                    archive_app(app, ipa)
                    result = stage(ipa)
                    self.assertNotEqual(result.returncode, 0, result.stderr)
                    self.assertEqual(result.stdout, "")
                    expected = ("no entitlement dictionary", "not a valid plist") if case == "no-entitlements" else (
                        "cannot read signed app entitlements with codesign",)
                    self.assertTrue(any(message in result.stderr for message in expected), result.stderr)
                    print(f"Real {case} IPA: CLI rejected with exit {result.returncode}.")


if __name__ == "__main__":
    unittest.main()
