"""Exercise the build script of the input lab's public page."""
import importlib.util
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
    return [record(surface, sorted(groups), hardware, tight)
            for surface, groups, hardware, tight in module.searches(module.GROUPS, [size], mac)]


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

    def test_the_searches_are_those_of_the_sweep(self):
        only, named = module.rules()
        self.assertEqual(only, {"Filled": {"search", "hosts", "rename"}, "Job": {"hosts"}})
        self.assertEqual((len(named), named[0], named[-1]), (17, ("Prefix", "Compose", "Host"), ("Accent", "Compose", "Korean", "Keys")))
        keys = module.searches(module.GROUPS, [2], False)
        self.assertEqual(len(keys), len(set(keys)))
        # One language, one use of Option, a job where there is one, three windows for typing on glass, and those of three
        # and four groups.
        self.assertNotIn(("find", frozenset(["Pinyin", "Zhuyin"]), True, False), keys)
        self.assertNotIn(("find", frozenset(["Option", "Symbol"]), True, False), keys)
        self.assertIn(("find", frozenset(["Symbol", "Keys"]), True, False), keys)
        self.assertNotIn(("find", frozenset(["Job", "Keys"]), True, False), keys)
        self.assertIn(("hosts", frozenset(["Job", "Keys"]), True, False), keys)
        self.assertIn(("find", frozenset(["Soft", "Band", "Host"]), False, True), keys)
        self.assertIn(("find", frozenset(["Accent", "Compose", "Korean", "Soft"]), False, True), keys)
        self.assertNotIn(("find", frozenset(["Soft", "Band", "Host"]), True, False), module.searches(["Held", "Host"], [2], True))

    def test_only_a_closed_search_counts_as_complete(self):
        records = sweep(2)
        for one in records:
            if one["surface"] == "find" and set(one["groups"]) == {"Paste", "Menu"}:
                one["faults"] = {"lost": 2}
            if one["surface"] == "rename" and set(one["groups"]) == {"Compose", "Korean"}:
                one["closed"] = False
        # One of the three windows with the software keyboard did not run.
        gone = module.key(record("palette", ["Soft", "Band"], False, True))
        atlas, summary = module.atlas("iPad", {name: one for name, one in keyed(records).items() if name != gone})
        looks = {(row["surface"], family): one["state"] for row in atlas["rows"] for family, one in zip(atlas["families"], row["cells"])}
        self.assertEqual({where: state for where, state in looks.items() if state != "closed"}, {
            ("find", "画面と貼り付け"): "faults", ("rename", "変換"): "open", ("palette", "画面で打つ"): "open",
        })
        self.assertEqual(cell(atlas, "find", "画面と貼り付け")["faulty"], 1)
        # What a family folds is named: the faulty groups first, then the open ones, with the surface.
        names = [module.GROUPS[group] for group in ("Paste", "Menu", "Compose", "Korean", "Soft", "Band")]
        self.assertEqual([(one["name"], one["state"], [place["surface"] for place in one["places"]]) for one in atlas["open"]], [
            *((name, "faults", ["find"]) for name in names[:2]), *((name, "open", ["rename"]) for name in names[2:4]),
            *((name, "open", ["palette"]) for name in names[4:]),
        ])
        self.assertEqual(len(atlas["whole"]) + len(atlas["open"]), len(module.GROUPS))
        self.assertIn("違反は、1 通りで見つかっています", atlas["lead"])
        self.assertIn("1 通りは上限で止まりました", atlas["lead"])
        self.assertIn("1 通りはまだ動かしていません", atlas["lead"])
        self.assertNotIn("どの探索も", atlas["lead"])
        total = len(records)
        self.assertEqual(summary, f"iPad: {total - 1} of {total} searches, {total - 2} closed, 1 faulty")

    def test_only_the_whole_search_is_shown_as_complete(self):
        for mac in (False, True):
            atlas, _ = module.atlas("a", keyed(sweep(2, mac)), mac)
            self.assertEqual({one["state"] for row in atlas["rows"] for one in row["cells"]}, {"closed"})
            self.assertEqual(atlas["open"], [])
            self.assertIn("すべての順番を試し終えました", atlas["lead"])
            self.assertIn("違反は、見つかっていません", atlas["lead"])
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

    def test_both_builds_are_counted_over_the_same_scenarios(self):
        def result(build, *verdicts):
            played = [{"id": str(at), "language": language, "verdict": verdict, "problems": ["a line editor would show it right"]
                       if verdict == "fail" else []} for at, (language, verdict) in enumerate(verdicts)]
            return {"build": build, "commit": build * 9, "suite": "public", "scenarios": played}
        old = result("old", ("ja", "fail"), ("ja", "pass"), ("ko", "blocked"))
        new = result("new", ("ja", "pass"), ("ja", "pass"), ("ko", "pass"))
        counted = module.real([new, old])
        self.assertEqual(counted["rows"], [{"name": "日本語(ローマ字)", "all": 2, "old": 1, "new": 2},
                                           {"name": "韓国語", "all": 1, "old": 0, "new": 1}])
        self.assertEqual(counted["commits"], {"old": "oldoldo", "new": "newnewn"})
        self.assertEqual(module.hard_on(counted).count("今の版で 1 件"), 2)
        none = {"old": 0, "new": 0}
        self.assertEqual(module.hard_on({"looks_right": none, "not_driven": none}), "")
        new["scenarios"].pop()
        for wrong in ([old, new], [old, old], [old, result("new", ("xx", "pass"))]):
            with self.assertRaises(module.PageError):
                module.real(wrong)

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

    def test_the_session_is_twenty_minutes_and_opens_when_it_may_start(self):
        told = json.loads((PAGE / "session.json").read_text())
        self.assertEqual(module.session(told)["minutes"], 20)
        self.assertIs(module.session({**told, "state": "まだ始められません。"})["open"], False)
        self.assertIs(module.session({**told, "state": "始めてください。"})["open"], True)
        for step in told["steps"]:
            self.assertEqual(step.keys(), {"minutes", "title", "do", "expect"})

    def test_a_visitor_sees_few_orders_and_what_is_under_way_first(self):
        presets = json.loads((PAGE / "presets.json").read_text())
        self.assertEqual(sum(preset.get("first", False) for preset in presets), 4)
        self.assertEqual(len({preset["name"] for preset in presets}), len(presets))
        progress = json.loads((PAGE / "status.json").read_text())["progress"]
        self.assertLessEqual(sum(step["state"] != "done" for step in progress), 5)

    def test_the_page_loads_nothing_from_elsewhere(self):
        html = (PAGE / "index.html").read_text()
        names = re.findall(r'(?:src|href)="([^"#]+)"', html)
        self.assertEqual(sorted(names), ["app.js", "data.js", "data:,", "lab.js", "letters.js", "sections.js", "session.js", "style.css"])
        for name in ("index.html", "style.css", "app.js", "letters.js", "sections.js", "session.js"):
            self.assertIsNone(re.search(r"https?:|@import|url\(", (PAGE / name).read_text()), name)


if __name__ == "__main__":
    unittest.main()
