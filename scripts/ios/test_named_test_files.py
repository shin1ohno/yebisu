"""named_test_files.py: a mutation case's named test resolved to the files that define it and the
shared test helper files it uses.

    python3 -I -B -m unittest discover -s scripts/ios -p 'test_named_test_files.py'

Resolution and Helpers write a small crate to a temporary directory; CrateHelpers reads this
repository's crate. No build and no repository file is written.
"""

import importlib.util
import os
from pathlib import Path
import re
import tempfile
import unittest

import named_test_files

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
SRC = "crates/yebisu/src/"


class Resolution(unittest.TestCase):
    """rustc's module file rules: a plain `mod x;`, a `#[path]` module, a mod.rs, an inline module."""

    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        named_test_files.clear_caches()
        self.addCleanup(named_test_files.clear_caches)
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


class Helpers(unittest.TestCase):
    """Review M1 of PR #319: the test-only modules a test's defining files name by a path, followed
    through their own paths."""

    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        named_test_files.clear_caches()
        self.addCleanup(named_test_files.clear_caches)
        self.write("main.rs", "mod hosts;\nmod palette;\nmod shell;\n"
                   "#[cfg(any(test, all(target_os = \"ios\", target_abi = \"sim\")))]\nmod mock_peer;\n")
        self.write("hosts.rs", "pub(crate) struct Hosts;\n#[cfg(test)]\npub(crate) mod test_support;\n")
        self.write("hosts/test_support.rs", "pub(crate) fn named_setup() {}\n")
        self.write("mock_peer.rs", "pub(crate) fn connect() {}\n")
        self.write("palette.rs", "pub(crate) mod model;\n#[cfg(test)]\npub(crate) mod tests;\n")
        self.write("palette/model.rs", "pub(crate) struct Model;\n")
        self.write("palette/tests.rs", "mod input;\nmod keys;\npub(crate) mod support;\nmod view;\n")
        self.write("palette/tests/support.rs", "pub(crate) fn connected() {}\n")
        self.write("palette/tests/keys.rs", "#[test]\nfn keys() {}\n")
        self.write("shell/mod.rs", "mod bar;\n")

    def write(self, path, text):
        target = self.root / "crates/yebisu/src" / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(text)

    def helpers(self, test):
        return named_test_files.helper_files(self.root, test)

    def test_a_use_tree_and_a_path_expression_name_their_helpers(self):
        self.write("palette/tests/input.rs",
                   "use super::support::{connected};\n"
                   "#[test]\nfn escape() {\n    connected();\n    crate::hosts::test_support::named_setup();\n}\n")
        self.assertEqual(self.helpers("palette::tests::input::escape"),
                         ["crates/yebisu/src/palette/tests/support.rs", "crates/yebisu/src/hosts/test_support.rs"])
        # A nested use tree, and a path that only starts at a test module (`super::support::...`).
        self.write("palette/tests/view.rs",
                   "use crate::{\n    hosts::test_support::{named_setup},\n    palette::model::Model,\n};\n"
                   "#[test]\nfn draws() { super::support::connected(); }\n")
        self.assertEqual(self.helpers("palette::tests::view::draws"),
                         ["crates/yebisu/src/hosts/test_support.rs", "crates/yebisu/src/palette/tests/support.rs"])

    def test_a_test_that_names_no_helper_has_none(self):
        # A sibling test module (keys.rs) is not a helper unless it is named; production and
        # test-or-Simulator modules (palette::model, mock_peer) are never helpers.
        self.write("palette/tests/input.rs",
                   "use crate::palette::model::Model;\n#[test]\nfn escape() { crate::mock_peer::connect(); }\n")
        self.assertEqual(self.helpers("palette::tests::input::escape"), [])

    def test_helpers_of_a_helper_are_followed(self):
        self.write("palette/tests/support.rs", "use crate::hosts::test_support::named_setup;\n")
        self.write("palette/tests/input.rs", "#[test]\nfn escape() { super::support::connected(); }\n")
        self.assertEqual(self.helpers("palette::tests::input::escape"),
                         ["crates/yebisu/src/palette/tests/support.rs", "crates/yebisu/src/hosts/test_support.rs"])

    def test_only_modules_that_compile_only_under_test_are_helpers(self):
        # cfg(all(test, ..)) over two lines with a comment in between counts; cfg(any(test, ..)) and
        # cfg(not(test)) do not.
        self.write("hosts.rs", "#[cfg(all(\n    test,\n    not(target_os = \"ios\")\n))]\n// helpers\n"
                   "pub(crate) mod test_support;\n#[cfg(any(test, target_os = \"ios\"))]\npub(crate) mod either;\n"
                   "#[cfg(not(test))]\npub(crate) mod production;\n")
        self.write("hosts/either.rs", "pub(crate) fn x() {}\n")
        self.write("hosts/production.rs", "pub(crate) fn y() {}\n")
        self.write("palette/tests/input.rs",
                   "#[test]\nfn escape() {\n    crate::hosts::test_support::named_setup();\n"
                   "    crate::hosts::either::x();\n    crate::hosts::production::y();\n}\n")
        self.assertEqual(self.helpers("palette::tests::input::escape"), ["crates/yebisu/src/hosts/test_support.rs"])

    def test_comments_and_literals_name_nothing(self):
        self.write("palette/tests/input.rs",
                   "// crate::hosts::test_support::named_setup();\n/* super::support::connected() */\n"
                   "#[test]\nfn escape() {\n    let _ = \"crate::hosts::test_support\";\n"
                   "    let _ = r#\"super::support::x\"#;\n    let _ = '{';\n}\n")
        self.assertEqual(self.helpers("palette::tests::input::escape"), [])

    def test_a_glob_import_lets_a_bare_module_name_reach_a_helper(self):
        self.write("palette/tests/input.rs", "use super::*;\n#[test]\nfn escape() { support::connected(); }\n")
        self.assertEqual(self.helpers("palette::tests::input::escape"), ["crates/yebisu/src/palette/tests/support.rs"])

    def test_an_inline_tests_module_resolves_super_from_itself(self):
        # In shell/bar.rs, `super::` inside `mod tests { .. }` is shell::bar, whose test-only child is
        # shell/bar/fixture.rs.
        self.write("shell/bar.rs", "fn draw() {}\n#[cfg(test)]\nmod fixture;\n#[cfg(test)]\nmod tests {\n"
                   "    use super::fixture::sample;\n    #[test]\n    fn draws() { super::draw(); }\n}\n")
        self.write("shell/bar/fixture.rs", "pub(super) fn sample() {}\n")
        self.assertEqual(self.helpers("shell::bar::tests::draws"), ["crates/yebisu/src/shell/bar/fixture.rs"])

    def test_the_defining_files_and_a_python_test_are_not_their_own_helpers(self):
        self.write("palette/tests/input.rs", "use super::*;\n#[test]\nfn escape() {}\n")
        self.assertEqual(self.helpers("palette::tests::input::escape"), [])
        self.assertEqual(self.helpers("python:scripts.ios.test_p12_oracle.BootResetGeometryTests.test_geometry"), [])

    def test_a_path_to_a_module_without_a_file_fails_closed(self):
        test = "palette::tests::input::escape"
        for text, message in (
            ("#[test]\nfn escape() { super::fixture::x(); }\n",
             "crates/yebisu/src/palette/tests/input.rs: no file for `mod fixture` under crates/yebisu/src/palette/tests"),
            ("#[test]\nfn escape() { super::super::super::super::x(); }\n",
             "crates/yebisu/src/palette/tests/input.rs: `super::super::super::super::x` goes above the crate root"),
        ):
            with self.subTest(text=text):
                named_test_files.clear_caches()
                self.write("palette/tests.rs", "mod input;\n#[cfg(test)]\nmod fixture;\npub(crate) mod support;\n")
                self.write("palette/tests/input.rs", text)
                with self.assertRaises(SystemExit) as raised:
                    self.helpers(test)
                self.assertEqual(str(raised.exception), f"{test}: {message}")


def load(name, filename):
    spec = importlib.util.spec_from_file_location(name, HERE / filename)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


# The case test files that use each shared test helper of the crate, by `git grep` (independent of
# the resolver): `git grep -lE 'super::support|tests::support' -- crates/yebisu/src/<dir>` and
# `git grep -l 'hosts::test_support' -- crates/yebisu/src`. A helper missing here is used by no
# file that defines a case's named test (other users, such as host_settings/test_support.rs's, are
# left out). A new case whose test uses a helper fails CrateHelpers until it is added here.
HELPER_USERS = {
    "palette/tests/support.rs": [
        "palette/tests/entry_points.rs", "palette/tests/field.rs", "palette/tests/input.rs",
        "palette/tests/keyboard_requests.rs", "palette/tests/lifecycle.rs", "palette/tests/model.rs",
        "palette/tests/retirement.rs", "palette/tests/view.rs", "native_menus_palette_tests.rs"],
    "settings_pages/tests/support.rs": [
        "settings_pages/tests/host_switch.rs", "settings_pages/tests/persistence.rs",
        "settings_pages/tests/save_status.rs", "settings_pages/tests/toolbar_sync.rs"],
    "hosts/test_support.rs": [
        "actions/herdr_keys/host_tests.rs", "shell/compact/tests.rs", "shell/herdr2_frame/new_space_tests.rs",
        "shell/herdr2_frame_tests/session.rs", "shell/rail_tests/a11y.rs", "shell/rail_tests/canvas.rs",
        "shell/sidebar_list_tests.rs", "shell/sidebar_tests/identity.rs", "shell/status_bar_tests.rs"],
    "core/screen_tests/support.rs": [
        "core/screen_tests/hidden.rs", "core/screen_tests/keyboard_zoom.rs", "core/screen_tests/links.rs",
        "core/screen_tests/minimum.rs", "core/screen_tests/narrow.rs", "core/screen_tests/scroll.rs",
        "core/screen_tests/tree.rs", "core/screen_tests/wrap.rs"],
    "shell/edit_bar_tests/support.rs": [
        "shell/edit_bar_tests/cancel.rs", "shell/edit_bar_tests/chrome.rs", "shell/edit_bar_tests/scroll.rs",
        "shell/edit_bar_tests/status.rs", "shell/edit_bar_tests/visibility.rs"],
    "shell/host_menus_tests/support.rs": [
        "shell/host_menus_tests/edit.rs", "shell/host_menus_tests/forward.rs", "shell/host_menus_tests/labels.rs",
        "shell/host_menus_tests/long_press.rs", "shell/host_menus_tests/scope.rs"],
    "shell/single_pane_tests/support.rs": [
        "shell/single_pane_tests/herdr2.rs", "shell/single_pane_tests/release.rs", "shell/single_pane_tests/rule.rs",
        "shell/single_pane_tests/split.rs", "shell/single_pane_tests/zoom.rs"],
}
TEST_ATTRIBUTE = re.compile(r"#\[\s*(?:\w+::)*test\b")


def crate_modules():
    """{file: (module, compiles only under test)} for every module file of the crate, from main.rs
    through every `mod` declaration (inline modules included)."""
    found = {}
    pending = [()]
    while pending:
        module = pending.pop()
        file, _, inline, _ = named_test_files._place(ROOT, module)
        code = named_test_files._code(named_test_files._read(file))
        spans = []
        for match in named_test_files.MOD.finditer(code):
            if match.group(2) == "{":
                depth = 0
                for stop in range(match.end() - 1, len(code)):
                    depth += {"{": 1, "}": -1}.get(code[stop], 0)
                    if depth == 0:
                        break
                spans.append((match.start(), stop, match.group(1)))
        holder = module[:len(module) - len(inline)]
        for match in named_test_files.MOD.finditer(code):
            child = (*holder, *named_test_files._scope(spans, match.start()), match.group(1))
            place = named_test_files._place(ROOT, child)
            name = os.path.normpath(str(place[0].relative_to(ROOT)))
            if place[2] or name in found:
                continue
            found[name] = (child, place[3])
            pending.append(child)
    return found


class CrateHelpers(unittest.TestCase):
    """Review M1 of PR #319 on this repository's crate: for every helper file in the crate's test trees
    (a file that compiles only under test and defines no test function), a diff of only that file
    selects exactly the cases whose tests use it, in p12-mutations.py and in layout-mutations.py."""

    @classmethod
    def setUpClass(cls):
        named_test_files.clear_caches()
        cls.modules = crate_modules()
        cls.helpers = sorted(path for path, (_, test_only) in cls.modules.items()
                             if test_only and not TEST_ATTRIBUTE.search((ROOT / path).read_text()))
        cls.scripts = {"p12": load("p12_mutations", "p12-mutations.py"),
                       "layout": load("layout_mutations", "layout-mutations.py")}

    def test_the_crate_walk_reaches_every_file_and_finds_the_helpers(self):
        files = {os.path.normpath(str(path.relative_to(ROOT))) for path in (ROOT / SRC).rglob("*.rs")}
        self.assertEqual(files - set(self.modules), {SRC + "main.rs"})
        for path in HELPER_USERS:
            self.assertIn(SRC + path, self.helpers)
        # Every file under a tests/ or X_tests/ directory, or named X_tests.rs, is in a test tree.
        for path, (_, test_only) in self.modules.items():
            if re.search(r"(^|/)(tests|\w+_tests)(/|\.rs$)", path.removeprefix(SRC)):
                self.assertTrue(test_only, path)

    def expected(self, script, helper):
        """The cases whose test-defining files use HELPER (HELPER_USERS) or are HELPER, plus those the
        older X_tests/ rule selects for it."""
        short = helper.removeprefix(SRC)
        users = {helper, *(SRC + path for path in HELPER_USERS.get(short, []))}
        return [name for name, filename, _, _, test in script.CASES
                if users & set(script.defining_files(script.ROOT, test)) or self.stem(script, name, filename, helper)]

    def stem(self, script, name, filename, helper):
        """Whether the X_tests.rs / X_tests/ rule selects the case for HELPER (support.rs files under a
        case's own X_tests/ directory)."""
        if script is self.scripts["p12"]:
            return any(script.touches(path, {helper}) for path in script.case_files(name, filename))
        return script.touches(filename, {helper})

    def check(self, label):
        script = self.scripts[label]
        for helper in self.helpers:
            with self.subTest(helper=helper):
                self.assertEqual(script.select([helper]), self.expected(script, helper))

    def test_every_helper_file_selects_exactly_the_p12_cases_whose_tests_use_it(self):
        self.check("p12")

    def test_every_helper_file_selects_exactly_the_layout_cases_whose_tests_use_it(self):
        self.check("layout")

    def test_the_m1_helpers_select_their_users(self):
        # The review M1 reproductions: before this rule each selected no case.
        p12, layout = self.scripts["p12"], self.scripts["layout"]
        palette = [name for name, *_, test in p12.CASES if test.startswith("palette::tests::")]
        self.assertEqual(len(palette), 50)
        self.assertEqual(sorted(p12.select([SRC + "palette/tests/support.rs"])), sorted([*palette, "M-F8-palette"]))
        self.assertEqual(layout.select([SRC + "palette/tests/support.rs"]), ["l6-catalog-filter"])
        self.assertEqual(layout.select([SRC + "settings_pages/tests/support.rs"]),
                         ["l1-input-options-saved", "l1-saved-after-write", "l1-toolbar-sheet-sync"])
        self.assertEqual(layout.select([SRC + "hosts/test_support.rs"]),
                         ["l2a-reconnect-condition", "l3-notification-target", "l8-status-less", "l8-error-order",
                          "l8-new-space"])
        for path in ("settings_pages/tests/support.rs", "hosts/test_support.rs"):
            self.assertEqual(p12.select([SRC + path]), [])

    def test_an_unrelated_file_selects_nothing(self):
        for label, script in self.scripts.items():
            for path in ("docs/ci-simulator.md", SRC + "host_settings/test_support.rs", SRC + "core/paste_test_support.rs",
                         SRC + "palette/tests/supports.rs", SRC + "mock_peer.rs", "Cargo.lock"):
                with self.subTest(script=label, path=path):
                    self.assertEqual(script.select([path]), [])


if __name__ == "__main__":
    unittest.main()
