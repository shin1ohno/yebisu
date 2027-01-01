import importlib.util
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest

path = Path(__file__).resolve().parents[1] / "input-mutations.py"
spec = importlib.util.spec_from_file_location("input_mutations", path)
module = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = module
spec.loader.exec_module(module)
Case = type(module.CASES[0])

TEST = "past_faults::handback::named"
FAILED = f"running 1 test\ntest {TEST} ... FAILED\n\nthread 'x' panicked at a.rs:1:2:\nF01 part 0:\n lost\nnote: run with\n"


class InputMutationsTests(unittest.TestCase):
    def test_every_core_fault_has_one_case_with_unique_anchors_and_a_test(self):
        self.assertEqual(module.problems(), [])

    def test_a_missing_a_second_and_a_foreign_case_are_reported(self):
        first, *rest = module.CASES
        self.assertIn(f"{first.fault} part {first.part}: a fault of the core without a case", module.problems(rest))
        self.assertIn(f"{first.fault} part {first.part}: two cases", module.problems([first, *module.CASES]))
        # F16 is a commit without a product fault.
        foreign = Case("F16", 0, first.edits)
        self.assertIn("F16 part 0: a case without a fault of the core", module.problems([foreign, *module.CASES]))

    def test_an_anchor_must_occur_once_and_an_edit_must_change_something(self):
        for text in ("missing", "anchor anchor"):
            with self.assertRaises(ValueError):
                module.replaced(text, "anchor", "mutant")
        self.assertEqual(module.replaced("one anchor", "anchor", "mutant"), "one mutant")
        first, *rest = module.CASES
        file, before, _ = first.edits[0]
        for edit in ((file, "no such text", "x"), (file, before, before)):
            broken = Case(first.fault, first.part, (edit,))
            self.assertTrue(any(line.startswith(f"{first.name}: ") for line in module.problems([broken, *rest])), edit)

    def test_a_mistake_that_no_longer_fits_the_source_is_reported(self):
        first = module.SPECS[0]
        broken = type(first)("broken", first.search, first.faults, ((first.edits[0][0], "no such text", "x"),))
        self.assertTrue(any(line.startswith("broken: ") for line in module.problems(specs=[broken])))
        self.assertEqual(len({case.name for case in module.SPECS}), len(module.SPECS))

    def test_only_a_failure_of_the_named_test_is_a_catch(self):
        self.assertEqual(module.verdict(FAILED, 101, TEST), ("CAUGHT", "F01 part 0: lost"))
        for output, code, word in (
            ("error[E0308]: mismatched types\nerror: could not compile `yebisu-input`", 101, "DID NOT COMPILE"),
            ("running 0 tests\ntest result: ok", 0, "DID NOT RUN"),
            (f"running 1 test\ntest {TEST} ... ok\n", 0, "SURVIVED"),
            (FAILED.replace(TEST, "past_faults::other"), 101, "SURVIVED"),
            ("running 1 test\n\nHUNG after 1 s\n", -9, "HUNG"),
        ):
            with self.subTest(word=word):
                self.assertEqual(module.verdict(output, code, TEST)[0], word)

    def test_a_trace_is_judged_by_its_last_line_and_the_first_difference(self):
        right, wrong = "RIGHT: every letter arrived", "WRONG after call 11: letter1 is lost"
        self.assertEqual(module.traced(f"   1 gone\n{wrong}\n"), (wrong, ""))
        self.assertEqual(module.traced(f"PARTED at call 7: this core\nON ITS WAY\n{right}\n"), (right, "PARTED at call 7"))
        restless = "NEVER QUIET from call 9: the core asks"
        self.assertEqual(module.traced(f"{restless}\n{right}\n"), (restless, ""))
        self.assertEqual(module.traced(f"{restless}\n{wrong}\n"), (wrong, ""))
        self.assertEqual(module.traced(""), ("", ""))

    def test_the_mistakes_a_trace_has_to_show_are_cases(self):
        names = [case.name for case in module.CASES]
        self.assertGreater(len(module.TRACED), 20)
        self.assertEqual(len(set(module.TRACED)), len(module.TRACED))
        self.assertEqual([name for name in module.TRACED if name not in names], [])

    def test_a_test_that_hangs_ends_with_what_it_started(self):
        code = ("import subprocess, sys, time; "
                "child = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(60)']); "
                "print(child.pid, flush=True); time.sleep(60)")
        result = module.bounded([sys.executable, "-c", code], 2)
        self.assertIn("HUNG after 2 s", result.stdout)
        child = int(result.stdout.split()[0])
        for _ in range(50):
            state = subprocess.run(["ps", "-o", "stat=", "-p", str(child)], capture_output=True, text=True).stdout.strip()
            if not state or state.startswith("Z"):
                return
            time.sleep(0.1)
        self.fail(f"process {child} is still running: {state}")

    def test_the_copy_is_the_original_again_after_a_case(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for crate in module.CRATES:
                (root / crate).mkdir(parents=True)
                (root / crate / "a.rs").write_text("original")
            (root / "Cargo.toml").write_text('[workspace]\nmembers = [\n  "crates/yebisu",\n]\n\n[patch.crates-io]\nx = 1\n')
            copy = module.Copy(1, root)
            manifest = (copy.tree / "Cargo.toml").read_text()
            self.assertIn('members = ["crates/yebisu-input", "crates/yebisu-input-lab"]', manifest)
            self.assertNotIn("patch", manifest)
            one, two = (f"{crate}/a.rs" for crate in module.CRATES)
            copy.write({one: "changed"})
            self.assertEqual((copy.tree / one).read_text(), "changed")
            copy.write({two: "changed"})
            self.assertEqual((copy.tree / one).read_text(), "original")
            self.assertEqual((root / two).read_text(), "original")
            # A change in the working tree meanwhile does not get into the copy.
            (root / two).write_text("edited meanwhile")
            copy.write({})
            self.assertEqual((copy.tree / two).read_text(), "original")

    def test_a_new_copy_is_newer_than_the_build_of_the_last_one(self):
        # Cargo compares times: with the old ones, a build of a changed file would pass for the original's.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for crate in module.CRATES:
                (root / crate).mkdir(parents=True)
                (root / crate / "a.rs").write_text("original")
            (root / "Cargo.toml").write_text('members = ["crates/yebisu"]\n')
            built = root / "built"
            built.write_text("")
            copy = module.Copy(1, root)
            self.assertGreaterEqual((copy.tree / module.CRATES[0] / "a.rs").stat().st_mtime_ns, built.stat().st_mtime_ns)

    def test_each_timing_is_counted_alone_and_a_mac_only_for_what_no_ipad_shows(self):
        old, new = ("find", True, False, "keys", "lost"), ("hosts", True, False, "keys", "raw")

        def sights(shows):
            asked = []

            def shown(timing, surface):
                asked.append((timing, surface))
                return {old} | ({new} if (timing, surface) in shows else set())
            return module.sights(shown, lambda timing, surface: {old}), asked

        found, asked = sights({("fast", "hosts")})
        self.assertEqual(found, {"fast": ("hosts", 1, ["raw"])})
        self.assertNotIn("mac", {timing for timing, _ in asked})
        self.assertEqual(sights({("mac", "find")})[0], {"mac": ("find", 1, ["raw"])})
        # What the unchanged core shows as well is no sight.
        self.assertEqual(sights(set())[0], {})

    def test_the_deepest_order_of_an_unfinished_search_is_no_fault(self):
        head = "find keys Pad states 9 steps 20 depth 3 closed false in 0.1s\n"
        deepest = "  deepest\n    Turn -> [] |\n    Turn -> [] |\n    Turn -> [] |\n    probe []\n  layers [1]\n"
        self.assertEqual(module.shortest(head + deepest), {})
        lost = "  lost x4\n    Press(Letter) -> [] |\n    Turn -> [Fault(Lost)] |\n    probe []\n"
        self.assertEqual(module.shortest(head + lost + deepest), {"lost": 2})

    def test_the_command_line_checks_anchors_without_building(self):
        result = subprocess.run([sys.executable, str(path), "--check-anchors"], capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        records = json.loads((module.ROOT / module.RECORDS).read_text())
        self.assertIn(f"and {len(module.SPECS)} mistakes", result.stdout)
        core = sum(part["layer"] == "core" for record in records for part in [record, *record.get("more", [])])
        self.assertIn(f"{core} cases", result.stdout)


if __name__ == "__main__":
    unittest.main()
