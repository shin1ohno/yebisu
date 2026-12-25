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


def cell(atlas, surface, family):
    row = next(row for row in atlas["rows"] if row["surface"] == surface)
    return row["cells"][atlas["families"].index(family)]


class InputPageTests(unittest.TestCase):
    def test_every_kind_group_and_surface_of_the_lab_has_a_name(self):
        known = module.of_the_lab()
        self.assertEqual(module.unnamed(known), [])
        self.assertEqual(module.SURFACES.keys() - set(known["surface"]), set())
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
        records = sweep(2)
        for one in records:
            if one["surface"] == "find" and one["groups"] == ["Paste", "Menu"]:
                one["faults"] = {"lost": 2}
            if one["surface"] == "rename" and one["groups"] == ["Compose", "Korean"]:
                one["closed"] = False
        # One of the three windows with the software keyboard did not run.
        gone = module.key(record("hosts", ["Soft", "Band"], False, True))
        atlas, summary = module.atlas("iPad", {name: one for name, one in keyed(records).items() if name != gone})
        looks = {(row["surface"], family): one["state"] for row in atlas["rows"] for family, one in zip(atlas["families"], row["cells"])}
        self.assertEqual({where: state for where, state in looks.items() if state != "closed"}, {
            ("find", "画面と貼り付け"): "faults", ("rename", "変換"): "open", ("hosts", "画面で打つ"): "open",
        })
        self.assertEqual(cell(atlas, "find", "画面と貼り付け")["faults"], 2)
        # What a family folds is named: the faulty groups first, then the open ones, with the surface.
        self.assertEqual([(one["name"], one["state"], [place["surface"] for place in one["places"]]) for one in atlas["open"]], [
            ("貼り付け", "faults", ["find"]), ("メニュー", "faults", ["find"]),
            ("日本語・中国語", "open", ["rename"]), ("韓国語", "open", ["rename"]),
            ("画面のキーボード", "open", ["hosts"]), ("補助キー列", "open", ["hosts"]),
        ])
        self.assertEqual(len(atlas["whole"]) + len(atlas["open"]), len(module.GROUPS))
        self.assertIn("1 通りは上限で止まりました", atlas["lead"])
        self.assertIn("1 通りはまだ動かしていません", atlas["lead"])
        self.assertNotIn("どの探索も", atlas["lead"])
        total = len(records)
        self.assertEqual(summary, f"iPad: {total - 1} of {total} searches, {total - 2} closed, 2 faults")

    def test_only_the_whole_search_is_shown_as_complete(self):
        for mac in (False, True):
            atlas, _ = module.atlas("a", keyed(sweep(2, mac)), mac)
            self.assertEqual({one["state"] for row in atlas["rows"] for one in row["cells"]}, {"closed"})
            self.assertEqual(atlas["open"], [])
            self.assertIn("すべての順番を試し終えました", atlas["lead"])
        self.assertNotIn("画面で打つ", atlas["families"])
        self.assertIn(module.GROUPS["Korean"], atlas["whole"])
        # One group at a time closes too, and is only a part.
        atlas, _ = module.atlas("a", keyed(sweep(1)))
        self.assertIn("この地図はまだ全体の一部です", atlas["lead"])
        self.assertNotIn("どの探索も", atlas["lead"])

    def test_one_file_for_each_surface_is_read_and_none_twice(self):
        with tempfile.TemporaryDirectory() as directory:
            paths = []
            for surface in module.SURFACES:
                paths.append(Path(directory) / f"ipad-{surface}.json")
                paths[-1].write_text(json.dumps([one for one in sweep() if one["surface"] == surface]))
            self.assertEqual(len(module.load(paths)), len(sweep()))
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

    def test_the_numbers_come_from_the_documents(self):
        text = ("| R1 | x | run, 10 scenarios |\n| R2 | x | run, 7 scenarios |\n median 1 ms, 95% under 2 ms, longest 3 ms.\n"
                "Of 5 neighbouring pairs 4 came in the same run loop turn, x\n"
                "accent and key both arrive and the next letter is plain, 6 of 6. |\n")
        self.assertEqual(module.recorded(text), {
            "scenarios": 17, "runs": 2, "median": "1", "most": "2", "longest": "3", "pairs": "5", "together": "4", "accents": "6"})
        self.assertEqual(module.compared("| a | 3 of 3 | 9 |\n| b | 1999 of 2000 | 9 |"), {"agreed": "2,002", "compared": "2,003"})
        # Not all of them right any more: the page may not say so.
        for broken in ("nothing", text.replace("6 of 6", "5 of 6"), text.replace("median", "about")):
            with self.assertRaises(module.PageError):
                module.recorded(broken)

    def test_the_page_says_what_was_recorded_and_fills_every_blank(self):
        page, _ = module.page(keyed(sweep()), keyed(sweep()), keyed(sweep(mac=True)))
        text = json.dumps({name: part for name, part in page.items() if name != "presets"}, ensure_ascii=False)
        self.assertIn(f"延べ {module.recorded(module.FACTS.read_text())['scenarios']} 件", page["timing"]["about"])
        self.assertIn(json.loads((PAGE / "sealed.json").read_text())["commit"], page["sealed"]["lead"])
        self.assertIsNone(re.search(r"\{[a-z_]+\}", text))

    def test_the_page_loads_nothing_from_elsewhere(self):
        html = (PAGE / "index.html").read_text()
        names = re.findall(r'(?:src|href)="([^"#]+)"', html)
        self.assertEqual(sorted(names), ["app.js", "data.js", "data:,", "lab.js", "letters.js", "sections.js", "style.css"])
        for name in ("index.html", "style.css", "app.js", "letters.js", "sections.js"):
            self.assertIsNone(re.search(r"https?:|@import|url\(", (PAGE / name).read_text()), name)


if __name__ == "__main__":
    unittest.main()
