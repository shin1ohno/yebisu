"""Exercise the build script of the input lab's public page."""
import importlib.util
from itertools import combinations
import json
from pathlib import Path
import re
import tempfile
import unittest

PAGE = Path(__file__).resolve().parents[2] / "crates/yebisu-input-lab/page"
spec = importlib.util.spec_from_file_location("input_page", PAGE / "build.py")
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


def record(surface, groups, hardware=True, tight=False, **more):
    return {"surface": surface, "groups": list(groups), "hardware": hardware, "tight": tight, "states": 10, "steps": 20,
            "closed": True, "faults": {}, "kinds": {"key-letter": 1}, **more}


def sweep(size=1, mac=False):
    """What `sweep all SIZE` writes, with every search closed."""
    return [record(surface, groups, *window)
            for surface in module.SURFACES for groups in combinations(module.GROUPS, size) for window in module.windows(groups, mac)]


def keyed(records):
    return {module.key(one): one for one in records}


def cell(atlas, surface, group):
    row = next(row for row in atlas["rows"] if row["surface"] == surface)
    return row["cells"][list(module.GROUPS).index(group)]


class InputPageTests(unittest.TestCase):
    def test_every_kind_group_and_surface_of_the_lab_has_a_name(self):
        known = module.of_the_lab()
        self.assertEqual(module.unnamed(known), [])
        self.assertEqual([len(known["group"]), len(known["surface"])], [13, 8])
        # A name that nothing uses is a kind that was renamed.
        self.assertEqual(module.KINDS.keys() - set(known["kind"]), set())
        self.assertEqual(module.GROUPS.keys() - set(known["group"]), set())

    def test_a_kind_or_group_without_a_name_fails_the_build(self):
        known = {"kind": ["key-letter", "new-kind"], "group": [], "surface": []}
        odd = record("find", ["Held", "Odd"], kinds={"other-kind": 1})
        self.assertEqual(module.unnamed(known, [odd]), [
            "kind new-kind has no name in build.py", "kind other-kind has no name in build.py", "group Odd has no name in build.py",
        ])
        with self.assertRaisesRegex(module.PageError, "other-kind"):
            module.page(keyed([odd]), keyed(sweep()))

    def test_only_a_closed_search_counts_as_complete(self):
        records = sweep()
        for one in records:
            if one["surface"] == "find" and one["groups"] == ["Keys"]:
                one["closed"] = False
            if one["surface"] == "find" and one["groups"] == ["Paste"]:
                one["faults"] = {"lost": 2}
        # One of the three windows with the software keyboard did not run, and one search not at all.
        gone = {module.key(record("find", ["Soft"], False, True)), module.key(record("find", ["Menu"]))}
        atlas, summary = module.atlas("iPad", {name: one for name, one in keyed(records).items() if name not in gone})
        states = {group: (cell(atlas, "find", group)["state"], cell(atlas, "find", group)["closed"], cell(atlas, "find", group)["of"])
                  for group in ("Held", "Keys", "Soft", "Menu", "Paste")}
        self.assertEqual(states, {"Held": ("closed", 1, 1), "Keys": ("open", 0, 1), "Soft": ("open", 2, 3), "Menu": ("none", 0, 1), "Paste": ("faults", 1, 1)})
        self.assertIn("1 通りは上限で止まりました", atlas["lead"])
        self.assertIn("2 通りはまだ動かしていません", atlas["lead"])
        self.assertNotIn("どの探索も", atlas["lead"])
        self.assertEqual(summary, "iPad: 118 of 120 searches, 117 closed, 2 faults")

    def test_a_whole_sweep_is_shown_as_complete(self):
        for size in (1, 2):
            atlas, _ = module.atlas("iPad", keyed(sweep(size)))
            self.assertEqual({one["state"] for row in atlas["rows"] for one in row["cells"]}, {"closed"})
            self.assertIn("すべての順番を試し終えました", atlas["lead"])
        atlas, _ = module.atlas("Mac", keyed(sweep(2, mac=True)), mac=True)
        self.assertEqual({one["state"] for row in atlas["rows"] for one in row["cells"]}, {"closed"})
        self.assertNotIn(module.GROUPS["Korean"], atlas["groups"])

    def test_one_file_for_each_surface_is_read_and_none_twice(self):
        with tempfile.TemporaryDirectory() as directory:
            paths = []
            for surface in module.SURFACES:
                paths.append(Path(directory) / f"ipad-{surface}.json")
                paths[-1].write_text(json.dumps([one for one in sweep() if one["surface"] == surface]))
            self.assertEqual(len(module.load(paths)), 120)
            with self.assertRaisesRegex(module.PageError, "earlier file"):
                module.load([*paths, paths[0]])

    def test_the_stall_is_shown_only_when_it_was_counted(self):
        rows = [{"name": "a", "all": 3, "new": 3, "old": 1}, {"name": "b", "all": 2, "new": 2, "old": 0}]
        table = module.sealed(rows)
        self.assertEqual([name for name, _ in table["columns"]], ["old", "new"])
        self.assertEqual(table["rows"][-1], {"name": "合計", "all": 5, "new": 5, "old": 1})
        rows[0].update(new_stall=2, old_stall=0)
        table = module.sealed(rows)
        self.assertEqual([name for name, _ in table["columns"]], ["old", "new", "old_stall", "new_stall"])
        self.assertNotIn("new_stall", table["rows"][-1])
        rows[1].update(new_stall=1, old_stall=0)
        self.assertEqual(module.sealed(rows)["rows"][-1]["new_stall"], 3)

    def test_the_page_says_what_was_recorded_and_fills_every_blank(self):
        facts = module.recorded(module.FACTS.read_text())
        self.assertEqual(facts, {"scenarios": 577, "runs": 3, "median": "13", "most": "79", "longest": "440"})
        with self.assertRaises(module.PageError):
            module.recorded("nothing was recorded")
        page, _ = module.page(keyed(sweep()), keyed(sweep()), keyed(sweep(mac=True)))
        text = json.dumps({name: part for name, part in page.items() if name != "presets"}, ensure_ascii=False)
        self.assertIn("延べ 577 件", text)
        self.assertIsNone(re.search(r"\{[a-z_]+\}", text))

    def test_the_page_loads_nothing_from_elsewhere(self):
        html = (PAGE / "index.html").read_text()
        names = re.findall(r'(?:src|href)="([^"#]+)"', html)
        self.assertEqual(sorted(names), ["app.js", "data.js", "data:,", "lab.js", "letters.js", "sections.js", "style.css"])
        for name in ("index.html", "style.css", "app.js", "letters.js", "sections.js"):
            self.assertIsNone(re.search(r"https?:|@import|url\(", (PAGE / name).read_text()), name)


if __name__ == "__main__":
    unittest.main()
