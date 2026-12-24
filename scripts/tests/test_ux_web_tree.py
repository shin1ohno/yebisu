"""The rules that turn the app into its browser build (scripts/ux-lab/web/tree.py)."""
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "ux-lab/web"))
import tree  # noqa: E402


def attribute(predicate, item="fn shown() {}", **options):
    """What a cfg on `item` becomes."""
    text = tree.convert(f"#[cfg({predicate})]\n{item}\n", **options)
    return text.split("\n")[0].removeprefix("#[cfg(").removesuffix(")]")


class Predicates(unittest.TestCase):
    def test_app_code_that_host_tests_build_joins_the_browser(self):
        self.assertEqual(attribute('any(target_os = "ios", test)'), 'any(ux_web, test, target_os = "ios")')
        self.assertEqual(attribute('any(\n    test,\n    all(target_os = "ios", target_abi = "sim")\n)'),
                         'any(ux_web, test, all(target_os = "ios", target_abi = "sim"))')
        self.assertEqual(attribute('not(any(target_os = "ios", test))'),
                         'not(any(ux_web, test, target_os = "ios"))')

    def test_the_host_variant_of_app_code_joins_the_browser(self):
        self.assertEqual(attribute('all(test, not(target_os = "ios"))'),
                         'all(any(ux_web, test), not(target_os = "ios"))')
        self.assertEqual(attribute("all(test, ux_lab)"), "any(ux_web, all(test, ux_lab))")

    def test_what_only_tests_or_devices_use_stays_out(self):
        for predicate in ("test", 'target_os = "ios"', 'all(target_os = "ios", target_abi = "sim")',
                          'any(test, all(target_os = "ios", not(target_abi = "sim")))',
                          'all(target_os = "ios", target_abi = "sim", feature = "test-support")'):
            self.assertEqual(attribute(predicate), predicate)
        host = 'all(test, not(target_os = "ios"))'
        self.assertEqual(attribute(host, '#[path = "x_tests.rs"]\nmod x_tests;'), host)
        self.assertEqual(attribute(host, "pub(crate) mod test_support;"), host)
        self.assertEqual(attribute(host, "fn count() -> u64 {\n    COUNT.get()\n}\n"
                                         "#[cfg(test)]\nthread_local! {\n    static COUNT: Cell<u64> = x;\n}"), host)

    def test_a_production_half_keeps_the_test_half_out(self):
        text = ('#[cfg(all(test, not(target_os = "ios")))]\nfn step() { STEPS }\n'
                '#[cfg(not(all(test, not(target_os = "ios"))))]\nfn step() {}\n')
        self.assertEqual(tree.convert(text), text)
        text = '#[cfg(all(test, ux_lab))]\nsource: Lab,\n#[cfg(all(test, not(ux_lab)))]\nsource: Off,\n'
        self.assertEqual(tree.convert(text), text)

    def test_stand_ins_take_plain_test_items_but_no_test_module(self):
        self.assertEqual(attribute("test", stand_ins=True), "any(ux_web, test)")
        self.assertEqual(attribute("not(test)", stand_ins=True), "not(any(ux_web, test))")
        self.assertEqual(attribute("test", "mod tests;", stand_ins=True), "test")

    def test_comments_and_strings_are_not_code(self):
        text = '// #[cfg(any(target_os = "ios", test))]\nlet a = "#[cfg(any(target_os = \\"ios\\", test))]";\n'
        self.assertEqual(tree.convert(text), text)
        self.assertIn("ux_web", tree.convert('let a = f("x", cfg!(any(target_os = "ios", test)));\n'))


class Files(unittest.TestCase):
    def test_what_a_file_takes_from_its_tests_comes_from_the_browser_entry(self):
        text = tree.convert('#[cfg(all(test, not(target_os = "ios")))]\nuse retry_tests::BackgroundTask;\n')
        self.assertEqual(text, '#[cfg(all(test, not(target_os = "ios")))]\nuse retry_tests::BackgroundTask;\n'
                               '#[cfg(ux_web)]\nuse crate::ux_lab::web::BackgroundTask;\n')

    def test_a_socket_pair_is_in_memory(self):
        text = tree.convert("use std::{\n    io::Read,\n    os::unix::net::UnixStream,\n    sync::Arc,\n};\n")
        self.assertEqual(text, "use lab_unixstream::UnixStream;\nuse std::{\n    io::Read,\n    sync::Arc,\n};\n")

    def test_only_reached_lab_modules_are_built(self):
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            (folder / "mod.rs").write_text("mod fleet;\nmod hands;\nmod host;\nmod pager;\nmod plan;\nmod screen;\n"
                                           "#[cfg(ux_web)]\npub(crate) mod web;\nmod tests;\n"
                                           "static WORLD: Option<host::World> = None;\n")
            (folder / "host.rs").write_text("use super::{WORLD, fleet::{Agent, screen}};\n")
            (folder / "fleet.rs").write_text("use super::plan::Step;\npub struct Agent;\nmod fleet_tests;\n")
            (folder / "pager.rs").write_text("impl Agent {\n}\n")
            for name in ("hands", "plan", "screen", "web", "tests"):
                (folder / f"{name}.rs").write_text("")
            self.assertEqual(tree.lab_modules(folder), {"fleet", "host", "pager", "plan", "web"})
            self.assertIn("#[cfg(not(ux_web))]\nmod fleet_tests;\n", (folder / "fleet.rs").read_text())
            text = (folder / "mod.rs").read_text()
            for name in ("hands", "screen", "tests"):
                self.assertIn(f"#[cfg(not(ux_web))]\nmod {name};\n", text)

    def test_an_edit_that_no_longer_fits_stops_the_build(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "main.rs"
            path.write_text("fn start() {\n")
            with self.assertRaises(tree.Misfit):
                tree.replace(path, "fn main() {\n", "")


if __name__ == "__main__":
    unittest.main()
