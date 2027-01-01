"""The gallery stays out of a build for the App Store: the check, and that distribution.py asks it."""
import argparse
import contextlib
import importlib.util
import io
import os
from pathlib import Path
import plistlib
import re
import subprocess
import sys
import tempfile
import tomllib
import unittest
from distribution_fixtures import ICON_INFO, PROBE_OUTPUT, SDK_INFO, add_icons
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]


def load(name):
    spec = importlib.util.spec_from_file_location(name, HERE / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


absent = load("gallery_absent")
distribution = load("distribution")
CLEAN = b"\xcf\xfa\xed\xfe a program without it \x00 https://github.com/shin1ohno/yebisu"


class Bundle(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.app = self.root / "yebisu.app"
        self.app.mkdir()
        (self.app / "Info.plist").write_bytes(plistlib.dumps({
            "CFBundleExecutable": "yebisu", "CFBundleIdentifier": distribution.BUNDLE,
            "CFBundleSupportedPlatforms": ["iPhoneOS"], **ICON_INFO, **SDK_INFO}))
        self.program = self.app / "yebisu"
        self.program.write_bytes(CLEAN)


class CheckTests(Bundle):
    def test_a_program_without_the_gallery_passes(self):
        absent.check(self.app)
        absent.check(self.program)
        with self.assertRaisesRegex(ValueError, "has no gallery"):
            absent.check(self.app, present=True)

    def test_the_marker_is_found_wherever_it_is(self):
        word = absent.marker()
        for spelling in (word, word.decode().encode("utf-16-le"), word.decode().encode("utf-16-be")):
            self.program.write_bytes(CLEAN + b"\x01" + spelling + b"\x02")
            with self.assertRaisesRegex(ValueError, "yebisu has the gallery in it"):
                absent.check(self.app)
            absent.check(self.app, present=True)
        self.program.write_bytes(CLEAN)
        part = self.app / "Frameworks/Part.framework/Part"
        part.parent.mkdir(parents=True)
        part.write_bytes(word)
        with self.assertRaisesRegex(ValueError, "Part has the gallery in it"):
            absent.check(self.app)

    def test_the_address_of_the_gallery_is_refused_in_every_build(self):
        self.program.write_bytes(CLEAN + b"https://assets.herdr.dev/mods" + absent.marker())
        for present in (False, True):
            with self.assertRaisesRegex(ValueError, "names the official gallery"):
                absent.check(self.app, present=present)

    def test_what_cannot_be_read_is_refused(self):
        self.program.unlink()
        with self.assertRaises(ValueError):
            absent.check(self.app)
        with self.assertRaises((ValueError, OSError)):
            absent.check(self.root / "nothing.app")
        source = self.root / "gallery.rs"
        for text in ("", 'pub(crate) const MARKER: &str = "short";\n',
                     '// pub(crate) const MARKER: &str = "yebisu-gallery-list-is-in-this-build";\n'):
            source.write_text(text)
            with self.assertRaisesRegex(ValueError, "must define one MARKER"):
                absent.marker(source)

    def test_the_command_says_what_it_found(self):
        def run(*args):
            return subprocess.run([sys.executable, "-I", str(HERE / "gallery_absent.py"), *map(str, args)],
                                  text=True, capture_output=True, check=False)
        clean = run(self.app)
        self.assertEqual((clean.returncode, clean.stdout), (0, "yebisu.app: no gallery\n"))
        self.program.write_bytes(absent.marker())
        refused = run(self.app)
        self.assertEqual(refused.returncode, 1)
        self.assertIn("feature gallery-list", refused.stderr)
        self.assertEqual(run("--present", self.app).returncode, 0)


class DistributionTests(Bundle):
    def build(self):
        def tools(command, **_):
            if command[0] == "bash":
                return subprocess.CompletedProcess(command, 3, stdout=f"{self.app}\n")
            return subprocess.CompletedProcess(command, 0, stdout=PROBE_OUTPUT[tuple(command)])
        add_icons(self.app)
        out, err = io.StringIO(), io.StringIO()
        with patch.dict(os.environ, {"CARGO_TARGET_DIR": str(self.root)}), \
                patch.object(sys, "argv", ["distribution.py", "build"]), \
                patch.object(subprocess, "run", side_effect=tools), \
                contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            return distribution.main(), out.getvalue(), err.getvalue()

    def test_the_build_stage_hands_on_no_bundle_with_the_gallery(self):
        code, out, err = self.build()
        self.assertEqual((code, out), (0, f"{self.app}\n"), err)
        self.program.write_bytes(CLEAN + absent.marker())
        code, out, err = self.build()
        self.assertEqual((code, out), (1, ""))
        self.assertIn("has the gallery in it", err)

    def test_packaging_for_the_store_refuses_it_before_any_key_is_touched(self):
        add_icons(self.app)
        self.program.write_bytes(CLEAN + absent.marker())
        secret = self.root / "fixture"
        secret.write_bytes(b"no real credential")
        args = argparse.Namespace(app=self.app, output=self.root / "out.ipa", build_number="1", method="testflight")
        with patch.dict(os.environ, {"IOS_P12_FILE": str(secret), "IOS_PROFILE_FILE": str(secret),
                                     "IOS_P12_PASSWORD": "fixture"}), \
                patch.object(distribution, "profile_helper") as helper, \
                patch.object(distribution, "run") as runner:
            with self.assertRaisesRegex(ValueError, "has the gallery in it"):
                distribution.package(args)
            helper.assert_not_called()
            runner.assert_not_called()


class SourceTests(unittest.TestCase):
    """What keeps the module and its way in out of a build without the feature."""

    def setUp(self):
        self.manifest = tomllib.loads((ROOT / "crates/yebisu/Cargo.toml").read_text())

    def test_no_other_feature_brings_the_gallery(self):
        features = self.manifest["features"]
        self.assertEqual(features["gallery-list"], [])
        for name, brings in features.items():
            self.assertNotIn("gallery-list", brings, name)
        # Nor does another crate ask for it: yebisu is a program, nothing depends on it.
        for manifest in ROOT.glob("crates/*/Cargo.toml"):
            crate = tomllib.loads(manifest.read_text())
            self.assertNotIn("yebisu", crate.get("dependencies", {}), manifest)

    def test_the_module_is_compiled_only_with_the_feature(self):
        main = (ROOT / "crates/yebisu/src/main.rs").read_text()
        self.assertEqual(main.count("mod gallery;"), 1)
        self.assertIn('#[cfg(all(feature = "gallery-list", any(target_os = "ios", test)))]\nmod gallery;', main)
        surface = (ROOT / "crates/yebisu/src/remote_scene.rs").read_text()
        self.assertIn('#[cfg(feature = "gallery-list")]\nmod gallery;', surface)
        self.assertIn('#[cfg(not(feature = "gallery-list"))]\nmod no_gallery;', surface)
        self.assertEqual(len(re.findall(r"\bmod \w*gallery;", surface)), 2)

    def test_the_marker_is_used_so_it_is_in_the_program(self):
        text = (ROOT / "crates/yebisu/src/gallery.rs").read_text()
        self.assertRegex(text, r"\bsheet::behind\(MARKER\)")
        # What lies behind every sheet takes its name as the id of an element.
        sheet = (ROOT / "crates/yebisu/src/remote_scene/sheet.rs").read_text()
        self.assertRegex(sheet, r"fn behind\(id: &'static str\)[^{]*\{\s*div\(\)\s*\.id\(id\)\n")

    def test_no_source_of_yebisu_names_the_official_gallery(self):
        named = [path.relative_to(ROOT).as_posix() for path in (ROOT / "crates").rglob("*.rs")
                 if absent.ADDRESS in path.read_bytes()]
        self.assertEqual(named, [])

    def test_distribution_asks_for_no_feature(self):
        text = (HERE / "distribution.py").read_text()
        self.assertNotRegex(text, r"--features|--all-features")
        self.assertEqual(len(re.findall(r'load_helper\("gallery_absent.py"\)\.check\(app\)', text)), 2)
        workflow = (ROOT / ".github/workflows/testflight.yml").read_text()
        self.assertNotIn("gallery-list", workflow)


if __name__ == "__main__":
    unittest.main()
