"""What only the Mac knows of a session, and what the record items are about."""
import copy
import json
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "device_check"))
import ingest  # noqa: E402
import inventory  # noqa: E402
import mac_checks  # noqa: E402
import scopes  # noqa: E402
import status  # noqa: E402

SHA = "a" * 40
RESULTS = {"build": {"environment": "device", "commit": SHA, "model": "iPad16,6", "os": "26.1"},
           "session": "20270102T003000Z", "catalog": "c", "finished": True, "claims": [],
           "items": [{"item": "x/1", "status": "pass", "gestures": ["g"], "earlier_failures": 0},
                     {"item": "dc-p0p1/p1.2", "status": "pass", "gestures": ["g"], "earlier_failures": 0}]}
EVENTS = [{"k": "launch", "pid": 7}, {"k": "auto", "name": "key_group", "ok": True, "detail": "own"},
          {"k": "auto", "name": "old_key", "ok": True, "detail": "SHA256:old"}]
MAC = {
    "install": {"commit": SHA, "main": SHA, "launched_pid": 7, "log_pids": [3, 7], "recipe": True, "signed": True,
                "provisioned": "xcode", "wanted": True, "installed": True, "state": "running", "log_path": True, "exit": 0,
                "product": {"type": "iPad16,6", "name": "iPad Pro 13-inch (M4)"},
                "apps": {"before": {"yebisu": False, "old": True}, "after": {"yebisu": True, "old": True}},
                "entitlements": {"compared": True, "own_groups": "one", "identities_differ": True, "shared_groups": 0,
                                 "same_but_identity": True}},
    "apps_now": {"yebisu": True, "old": True},
    "old_key": "SHA256:old",
}


def settled(change=lambda results, events, mac: None):
    results, events, mac = copy.deepcopy(RESULTS), copy.deepcopy(EVENTS), copy.deepcopy(MAC)
    change(results, events, mac)
    return {one["item"]: one for one in mac_checks.settle(results, events, mac)}


class MacChecks(unittest.TestCase):
    def test_a_right_install_settles_every_item(self):
        found = settled()
        self.assertEqual({name: one["status"] for name, one in found.items()},
                         {name: "pass" for name in mac_checks.ITEMS})
        self.assertEqual(found["scroll/row-1.1"]["notes"][0]["value"], "iPad Pro 13-inch (M4) (iPad16,6)")

    def test_each_fault_fails_its_item(self):
        """One wrong fact at a time. Every item has a fault that fails it, and no
        fault of the Mac's leaves a pass where the item is about it."""
        faults = {
            "dc-157/1.3": lambda r, e, m: m["install"].update(exit=1),
            "dc-log-p8/log-2.6": lambda r, e, m: m["install"].update(state="exited"),
            "dc-log-p8/log-2.7": lambda r, e, m: m["install"].update(log_pids=[3]),
            "dc-p0p1/p0-box6.2": lambda r, e, m: m["install"]["apps"]["after"].update(old=False),
            "dc-p0p1/p0-box7.1": lambda r, e, m: m["install"]["entitlements"].update(same_but_identity=False),
            "dc-p0p1/p0-box7.2": lambda r, e, m: m["install"]["entitlements"].update(shared_groups=1),
            "dc-p0p1/p0-setup.1": lambda r, e, m: m["install"].update(signed=False),
            "dc-p0p1/p0-setup.10": lambda r, e, m: m["install"]["apps"]["after"].update(old=False),
            "dc-p0p1/p0-setup.13": lambda r, e, m: m["install"].update(provisioned="failed"),
            "dc-p0p1/p0-setup.2": lambda r, e, m: m["install"].update(wanted=False),
            "dc-p0p1/p0-setup.7": lambda r, e, m: m["install"].update(signed=False),
            "dc-p0p1/p0-setup.9": lambda r, e, m: m["install"].update(launched_pid=8),
            "dc-p0p1/p1.4": lambda r, e, m: m["install"].update(recipe=False),
            "dc-p11-154/P11-1.3": lambda r, e, m: m["install"].update(commit="b" * 40),
            "dc-p2/2.2": lambda r, e, m: m.update(old_key="SHA256:other"),
            "dc-p2/2.4": lambda r, e, m: m["apps_now"].update(old=False),
            "dc-p2/8.2": lambda r, e, m: m["install"]["entitlements"].update(identities_differ=False),
            "dc-p2/8.4": lambda r, e, m: m["install"]["entitlements"].update(own_groups="others"),
            "scroll/row-1.1": lambda r, e, m: m["install"]["product"].update(type="iPad14,1"),
        }
        self.assertEqual(set(faults), set(mac_checks.ITEMS))
        for item, fault in faults.items():
            found = settled(fault)[item]
            self.assertEqual(found["status"], "fail", item)
            self.assertTrue(found["why"], item)

    def test_what_nobody_saw_is_no_pass(self):
        nothing = settled(lambda r, e, m: m.clear())
        self.assertEqual({one["status"] for one in nothing.values()}, {"not_observed"})
        for item, change in {
            "dc-157/1.3": lambda r, e, m: m["install"].update(main="b" * 40),
            "dc-p0p1/p0-setup.10": lambda r, e, m: m["install"]["apps"]["before"].update(old=False),
            "dc-p0p1/p0-setup.13": lambda r, e, m: m["install"].update(provisioned="existing"),
            "dc-p0p1/p0-box6.2": lambda r, e, m: m["install"]["apps"]["after"].update(old=None),
            "dc-p0p1/p0-box7.1": lambda r, e, m: m["install"]["entitlements"].update(compared=False),
            "dc-p0p1/p0-box7.2": lambda r, e, m: e.pop(1),
            "dc-p2/2.2": lambda r, e, m: e.pop(2),
            "dc-p2/2.4": lambda r, e, m: m.update(apps_now=None),
            "dc-p2/8.4": lambda r, e, m: e.pop(1),
            "scroll/row-1.1": lambda r, e, m: m["install"].update(product={}),
        }.items():
            self.assertEqual(settled(change)[item]["status"], "not_observed", item)

    def test_only_the_owner_says_who_unlocked_the_keychain(self):
        """A build is signed after a scripted unlock too."""
        for answer, status_of in (("fail", "fail"), ("not_observed", "not_observed"), (None, "not_observed")):
            def change(results, events, mac, answer=answer):
                results["items"][1:] = [{**results["items"][1], "status": answer}] if answer else []
            self.assertEqual(settled(change)["dc-p0p1/p0-setup.1"]["status"], status_of, answer)

    def test_a_cut_log_fails_nothing(self):
        """Another guarded command wrote in between: a line that is missing says nothing."""
        cut = {"exit": None, "recipe": False, "signed": False, "installed": False, "state": "", "log_path": False,
               "provisioned": None, "wanted": False}
        found = settled(lambda r, e, m: m["install"].update(cut))
        self.assertEqual([name for name, one in found.items() if one["status"] == "fail"], [])
        self.assertEqual(found["dc-p0p1/p1.4"]["status"], "not_observed")

    def test_a_dirty_build_is_no_exact_head(self):
        found = settled(lambda r, e, m: (r["build"].update(commit=SHA + "-dirty"), m["install"].update(commit=SHA + "-dirty")))
        self.assertEqual(found["dc-p11-154/P11-1.3"]["status"], "fail")

    def test_the_results_take_the_items_of_the_mac_in(self):
        joined = ingest.with_the_mac(RESULTS, EVENTS, MAC)
        kept = ingest.check(joined, {"x/1": {}, "dc-p0p1/p1.2": {}, **mac_checks.ITEMS}, lambda commit: True)
        self.assertEqual(len(kept["items"]), 2 + len(mac_checks.ITEMS))
        twice = {**RESULTS, "items": [{**RESULTS["items"][0], "item": "dc-p2/8.2"}]}
        with self.assertRaises(ingest.IngestError):
            ingest.with_the_mac(twice, EVENTS, MAC)

    def test_no_gesture_of_the_app_asks_for_them(self):
        asked = status.asked(mac=())
        self.assertEqual(sorted(set(asked) & set(mac_checks.ITEMS)), [])
        known = inventory.items(inventory.load())
        self.assertEqual(sorted(set(mac_checks.ITEMS) - set(known)), [])


def run(**more):
    return {"register": False, "exit": 0, "failed_at": None, "signed": True, "moved": 1, "not_moved": 0,
            "still_there": False, "not_allowed": False, "installed": True, **more}


REGISTERED = run(register=True, signed=False, moved=0, installed=False, lists_this_mac=True)
REFUSED = run(exit=3, failed_at="install", moved=0, not_moved=1, installed=False)
ANSWERS = {"asked_first": True, "asked_again": False, "authenticated": True, "did_more": False}


def on_the_mac(runs=(REGISTERED, run(), REFUSED, run()), trash=2, **answers):
    facts = {"runs": list(runs), "trash": trash, "answers": {**ANSWERS, **answers}}
    return {one["item"]: one for one in mac_checks.settle_mac(facts)}


class OwnersMac(unittest.TestCase):
    """`just mac` and what the owner saw while it ran."""

    def test_right_runs_settle_every_item(self):
        found = on_the_mac()
        self.assertEqual({name: one["status"] for name, one in found.items()}, {name: "pass" for name in mac_checks.OWNERS_MAC})

    def test_each_fault_fails_its_item(self):
        unregistered = {**REGISTERED, "exit": 3, "lists_this_mac": None}
        faults = {
            "mac/owner-1.1": {"runs": [run(exit=1, failed_at="build", signed=False)]},
            "mac/owner-2.1": {"runs": [unregistered]},
            "mac/owner-2.2": {"runs": [{**REGISTERED, "lists_this_mac": False}]},
            "mac/owner-3.1": {"runs": [run(), run(exit=4, failed_at="launch")]},
            "mac/owner-4.1": {"runs": [run(), run(exit=3, still_there=True, moved=0, installed=False)]},
            "mac/owner-4.13": {"runs": [REFUSED, run(moved=0)]},
            "mac/owner-4.2": {"asked_first": False},
            "mac/owner-4.20": {"runs": [REFUSED, run(exit=1, failed_at="install", installed=False)]},
            "mac/owner-4.3": {"runs": [{**REFUSED, "not_allowed": True}]},
            "mac/owner-4.4": {"asked_again": True},
            "mac/owner-4.5": {"authenticated": False},
            "mac/owner-4.6": {"did_more": True},
        }
        self.assertEqual(set(faults), set(mac_checks.OWNERS_MAC))
        for item, fault in faults.items():
            found = on_the_mac(**fault)[item]
            self.assertEqual(found["status"], "fail", item)
            self.assertTrue(found["why"], item)

    def test_what_did_not_happen_is_no_pass(self):
        nothing = on_the_mac(runs=[], trash=None)
        self.assertEqual({one["status"] for one in nothing.values()}, {"not_observed"})
        for item, change in {
            "mac/owner-2.1": {"runs": [{**REGISTERED, "lists_this_mac": None}]},
            "mac/owner-3.1": {"runs": [run(exit=None)]},
            "mac/owner-4.1": {"trash": 0},
            "mac/owner-4.13": {"runs": [REFUSED, REFUSED]},
            "mac/owner-4.2": {"asked_first": None},
            "mac/owner-4.3": {"runs": [REFUSED]},
            "mac/owner-4.4": {"runs": [run()]},  # There was no second time.
            "mac/owner-4.5": {"runs": [run(moved=0)]},
            "mac/owner-4.6": {"runs": [run(exit=4, failed_at="launch", installed=False)]},
        }.items():
            self.assertEqual(on_the_mac(**change)[item]["status"], "not_observed", item)

    def test_macos_cannot_ask_again_what_it_never_asked(self):
        for first in (False, None):
            self.assertEqual(on_the_mac(asked_first=first)["mac/owner-4.4"]["status"], "not_observed", first)

    def test_the_results_of_the_mac_are_taken_in(self):
        build = {"environment": "mac", "commit": SHA, "model": "Macmini9,1", "os": "26.1"}
        results = {**RESULTS, "build": build, "items": []}
        facts = {"runs": [run()], "trash": 1, "answers": ANSWERS}
        joined = ingest.with_the_mac(results, [], facts)
        kept = ingest.check(joined, mac_checks.OWNERS_MAC, lambda commit: True)
        self.assertEqual(len(kept["items"]), len(mac_checks.OWNERS_MAC))
        # The app's own session on a Mac says nothing of these runs.
        self.assertEqual(ingest.with_the_mac(results, [], {})["items"], [])
        for name in ("Owner's Mac mini", "Macmini", "iPhone17,1"):
            with self.assertRaises(ingest.IngestError):
                ingest.check({**joined, "build": {**build, "model": name}}, mac_checks.OWNERS_MAC, lambda commit: True)

    def test_they_are_items_of_the_mac(self):
        known = inventory.items(inventory.load())
        for item in mac_checks.OWNERS_MAC:
            self.assertEqual(known[item]["platforms"], ["mac"], item)
            self.assertEqual(status.asked()[item], [mac_checks.GESTURE], item)


class Scopes(unittest.TestCase):
    def test_the_list_in_the_app_is_up_to_date(self):
        self.assertEqual(scopes.SCOPES.read_text(encoding="utf-8"), scopes.text())

    def test_every_record_about_results_is_asked_for(self):
        asked = status.asked(mac=())
        self.assertEqual([name for name in scopes.ABOUT if name not in asked], [])

    def test_an_item_stands_for_the_one_it_points_at(self):
        known = {name: {"platforms": platforms} for name, platforms in
                 {"d/1": ["ipad"], "d/2": ["ipad"], "d/3": ["ipad", "mac"], "d/4": ["ipad"], "d/5": ["ipad"], "e/1": ["ipad"],
                  "d/r": ["ipad"]}.items()}
        proofs = {"d/1": {"route": "hand"}, "d/2": {"route": "same_as", "same_as": "e/1"}, "e/1": {"route": "eye"},
                  "d/3": {"route": "real_host"}, "d/4": {"route": "machine_now"}, "d/5": {"route": "device_auto"},
                  "d/r": {"route": "device_auto"}}
        about = scopes.ABOUT
        try:
            scopes.ABOUT = {"d/r": (["d/"], None)}
            self.assertEqual(scopes.scope("d/r", known, proofs, mac={"d/5"}), {"ipad": ["d/1", "e/1", "d/3"], "mac": ["d/3"]})
        finally:
            scopes.ABOUT = about

    def test_a_record_waits_for_what_the_mac_settles(self):
        rows = [{"id": "d/r", "state": "passed", "why": ""}, {"id": "d/1", "state": "passed", "why": ""},
                {"id": "d/2", "state": "automatic", "why": ""}, {"id": "e/1", "state": "planned", "why": ""}]
        waits = status.complete(copy.deepcopy(rows), {"d/r": ["d/"]})[0]
        self.assertEqual((waits["state"], waits["why"]), ("automatic", "no result yet for d/2"))
        rows[2]["state"] = "proven"
        self.assertEqual(status.complete(rows, {"d/r": ["d/"]})[0]["state"], "passed")

    def test_what_holds_for_each_step_waits_for_every_step(self):
        """One gesture of a section was done: that says nothing of the others."""
        def gesture(item, *names):
            return {"id": "g", "claims": [{"items": [item], "checks": [{"check": "auto", "name": name} for name in names]}]}
        known = dict.fromkeys(["d/1.1", "d/1.2", "d/2.1", "d/r", "d/s", "d/t"])
        about = status.sections([gesture("d/r", "keyboard:d/1."), gesture("d/s", "delays:h1/p1=10", "build"),
                                 gesture("d/t", "key_same", "date:d/1.,d/2.1")], known)
        self.assertEqual(about, {"d/r": ["d/1."], "d/t": ["d/1.", "d/2.1"]})
        rows = [{"id": name, "state": "passed", "why": ""} for name in known]
        rows[1]["state"] = "planned"
        states = {row["id"]: row["state"] for row in status.complete(rows, about)}
        self.assertEqual((states["d/r"], states["d/s"], states["d/t"]), ("automatic", "passed", "automatic"))

    def test_every_header_of_the_session_waits_for_its_section(self):
        known = inventory.items(inventory.load())
        about = status.sections(status.gestures_of(), known)
        for item in ("s156/ev-1.3", "dc-linkhold/record.1", "dc-p7/1.3", "grace/record.4", "dc-p9p10/p10-4.8"):
            self.assertIn(item, about)
        self.assertNotIn("dc-p5p6/p6-3.5", about, "`delays:h1/p1` names an agent and no item")

    def test_a_section_is_printed_with_its_results(self):
        build = {"model": "iPad16,6", "os": "26.1", "commit": SHA}
        rows = [{"id": "d/1", "state": "passed", "result": {"status": "pass", "date": "2027-01-02T00:30:00Z", "build": build}},
                {"id": "d/2", "state": "planned", "result": None}, {"id": "e/1", "state": "open", "result": None}]
        text = status.section(rows, "d/")
        self.assertIn("| d/1 | pass | 2027-01-02 | iPad16,6 26.1 aaaaaaa |", text)
        self.assertIn("| d/2 | planned |  |  |", text)
        self.assertNotIn("e/1", text)
        with self.assertRaises(status.StatusError):
            status.section(rows, "f/")


if __name__ == "__main__":
    unittest.main()
