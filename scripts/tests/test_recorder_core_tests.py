"""The real core for the recorder's tests is taken only with its checksum."""

import hashlib
import importlib.util
import io
import tarfile
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("core_tests", ROOT / "scripts/recorder/core_tests.py")
core = importlib.util.module_from_spec(spec)
spec.loader.exec_module(core)


def archive(path: Path, names: list[str]) -> None:
    with tarfile.open(path, "w:gz") as files:
        for name in names:
            entry = tarfile.TarInfo(name)
            entry.size = 5
            files.addfile(entry, io.BytesIO(b"hello"))


class Core(unittest.TestCase):
    def test_every_host_of_the_owner_has_a_release(self):
        for system, machine in (("Linux", "x86_64"), ("Linux", "aarch64"), ("Darwin", "arm64"), ("Darwin", "x86_64")):
            self.assertIn(core.target(system, machine), core.SHA256)
        with self.assertRaises(core.Refused):
            core.fetch("plan9-mips", Path("/nonexistent"))

    def test_another_checksum_is_refused(self):
        good = hashlib.sha256(b"x").hexdigest()
        self.assertEqual(core.checked(b"x", good), b"x")
        with self.assertRaises(core.Refused):
            core.checked(b"y", good)

    def test_what_lies_in_the_folder_is_checked_again(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = Path(directory)
            (folder / "herdr-core-linux-x86_64.tar.gz").write_bytes(b"something else")
            with self.assertRaises(core.Refused):
                core.fetch("linux-x86_64", folder)

    def test_only_the_program_leaves_the_archive(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = Path(directory)
            archive(folder / "a.tar.gz", ["../../evil", "herdr-core-0.1/herdr-core", "herdr-core-0.1/LICENSE"])
            program = core.unpack(folder / "a.tar.gz", folder)
            self.assertEqual((program.read_bytes(), program.parent), (b"hello", folder))
            self.assertEqual(sorted(one.name for one in folder.iterdir()), ["a.tar.gz", "herdr-core"])
            archive(folder / "b.tar.gz", ["a/herdr-core", "b/herdr-core"])
            with self.assertRaises(core.Refused):
                core.unpack(folder / "b.tar.gz", folder)


if __name__ == "__main__":
    unittest.main()
