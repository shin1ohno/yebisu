"""Synthetic observation fixtures for the modal pass; never installed-UI or hardware evidence."""
import copy
import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location("p12", Path(__file__).with_name("p12-oracle.py"))
p12 = importlib.util.module_from_spec(spec)
spec.loader.exec_module(p12)

LABEL = p12.MODAL_LABEL


def hierarchy(case, flags=""):
    text = ("APP\n  Application, 0x1, pid: 1\nSPRINGBOARD\n  Application, 0x2, pid: 2\n"
            f"    Button, 0x3, {{{{324.5, 75.5}}, {{274.0, 38.0}}}}, label: '{LABEL}　⌘B'{flags}\n").encode()
    return p12.modal_screenshot_names(f"p12-menu-{case}-hierarchy_0_UUID.txt", text)


def fixture():
    records, ui, messages = [], [], [dict(kind="p12-peer-start", transport=1, time=0)]
    state = dict(original_boot=True, scene_active=True, focused=True, pending=False, connected=True,
                 inbox_connected=True, handle_present=True, generation=1, original_host=True,
                 original_pane=True, split_capability=True, sidebar=False, palette=False,
                 settings_modal=False, find=False)
    clock = 1
    ui.append(dict(kind="modal-scope", when="before", identity=["w1:p1", "1", "w1:p1"], time=0.5))
    for case in p12.MODAL_CASES:
        opened = case in p12.MODAL_OPEN
        state["settings_modal"] = opened and case == "modal-settings"
        state["find"] = opened and case == "modal-find"
        state["focused"] = not opened
        ui.append(dict(kind="fixture-control", step=case, received=True, started=clock, ended=clock + 1))
        records.append(dict(kind="p12-setup-begin", step=case, time=clock + .1, state=copy.deepcopy(state)))
        records.append(dict(kind="p12-prepare", case=case, time=clock + .15, state=copy.deepcopy(state),
                            sidebar=state["sidebar"], palette=state["palette"], pending=False,
                            catalog=[dict(name="toggle_sidebar", label=LABEL, enabled=True)],
                            menu=[dict(name="toggle_sidebar", label=LABEL, enabled=not opened)]))
        records.append(dict(kind="p12-setup-end", step=case, time=clock + .2, state=copy.deepcopy(state)))
        clock += 2
        before = [state["sidebar"], state["palette"]]
        if not opened:
            entry = dict(kind="p12-menu-entry", case=case, name="toggle_sidebar", time=clock + .1, origin="native_action",
                         state=copy.deepcopy(state), before=before, mutated=False)
            records.append(entry)
            state["sidebar"] = not state["sidebar"]
            records.append(dict(entry, kind="p12-menu-receiver", time=clock + .4, guard="command_gate", accepted=True,
                                pending=False, after=[state["sidebar"], state["palette"]]))
        ui.append(dict(kind="reveal-result", case=case, revealed=True, waited=.4, time=clock - .2))
        ui.append(dict(kind="menu-close", case=case, step="dismiss" if opened else "pick", closed=True, tapTime=clock, waited=.3,
                       time=clock + .4))
        ui.append(dict(kind="os-menu-pick", case=case, started=clock, ended=clock + 1, owner="com.apple.springboard",
                       command=LABEL, buttonLabel=LABEL + "　⌘B", enabled=not opened, tapped=not opened, menuClosed=True))
        clock += 2
        if case == "modal-settings-after":
            ui.append(dict(kind="modal-scope", when="after-settings", identity=["w1:p1", "1", "w1:p1"], time=clock - 3))
        if case == "modal-find-after":
            ui.append(dict(kind="modal-scope", when="after-find", identity=["w1:p1", "1", "w1:p1"], time=clock - 3))
    ui.append(dict(kind="fixture-control", step="finish", received=True, started=clock, ended=clock + 1))
    records.append(dict(kind="p12-setup-begin", step="finish", time=clock + .1, state=copy.deepcopy(state)))
    records.append(dict(kind="p12-finish", enqueued=True, reason="queued", time=clock + .2))
    messages.append(dict(kind="p12-peer-ingress", transport=1, sequence=1, time=clock + .3, message=dict(input=["fifo_fence"])))
    scopes = {kind["when"]: kind for kind in ui if kind["kind"] == "modal-scope"}
    ui[:] = [r for r in ui if r["kind"] != "modal-scope"] + [scopes[w] for w in ("before", "after-settings", "after-find")]
    shots = {"p12-modal-finished", *[f"p12-after-{case}" for case in p12.MODAL_CASES]}
    for case in p12.MODAL_CASES:
        shots |= hierarchy(case, flags=", Disabled" if case in p12.MODAL_OPEN else "")
    return records, messages, ui, shots


def select_step(rows, step):
    return next(r for r in rows if r.get("kind") == "fixture-control" and r["step"] == step)


def select(rows, kind, case):
    return next(r for r in rows if r.get("kind") == kind and r.get("case") == case)


class P12ModalOracleTests(unittest.TestCase):
    def rejected(self, edit, reason):
        data = fixture()
        edit(*data)
        with self.assertRaisesRegex(ValueError, reason):
            p12.validate_modal(*data)

    def test_synthetic_modal_pass(self):
        result = p12.validate_modal(*fixture())
        self.assertEqual((result["settings"], result["find"]), ("pass", "pass"))
        self.assertEqual(result["cases"]["modal-find"], "native_disabled_no_consumer_dispatch")
        self.assertEqual(result["cases"]["modal-find-after"], "consumer_accepted_once_after_modal")

    def test_hierarchy_disabled_and_enabled_are_told_apart(self):
        self.assertIn("p12-menu-modal-find-hierarchy-disabled", hierarchy("modal-find", ", Disabled"))
        self.assertNotIn("p12-menu-modal-find-hierarchy-enabled", hierarchy("modal-find", ", Disabled"))
        self.assertIn("p12-menu-modal-find-after-hierarchy-enabled", hierarchy("modal-find-after"))
        self.assertEqual(p12.modal_hierarchy_evidence("p12-menu-modal-find-hierarchy_0.txt", b"no springboard"), set())

    def test_modal_not_open_when_the_menu_was_built(self):
        self.rejected(lambda r, m, u, s: select(r, "p12-prepare", "modal-settings")["state"].update(settings_modal=False),
                      "modal was not open")

    def test_terminal_kept_focus_under_the_modal(self):
        self.rejected(lambda r, m, u, s: select(r, "p12-prepare", "modal-find")["state"].update(focused=True),
                      "terminal kept focus")

    def test_row_enabled_under_the_modal(self):
        self.rejected(lambda r, m, u, s: select(r, "p12-prepare", "modal-settings")["menu"][0].update(enabled=True),
                      "menu row stayed enabled")

    def test_enabled_item_under_modal_is_not_disabled_evidence(self):
        self.rejected(lambda r, m, u, s: s.discard("p12-menu-modal-find-hierarchy-disabled"), "did not mark the item disabled")

    def test_tapped_item_under_the_modal(self):
        self.rejected(lambda r, m, u, s: select(u, "os-menu-pick", "modal-settings").update(tapped=True, enabled=True),
                      "tapped or enabled under the modal")

    def test_receiver_under_the_modal(self):
        def edit(r, m, u, s):
            r.append(dict(select(r, "p12-menu-receiver", "modal-find-after"), case="modal-find"))
        self.rejected(edit, "receiver ran under a modal")

    def test_duplicate_dispatch_after_closing(self):
        def edit(r, m, u, s):
            r.append(dict(select(r, "p12-menu-receiver", "modal-settings-after")))
        self.rejected(edit, "receiver ran under a modal or not exactly once")

    def test_sidebar_toggled_twice(self):
        def edit(r, m, u, s):
            select(r, "p12-menu-receiver", "modal-find-after")["after"] = [True, False]
        self.rejected(edit, "did not toggle exactly once")

    def test_rejected_dispatch_after_closing(self):
        self.rejected(lambda r, m, u, s: select(r, "p12-menu-receiver", "modal-find-after").update(accepted=False),
                      "did not dispatch exactly once")

    def test_modal_left_open_or_focus_lost_after_closing(self):
        self.rejected(lambda r, m, u, s: select(r, "p12-prepare", "modal-find-after")["state"].update(focused=False),
                      "invalid focus remained")
        self.rejected(lambda r, m, u, s: select(r, "p12-prepare", "modal-settings-after")["state"].update(settings_modal=True),
                      "remained after closing")

    def test_item_disabled_after_closing(self):
        self.rejected(lambda r, m, u, s: select(r, "p12-prepare", "modal-find-after")["menu"][0].update(enabled=False),
                      "disabled after the modal closed")

    def test_scope_changed_by_a_modal(self):
        def edit(r, m, u, s):
            next(x for x in u if x.get("when") == "after-find")["identity"] = ["w1:p2", "1", "w1:p1"]
        self.rejected(edit, "changed the pane")

    def with_wire(self, message, when, before_fence=True):
        """A request or input at `when`, numbered as the peer would: before or after the fence."""
        def edit(r, m, u, s):
            fence = next(x for x in m if x.get("kind") == "p12-peer-ingress")
            late = dict(kind="p12-peer-ingress", transport=1, sequence=1, time=when(u), message=message)
            if before_fence:
                fence["sequence"] = 2
                m.insert(0, late)
            else:
                late["sequence"] = 2
                m.append(late)
        return edit

    def test_pick_reached_the_peer(self):
        self.rejected(self.with_wire(dict(input=["x"]), lambda u: select(u, "os-menu-pick", "modal-settings-after")["started"] + .5),
                      "sent a request or terminal input")

    def test_late_wire_outside_every_pick_window_is_rejected(self):
        # Between a pick's end and the next control's start: the old pick-window check saw nothing here.
        def gap(u):
            pick = select(u, "os-menu-pick", "modal-find")
            return pick["ended"] + .5
        self.rejected(self.with_wire(dict(request_method="pane.split"), gap), "sent a request or terminal input")
        self.rejected(self.with_wire(dict(input=["unexpected_input"]), lambda u: select(u, "os-menu-pick", "modal-find-after")["ended"] + .2),
                      "sent a request or terminal input")

    def test_wire_after_the_final_fence_is_rejected(self):
        self.rejected(self.with_wire(dict(request_method="pane.split"), lambda u: select_step(u, "finish")["ended"] + 1, before_fence=False),
                      "sent a request or terminal input")

    def test_missing_or_duplicated_fence(self):
        self.rejected(lambda r, m, u, s: m.remove(next(x for x in m if x.get("kind") == "p12-peer-ingress")), "fence is missing")
        def twice(r, m, u, s):
            m.append(dict(next(x for x in m if x.get("kind") == "p12-peer-ingress"), sequence=2))
        self.rejected(twice, "fence is missing or duplicated")

    def test_fence_outside_the_finish_step(self):
        def edit(r, m, u, s):
            next(x for x in m if x.get("kind") == "p12-peer-ingress")["time"] = 0.7
        self.rejected(edit, "FIFO fence ordering")

    def test_fence_never_queued(self):
        self.rejected(lambda r, m, u, s: next(x for x in r if x.get("kind") == "p12-finish").update(enqueued=False),
                      "fence not queued")

    def test_modal_retries_are_in_the_result(self):
        def retry(r, m, u, s):
            control = next(x for x in u if x.get("kind") == "fixture-control" and x["step"] == "modal-find")
            u.append(dict(kind="fixture-retry", step="modal-find", injected=False, reason="tap lost", time=control["started"] + .5))
        data = fixture()
        retry(*data)
        self.assertEqual(p12.validate_modal(*data)["retries"]["fixture"],
                         [dict(step="modal-find", reason="tap lost", injected=False)])
        self.assertEqual(p12.validate_modal(*fixture())["retries"]["fixture"], [])

    def test_missing_screenshot_and_missing_cases(self):
        self.rejected(lambda r, m, u, s: s.discard("p12-after-modal-find"), "real screenshot missing")
        self.rejected(lambda r, m, u, s: u.remove(select(u, "os-menu-pick", "modal-find")), "cases missing")
        self.rejected(lambda r, m, u, s: s.discard("p12-modal-finished"), "final modal screenshot")

    def test_fixture_tap_never_reached_the_app(self):
        def edit(r, m, u, s):
            r.remove(next(x for x in r if x.get("kind") == "p12-setup-begin" and x["step"] == "modal-find"))
        self.rejected(edit, "fixture tap lost")


if __name__ == "__main__":
    unittest.main()
