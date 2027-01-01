"""The one-command installer lays out a workspace of the recorder alone."""

import importlib.util
import tempfile
import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("recorder_install", ROOT / "scripts/recorder/install.py")
install = importlib.util.module_from_spec(spec)
spec.loader.exec_module(install)


class Manifest(unittest.TestCase):
    def test_only_the_recorder_and_no_patch(self):
        made = tomllib.loads(install.manifest((ROOT / "Cargo.toml").read_text("utf-8")))
        self.assertEqual(
            made["workspace"]["members"], ["crates/yebisu-recall", "crates/yebisu-recorder"]
        )
        self.assertNotIn("patch", made)
        # The crates inherit these.
        self.assertIn("lints", made["workspace"])
        self.assertIn("version", made["workspace"]["package"])

    def test_nothing_the_crates_need_is_below_a_patch(self):
        made = tomllib.loads(install.manifest((ROOT / "Cargo.toml").read_text("utf-8")))
        for name in install.CRATES:
            crate = tomllib.loads((ROOT / "crates" / name / "Cargo.toml").read_text("utf-8"))
            tables = [crate.get("dependencies", {})]
            tables += [one.get("dependencies", {}) for one in crate.get("target", {}).values()]
            for table in tables:
                for dependency, how in table.items():
                    if isinstance(how, dict) and how.get("workspace"):
                        self.assertIn(dependency, made["workspace"]["dependencies"])

    def test_a_manifest_it_does_not_know_is_refused(self):
        with self.assertRaises(install.Refused):
            install.manifest("[workspace]\nmembers = [\n  'a',\n]\n")


class Lock(unittest.TestCase):
    ONE = '[[package]]\nname = "a"\nversion = "1.0.0"\nsource = "registry"\n'
    TWO = '[[package]]\nname = "b"\nversion = "2.0.0"\n'

    def test_the_lock_is_read_as_toml_reads_it(self):
        lock = (install.ROOT / "Cargo.lock").read_text("utf-8")
        listed = tomllib.loads(lock)["package"]
        self.assertEqual(install.packages(lock), {(one["name"], one["version"], one.get("source", "")) for one in listed})
        pinned = (install.ROOT / "rust-toolchain.toml").read_text("utf-8")
        self.assertEqual(install.channel(pinned), tomllib.loads(pinned)["toolchain"]["channel"])

    def test_fewer_packages_are_fine_and_others_are_not(self):
        self.assertEqual(install.unknown(self.ONE + self.TWO, self.ONE), [])
        newer = self.ONE.replace("1.0.0", "1.0.1")
        self.assertEqual(install.unknown(self.ONE, newer), ["a 1.0.1"])
        elsewhere = self.ONE.replace("registry", "git")
        self.assertEqual(install.unknown(self.ONE, elsewhere), ["a 1.0.0"])


class Layout(unittest.TestCase):
    def test_a_second_run_touches_nothing_and_removes_what_went(self):
        with tempfile.TemporaryDirectory() as folder:
            work = Path(folder)
            install.lay_out(work)
            source = work / "crates/yebisu-recorder/src/main.rs"
            self.assertEqual(
                source.read_bytes(), (ROOT / "crates/yebisu-recorder/src/main.rs").read_bytes()
            )
            gone = work / "crates/yebisu-recall/src/gone.rs"
            gone.write_text("//! An older version had this.\n")
            before = source.stat().st_mtime_ns
            install.lay_out(work)
            self.assertFalse(gone.exists())
            self.assertEqual(source.stat().st_mtime_ns, before)
            chain = tomllib.loads((work / "rust-toolchain.toml").read_text())["toolchain"]
            self.assertNotIn("targets", chain)

    def test_a_host_without_tools_hears_which(self):
        self.assertEqual(install.missing(lambda name: "/usr/bin/" + name), [])
        said = install.missing(lambda name: None)
        self.assertEqual(len(said), len(install.TOOLS))
        self.assertTrue(all("is missing" in line for line in said))


if __name__ == "__main__":
    unittest.main()
