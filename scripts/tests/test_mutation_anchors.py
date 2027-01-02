"""Every source mutation list still has its anchors.

A mutation replaces an exact source fragment. When a feature rewrites that
fragment the case can no longer run, and the lists that only a person starts
did not say so for weeks. Pure file reads; no build.
"""
import importlib.util
from pathlib import Path
import shlex
import sys
import unittest

ROOT = Path(__file__).resolve().parents[2]
SRC = "crates/yebisu/src/"


def load(script):
    spec = importlib.util.spec_from_file_location("mutations_" + Path(script).stem.replace("-", "_"), ROOT / script)
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    # `-I` leaves out the script's own folder, where its imports are.
    sys.path.insert(0, str((ROOT / script).parent))
    try:
        spec.loader.exec_module(module)
    finally:
        sys.path.pop(0)
    return module


def rows(cases, prefix=SRC):
    """(name, edits) of cases that are (name, file, old, new, ...)."""
    return [(name, [(prefix + path, old, new)]) for name, path, old, new, *_ in cases]


def p12(module):
    return [(name, [*edits, *((SRC + path, old, new) for path, old, new in module.EXTRA_EDITS.get(name, []))])
            for name, edits in rows(module.CASES)]


def offline(module):
    return [(case.name, [(case.path, case.anchor, case.replacement)]) for case in module.CASES]


def queries(module):
    return [(name, [(path, old, new)]) for name, (path, old, new, _) in module.CASES.items()]


# Each script that holds a list, and its cases as (name, [(file, old, new), ...]).
LISTS = {
    "crates/yebisu-et/scripts/mutations.py": lambda m: rows(m.CASES, "crates/yebisu-et/"),
    "scripts/check-discard-mutations.py": lambda m: rows(m.MUTATIONS),
    "scripts/ios/layout-mutations.py": lambda m: rows(m.CASES),
    "scripts/ios/p12-mutations.py": p12,
    "scripts/ios/p13-mutate.py": lambda m: rows(m.CASES, ""),
    "scripts/ios/p13-query-check.py": queries,
    "scripts/ios/rename-mutations.py": lambda m: rows(m.CASES),
    "scripts/offline-doc-mutations.py": offline,
    "scripts/search-mutations.py": lambda m: [(name, edits) for name, edits, _ in m.MUTATIONS],
}


def et_interop():
    """The `negative_case NAME FILE BEFORE AFTER ...` calls of a shell script."""
    text = (ROOT / "scripts/et-interop.sh").read_text().replace("\\\n", " ")
    calls = [shlex.split(line) for line in text.splitlines() if line.strip().startswith("negative_case ")]
    return [(name, [(path, old, new)]) for _, name, path, old, new, *_ in calls]


def stale(cases, counts, read):
    """The edits whose fragment does not occur as often as the script wants:
    once, or what its ANCHOR_COUNTS says for a case that replaces each one."""
    found = []
    for name, edits in cases:
        texts = {}
        for path, old, new in edits:
            text = texts.get(path) or read(path)
            count = text.count(old)
            if count != counts.get(name, 1):
                found.append(f"{name}: {path} holds {count} times {old!r}")
            texts[path] = text.replace(old, new)
    return found


class MutationAnchors(unittest.TestCase):
    def test_every_anchor_of_every_list_occurs_exactly_once(self):
        for script, cases in LISTS.items():
            with self.subTest(script):
                module = load(script)
                listed = cases(module)
                self.assertGreater(len(listed), 0)
                counts = getattr(module, "ANCHOR_COUNTS", {})
                self.assertEqual(stale(listed, counts, lambda path: (ROOT / path).read_text()), [])

    def test_every_anchor_of_the_interop_script_occurs_exactly_once(self):
        cases = et_interop()
        self.assertEqual(len(cases), 4)
        self.assertEqual(stale(cases, {}, lambda path: (ROOT / path).read_text()), [])

    def test_no_list_is_left_out(self):
        found = {str(path.relative_to(ROOT)) for folder in ("scripts", "crates") for path in (ROOT / folder).rglob("*mutat*.py")
                 if not path.name.startswith("test_")}
        # It runs the cases of p13-query-check.py.
        self.assertEqual(found - {"scripts/ios/p13-query-mutate.py"}, set(LISTS) - {"scripts/ios/p13-query-check.py"})

    def test_a_missing_and_a_doubled_anchor_are_reported(self):
        source = "one two two"
        cases = [("gone", [("a.rs", "three", "x")]), ("twice", [("a.rs", "two", "x")]), ("fine", [("a.rs", "one", "x")]),
                 ("second edit", [("a.rs", "one", "x"), ("a.rs", "one", "y")])]
        self.assertEqual([line.split(":")[0] for line in stale(cases, {}, lambda _: source)],
                         ["gone", "twice", "second edit"])
        self.assertEqual(stale(cases[1:2], {"twice": 2}, lambda _: source), [])


if __name__ == "__main__":
    unittest.main()
