"""named_test_files.py: a mutation case's named test resolved to the files that define it.

    python3 -I -B -m unittest discover -s scripts/ios -p 'test_named_test_files.py'

Each test writes a small crate to a temporary directory; no build and no
repository file is written.
"""

from pathlib import Path
import tempfile
import unittest

import named_test_files


class Resolution(unittest.TestCase):
    """rustc's module file rules: a plain `mod x;`, a `#[path]` module, a mod.rs, an inline module."""

    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        for cached in (named_test_files._read, named_test_files._resolved):
            cached.cache_clear()
            self.addCleanup(cached.cache_clear)
        self.write("main.rs", "mod palette;\npub(crate) mod menus;\nmod shell;\n")
        # palette.rs owns palette/: tests.rs, then tests/input.rs.
        self.write("palette.rs", "#[cfg(test)]\npub(crate) mod tests;\n")
        self.write("palette/tests.rs", "mod input;\nmod support;\n")
        self.write("palette/tests/input.rs", "#[test]\nfn escape_closes() {}\n")
        # A #[path] module is relative to the declaring file's directory and owns its own directory.
        self.write("menus.rs", '#[cfg(test)]\n#[path = "menus_tests.rs"]\nmod tests;\n')
        self.write("menus_tests.rs", '#[test]\nfn one() {}\n#[path = "menus_parity_tests.rs"]\nmod parity;\nmod plain;\n')
        self.write("menus_parity_tests.rs", "#[test]\nfn parity() {}\n")
        self.write("plain.rs", "#[test]\nfn plain() {}\n")
        # shell/mod.rs owns shell/; an inline tests module keeps the test in the source file.
        self.write("shell/mod.rs", "mod bar;\n")
        self.write("shell/bar.rs", "fn draw() {}\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn draws() {}\n}\n")

    def write(self, path, text):
        target = self.root / "crates/yebisu/src" / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(text)

    def files(self, test):
        return named_test_files.defining_files(self.root, test)

    def test_a_plain_tests_module_gives_its_root_and_the_file_of_the_test(self):
        self.assertEqual(self.files("palette::tests::input::escape_closes"),
                         ["crates/yebisu/src/palette/tests.rs", "crates/yebisu/src/palette/tests/input.rs"])

    def test_path_attributes_are_followed(self):
        self.assertEqual(self.files("menus::tests::one"), ["crates/yebisu/src/menus_tests.rs"])
        self.assertEqual(self.files("menus::tests::parity::parity"),
                         ["crates/yebisu/src/menus_tests.rs", "crates/yebisu/src/menus_parity_tests.rs"])
        # A file loaded through #[path] owns its own directory, so `mod plain;` is a sibling.
        self.assertEqual(self.files("menus::tests::plain::plain"),
                         ["crates/yebisu/src/menus_tests.rs", "crates/yebisu/src/plain.rs"])

    def test_an_inline_tests_module_gives_the_source_file(self):
        self.assertEqual(self.files("shell::bar::tests::draws"), ["crates/yebisu/src/shell/bar.rs"])

    def test_a_python_test_gives_its_module_file_by_name(self):
        self.assertEqual(self.files("python:scripts.ios.test_p12_oracle.BootResetGeometryTests.test_geometry"),
                         ["scripts/ios/test_p12_oracle.py"])

    def test_a_name_that_does_not_resolve_fails(self):
        for test, message in (
            ("palette::tests::missing::escape_closes", "crates/yebisu/src/palette/tests.rs declares no `mod missing`"),
            ("palette::tests::support::escape_closes", "no file for `mod support` under crates/yebisu/src/palette/tests"),
            ("palette::tests::input::renamed", "crates/yebisu/src/palette/tests/input.rs defines no `fn renamed`"),
            ("palette::input::escape_closes", "a Rust test name needs a `tests` module"),
            ("python:scripts.ios.helpers", "a Python test name needs a module and a TestCase class"),
        ):
            with self.subTest(test=test), self.assertRaises(SystemExit) as raised:
                self.files(test)
            self.assertEqual(str(raised.exception), f"{test}: {message}")


if __name__ == "__main__":
    unittest.main()
