"""The inventory and the state of every written device check."""
import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "device_check"))
import inventory  # noqa: E402
import scopes  # noqa: E402
import status  # noqa: E402

DOCUMENT = "# Checks\n\nBackground.\n\n1. Type `abc`. Exactly one\n   line appears.\n2. Press Escape.\n"


def item(name, step, quote, **more):
    return {"id": name, "step_id": step, "quote": quote, "action": "a", "expected": "e", "ja": "j",
            "kind": "observe", "conditions": [], "topics": [], "platforms": ["ipad"], **more}


def part():
    return {"chunk": "d", "file": "d.md", "start": 1, "end": 7,
            "steps": [{"step_id": "d/1", "section": "Checks", "line_start": 5, "line_end": 6},
                      {"step_id": "d/2", "section": "Checks", "line_start": 7, "line_end": 7}],
            "items": [item("d/1.1", "d/1", "Exactly one line appears"), item("d/2.1", "d/2", "Press Escape")],
            "skipped": [{"line_start": 3, "line_end": 3, "reason": "background"}]}


class Inventory(unittest.TestCase):
    def check(self, document=DOCUMENT, change=lambda part: None):
        with tempfile.TemporaryDirectory() as folder:
            (Path(folder) / "d.md").write_text(document, encoding="utf-8")
            one = part()
            change(one)
            return inventory.problems(one, Path(folder))

    def test_a_quote_may_cross_a_line_break(self):
        self.assertEqual(self.check(), [])

    def test_a_changed_sentence_is_noticed(self):
        found = self.check(DOCUMENT.replace("Exactly one", "At least one"))
        self.assertEqual(len(found), 1)
        self.assertIn("d/1.1: the document no longer says", found[0])

    def test_a_new_line_that_no_step_covers_is_noticed(self):
        found = self.check(DOCUMENT.replace("Background.\n", "Also press Tab.\nBackground.\n").replace("2. Press Escape.\n", "2. Press Escape."),
                           lambda one: one.update(end=8))
        self.assertTrue(any("belongs to no step" in problem for problem in found), found)

    def test_a_step_without_an_item_is_noticed(self):
        found = self.check(change=lambda one: one["items"].pop())
        self.assertEqual(found, ["step d/2 has no item"])

    def test_the_shipped_inventory_matches_the_documents(self):
        parts = inventory.load()
        self.assertEqual([problem for one in parts for problem in inventory.problems(one)], [])
        self.assertGreater(len(inventory.items(parts)), 2000)


AGREED = {"agree": True, "note": "n"}
PROOF = {"item": "a", "route": "machine_now", "evidence": [{"name": "t", "shows": "s"}],
         "break": "b", "review": AGREED, "break_result": {"killed": True}}


class State(unittest.TestCase):
    def now(self, record, gestures=(), result=None, more=None, on=("ipad",), about=("ipad",)):
        proofs = {"a": record, **(more or {})}
        results = {"a": {platform: result for platform in on}} if result else {}
        return status.state("a", proofs, {"a": list(gestures)} if gestures else {}, results, about)[0]

    def test_a_machine_proof_needs_evidence_a_break_and_a_reviewer(self):
        self.assertEqual(self.now(PROOF), "proven")
        for missing in ({"evidence": []}, {"review": {"agree": False}}, {"break_result": {"killed": False}}, {"break_result": {}}):
            self.assertEqual(self.now({**PROOF, **missing}), "to_prove", missing)

    def test_a_hand_waits_for_the_session_and_is_open_without_a_gesture(self):
        self.assertEqual(self.now({"item": "a", "route": "hand"}, ["g"]), "session")
        self.assertEqual(self.now({"item": "a", "route": "device_auto"}, ["g"]), "automatic")
        self.assertEqual(self.now({"item": "a", "route": "hand"}), "planned")
        self.assertEqual(status.state("a", {}, {}, {})[0], "open")
        self.assertEqual(self.now({"item": "a", "route": "real_host"}), "host")

    def test_a_failure_on_the_device_outranks_a_machine_proof(self):
        self.assertEqual(self.now(PROOF, ["g"], {"status": "fail"}), "failed")
        self.assertEqual(self.now({"item": "a", "route": "hand"}, ["g"], {"status": "pass"}), "passed")
        self.assertEqual(self.now({"item": "a", "route": "hand"}, ["g"], {"status": "not_possible"}), "session")

    def test_a_mac_says_nothing_about_an_ipad(self):
        hand, passed = {"item": "a", "route": "hand"}, {"status": "pass"}
        self.assertEqual(self.now(hand, ["g"], passed, on=["mac"]), "session")
        self.assertEqual(self.now(hand, ["g"], passed, on=["mac"], about=["mac"]), "passed")
        self.assertEqual(self.now(hand, ["g"], passed, on=["ipad"], about=["ipad", "mac"]), "session")
        self.assertEqual(self.now(hand, ["g"], passed, on=["ipad", "mac"], about=["ipad", "mac"]), "passed")
        self.assertEqual(self.now(hand, ["g"], {"status": "fail"}, on=["mac"], about=["ipad", "mac"]), "failed")

    def test_same_as_takes_the_state_of_its_target_and_never_runs_in_a_circle(self):
        same = {"item": "a", "route": "same_as", "same_as": "b"}
        self.assertEqual(self.now(same, more={"b": {**PROOF, "item": "b"}}), "proven")
        with self.assertRaises(status.StatusError):
            self.now(same, more={"b": {"item": "b", "route": "same_as", "same_as": "a"}})

    def test_results_from_a_simulator_or_a_browser_count_for_nothing(self):
        with tempfile.TemporaryDirectory() as folder:
            for number, environment in enumerate(("simulator", "host_test", "browser", "device")):
                (Path(folder) / f"{number}.json").write_text(json.dumps({"build": {"environment": environment}}), encoding="utf-8")
            self.assertEqual([one["build"]["environment"] for one in status.sessions(Path(folder))], ["device"])


    def test_a_session_that_skips_an_item_takes_no_result_back(self):
        def session(date, **items):
            return {"build": {"environment": "device"}, "date": date,
                    "items": [{"item": name, "status": now} for name, now in items.items()]}
        found = status.latest([session("1", a="pass", b="fail", c="not_possible", d="pass"),
                               session("2", a="not_possible", b="not_observed", c="not_observed", d="fail")])
        shown = {name: (one["ipad"]["status"], one["ipad"]["date"]) for name, one in found.items()}
        self.assertEqual(shown, {"a": ("pass", "1"), "b": ("fail", "1"), "c": ("not_observed", "2"), "d": ("fail", "2")})

    def test_an_item_of_two_sessions_has_passed_only_with_both(self):
        def session(date, catalog, now, environment="device"):
            return {"build": {"environment": environment}, "date": date, "catalog": catalog,
                    "items": [{"item": "a", "status": now}]}
        parts = {("a", "ipad"): ["hour", "visit"], ("a", "mac"): ["mac"]}
        hour, visit = session("1", "hour", "pass"), session("2", "visit", "pass")
        rows = ((("hour",), [hour], "not_observed"), (("both",), [hour, visit], "pass"), (("turned",), [visit, hour], "pass"),
                (("a part failed",), [hour, session("2", "visit", "fail")], "fail"),
                (("and passed again",), [hour, session("2", "visit", "fail"), session("3", "visit", "pass")], "pass"),
                (("the other part failed since",), [hour, visit, session("3", "hour", "fail")], "fail"),
                (("skipped",), [hour, session("2", "visit", "not_possible")], "not_observed"))
        for what, found, wanted in rows:
            self.assertEqual(status.latest(found, parts)["a"]["ipad"]["status"], wanted, what)
        # Each platform has its own sessions.
        both = status.latest([hour, visit, session("3", "mac", "fail", "mac")], parts)["a"]
        self.assertEqual({platform: one["status"] for platform, one in both.items()}, {"ipad": "pass", "mac": "fail"})
        self.assertIn("visit", status.latest([hour], parts)["a"]["ipad"]["why"])


class Joined(unittest.TestCase):
    def test_an_item_of_others_passes_with_all_of_them(self):
        def joined(**states):
            merged = [{"id": "sum", "state": "planned", "why": "", "result": None}, {"id": "more", "state": "planned", "why": "", "result": None}]
            merged += [{"id": f"x/{name}", "state": state, "why": "", "result": {"date": name} if state in ("passed", "failed") else None}
                       for name, state in states.items()]
            found = status.join_others(merged, {"more": ["sum", "x/a"], "sum": ["x/"]})
            return [(item["state"], item["result"] and item["result"]["date"]) for item in found[:2]]
        self.assertEqual(joined(a="passed", b="passed", c="proven", d="retired"), [("passed", "b"), ("passed", "b")])
        self.assertEqual(joined(a="passed", b="failed"), [("failed", "b"), ("failed", "b")])
        self.assertEqual(joined(a="passed", b="session"), [("planned", None), ("planned", None)])
        self.assertEqual(joined(a="to_prove", b="passed"), [("planned", None), ("planned", None)])
        with self.assertRaises(status.StatusError):
            status.join_others([{"id": "sum", "state": "planned"}], {"sum": ["nothing/"]})

    def test_the_items_of_the_inventory_are_about_something(self):
        known = inventory.items(inventory.load())
        for name, of in scopes.JOINED.items():
            self.assertIn(name, known)
            for one in of:
                self.assertTrue(any(status.named(one, other) for other in known), f"{name}: {one}")


class SessionCatalog(unittest.TestCase):
    def folder(self, index, **stages):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        sessions = index if index and isinstance(index[0], dict) else [{"id": "hour", "for": "ipad", "stages": index}]
        (Path(folder.name) / "index.json").write_text(json.dumps({"sessions": sessions}), encoding="utf-8")
        for name, gestures in stages.items():
            (Path(folder.name) / f"{name}.json").write_text(json.dumps({"stage": {"id": name}, "gestures": gestures}), encoding="utf-8")
        return Path(folder.name)

    @staticmethod
    def gesture(name, *items, checks=({"check": "receives", "stream": "x"},)):
        return {"id": name, "claims": [{"items": list(items), "checks": list(checks)}]}

    def test_the_stages_come_in_the_order_of_the_index(self):
        folder = self.folder(["z", "a"], a=[self.gesture("a.1", "i", "j")], z=[self.gesture("z.1", "i")])
        self.assertEqual([gesture["id"] for gesture in status.gestures_of(folder)], ["z.1", "a.1"])
        self.assertEqual(status.asked(folder, mac=()), {"i": ["z.1", "a.1"], "j": ["a.1"]})

    def test_a_session_has_the_claims_of_its_device(self):
        def claim(item, *devices):
            return {"items": [item], "checks": [{"check": "receives", "stream": "x"}], **({"for": list(devices)} if devices else {})}
        gestures = [{"id": "a.1", "claims": [claim("i"), claim("m", "mac"), claim("b", "ipad", "mac")]}, {"id": "a.2", "claims": [claim("j")]}]
        folder = self.folder([{"id": "hour", "for": "ipad", "stages": ["a"]}, {"id": "visit", "for": "ipad", "stages": ["b"]},
                              {"id": "mac", "for": "mac", "stages": ["a"]}], a=gestures, b=[self.gesture("b.1", "i")])
        self.assertEqual(status.asked(folder, mac=()), {"i": ["a.1", "b.1"], "b": ["a.1"], "j": ["a.2"], "m": ["a.1"]})
        self.assertEqual(status.parts_of(folder), {("i", "ipad"): ["hour", "visit"], ("b", "ipad"): ["hour"], ("j", "ipad"): ["hour"],
                                                   ("b", "mac"): ["mac"], ("m", "mac"): ["mac"]})
        self.assertEqual([one["id"] for one in status.sessions_of(folder)["mac"][1]], ["a.1"])

    def test_a_stage_without_a_file_and_a_file_without_a_stage_are_refused(self):
        for index in (["a", "b"], ["a", "a"], []):
            with self.assertRaises(status.StatusError, msg=index):
                status.asked(self.folder(index, a=[]))

    def test_the_shipped_catalog_is_about_the_inventory(self):
        found = status.asked()
        self.assertGreater(len(found), 50)
        self.assertEqual(sorted(set(found) - set(inventory.items(inventory.load()))), [])

    def test_only_a_record_is_settled_by_writing_a_value_down(self):
        noted = {"check": "noted", "name": "n", "what": "received"}
        known = {"r": {"kind": "record"}, "o": {"kind": "observe"}}
        inside = {"check": "during", "checks": [noted]}
        status.only_records([self.gesture("g", "r", checks=[noted]), self.gesture("h", "o")], known)
        status.only_records([self.gesture("g", "o", checks=[noted, {"check": "receives"}])], known)
        for check in (noted, inside):
            with self.assertRaises(status.StatusError):
                status.only_records([self.gesture("g", "r", "o", checks=[check])], known)

    def test_a_recorded_value_is_shown_as_one(self):
        notes = [{"name": "first key", "value": "none"}, {"name": "status", "value": {"times": 2}}]
        self.assertEqual(status.recorded({"notes": notes}), 'recorded: first key: none, status: {"times": 2}')
        self.assertEqual(status.recorded({"status": "pass"}), "")
        self.assertEqual(status.recorded(None), "")


class Evidence(unittest.TestCase):
    BREAK = {"id": "k", "file": "f", "old": "o", "new": "n", "tests": ["t"], "items": ["a"]}
    RECORD = {"item": "a", "evidence": [{"name": "t", "shows": "s"}], "breaks": ["k"],
              "review": AGREED, "break_result": {"killed": True}}

    def joined(self, record=None, broken=None, route="machine_new"):
        with tempfile.TemporaryDirectory() as folder:
            (Path(folder) / "breaks").mkdir()
            (Path(folder) / "breaks" / "m.json").write_text(json.dumps([{**self.BREAK, **(broken or {})}]), encoding="utf-8")
            (Path(folder) / "m.json").write_text(json.dumps({"records": [{**self.RECORD, **(record or {})}]}), encoding="utf-8")
            found = status.evidence(Path(folder), Path(folder) / "breaks")
        return status.state("a", status.join({"a": {"item": "a", "route": route}}, found), {}, {})[0]

    def test_reviewed_evidence_with_its_break_proves_an_item(self):
        self.assertEqual(self.joined(), "proven")

    def test_without_the_review_or_the_failed_break_it_is_still_to_prove(self):
        for missing in ({"review": {}}, {"review": {"agree": False}}, {"break_result": {}}, {"break_result": {"killed": False}}):
            self.assertEqual(self.joined(missing), "to_prove", missing)

    def test_a_break_about_something_else_is_refused(self):
        for record, broken in (({"breaks": []}, {}), ({"breaks": ["x"]}, {}), ({}, {"items": ["b"]}), ({}, {"tests": ["u"]})):
            with self.assertRaises(status.StatusError, msg=(record, broken)):
                self.joined(record, broken)

    def test_no_machine_evidence_for_what_needs_a_hand(self):
        for route in ("hand", "eye", "device_auto", "real_host", "decision"):
            with self.assertRaises(status.StatusError, msg=route):
                self.joined(route=route)


class Page(unittest.TestCase):
    def test_names_are_replaced(self):
        text = "cd /Users/someone/ManagedProjects/x/tools/just; ssh me@box.home.local; 100.1.2.3; me@100.1.2.3; 127.0.0.1; チームAL9567565Uを、ホストpro-devへ、端末01234567-89AB-CDEF-0123-456789ABCDEFの"
        shown = status.redact(text)
        self.assertIsNone(status.FORBIDDEN.search(shown), shown)
        self.assertIn("127.0.0.1", shown)

    def test_a_name_that_slips_through_stops_the_page(self):
        row = {"id": "a", "step": "s", "state": "open", "ja": "j", "quote": "q", "file": "f", "line": 1,
               "section": "owner@shin1ohno", "topics": [], "gestures": [], "same_as": None, "decide": "",
               "broken_by": "", "evidence": [], "why": "", "result": None}
        self.assertNotIn("shin1ohno", status.page([row]))
        original, status.redact = status.redact, lambda text: text
        try:
            with self.assertRaises(status.StatusError):
                status.page([row])
        finally:
            status.redact = original


if __name__ == "__main__":
    unittest.main()
