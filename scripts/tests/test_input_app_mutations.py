import importlib.util
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest

path = Path(__file__).resolve().parents[1] / "input-app-mutations.py"
spec = importlib.util.spec_from_file_location("input_app_mutations", path)
module = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = module
spec.loader.exec_module(module)

# The revision of each fork that was looked at: it holds the commits of
# PINNED (`git merge-base --is-ancestor`). Look again before changing one.
REVIEWED = {
    "gpui-pre": "fb53487295ce2034d42db1c8c4c52062c7d9d176",
    "herdr-uikit": "89756092721fc231a0ff7c98926d7172bcd65e45",
}


def pins(root=module.ROOT):
    manifest = (root / "Cargo.toml").read_text(encoding="utf-8")
    return dict(re.findall(r'^([\w-]+) = \{ git = "[^"]+", rev = "(\w+)" \}', manifest, re.M))


class InputAppMutationsTests(unittest.TestCase):
    def test_every_app_fault_has_one_case_with_unique_anchors_and_a_test(self):
        self.assertEqual(module.problems(), [])

    def test_a_missing_a_second_and_a_foreign_case_are_reported(self):
        first, *rest = module.CASES
        self.assertIn(f"{first.fault} part {first.part}: a fault of the app without a case", module.problems(rest))
        self.assertIn(f"{first.fault} part {first.part}: two cases", module.problems([first, *module.CASES]))
        foreign = type(first)("F01", 0, first.edits)
        self.assertIn("F01 part 0: a case without a fault of the app", module.problems([foreign, *module.CASES]))

    def test_the_copy_has_a_version_of_its_own(self):
        # Else its builds and those of the working tree replace each other.
        crates = len(list(module.ROOT.glob("crates/*/Cargo.toml")))
        for name, count in (("Cargo.toml", 1), ("Cargo.lock", crates)):
            text = (module.ROOT / name).read_text(encoding="utf-8")
            changed = module.own_version(text)
            self.assertEqual(changed.count('version = "0.0.0-mutation"'), count, name)
            self.assertEqual(len(changed.splitlines()), len(text.splitlines()))

    def test_faults_mended_in_a_fork_stay_mended_while_the_pin_does(self):
        for (fault, _), (crate, commit) in module.PINNED.items():
            with self.subTest(fault=fault):
                self.assertEqual(pins()[crate], REVIEWED[crate], f"look whether the new {crate} still holds {commit}")
                lock = (module.ROOT / "Cargo.lock").read_text(encoding="utf-8")
                self.assertIn(f"{crate}?rev={REVIEWED[crate]}#{REVIEWED[crate]}", lock)

    def test_a_mechanism_that_is_gone_is_found_when_it_comes_back(self):
        self.assertEqual(module.mechanisms(), {})
        with tempfile.TemporaryDirectory() as folder:
            for case in module.GONE:
                with self.subTest(case=case.name):
                    source = Path(folder) / case.name / module.SRC
                    source.mkdir(parents=True)
                    for path, text in module.core.mutated(case).items():
                        (source / Path(path).name).write_text(text, encoding="utf-8")
                    (source / "root.rs").write_text("window.handle_input(&self.focus, handler, cx);", encoding="utf-8")
                    self.assertEqual(list(module.mechanisms(Path(folder) / case.name)), [(case.fault, case.part)])

    def test_the_command_line_checks_anchors_without_building(self):
        result = subprocess.run([sys.executable, str(path), "--check-anchors"], capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"{len(module.CASES) + len(module.GONE)} cases and {len(module.PINNED)} pins", result.stdout)


if __name__ == "__main__":
    unittest.main()
