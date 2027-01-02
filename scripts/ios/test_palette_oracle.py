"""Negative controls for the palette observation contract; Simulator remains the real fixture."""
import copy
import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location("palette_oracle", Path(__file__).with_name("palette-oracle.py"))
oracle = importlib.util.module_from_spec(spec)
spec.loader.exec_module(oracle)


def fixture():
    palette = dict(open=True, host_kind="herdr1", shortcut_style="ipad", session=1, painted_session=1, painted_frame=4,
                   field_focused=True, panel_bounds=[2., 3., 680., 700.],
                   field_bounds=[20., 40., 500., 44.], selected_bounds=[20., 90., 500., 44.], query="")
    state = dict(connected=True, screen="terminal", input_pane="fixture-pane", peer=dict(inputs=0), palette=palette)
    events = [dict(stage=stage, state=copy.deepcopy(state)) for stage in oracle.STAGES]
    by_stage = {event["stage"]: event["state"] for event in events}
    by_stage["rotation"]["viewport"] = [1366, 1024]
    by_stage["query"]["palette"]["query"] = "palette-query-only"
    for stage in ("closed", "one-frame", "status-sentinel", "overflow-run", "overflow-sentinel", "menu-closed", "menu-sentinel", "return-run", "return-sentinel", "outside-closed", "outside-sentinel", "settings-open", "settings-sentinel", "foreground", "lifecycle-sentinel", "fifo-fence"):
        by_stage[stage]["palette"] = dict(open=False)
    by_stage["one-frame"]["peer"]["inputs"] = 1
    by_stage["overflow-open"]["palette"].update(session=2, painted_session=2)
    by_stage["overflow-query"]["palette"].update(session=2, painted_session=2, selected_id="toggle_sidebar")
    by_stage["overflow-run"]["palette"].update(last_activation="toggle_sidebar", activation_count=1)
    by_stage["menu-open"]["palette"].update(session=3, painted_session=3)
    by_stage["return-run"]["palette"].update(last_activation="toggle_sidebar", activation_count=2, refused_count=0)
    by_stage["chord-open"]["palette"].update(session=4, painted_session=4)
    by_stage["disabled-refused"]["palette"].update(session=4, painted_session=4, selected_id="focus_tab_9", activation_count=2, refused_count=2,
                                                    rows=[dict(id="focus_tab_9", available=False, reason="Tab missing")])
    by_stage["settings-palette"]["palette"].update(session=5, painted_session=5)
    by_stage["lifecycle-open"]["palette"].update(session=6, painted_session=6)
    by_stage["lifecycle-open"]["lifecycle_inactive"] = 1
    by_stage["foreground"].update(active=True, lifecycle_inactive=2)
    by_stage["settings-open"].update(sheet="settings", settings_page="input")
    records = [{"ClientShellPaneInput": {"pane_id": "fixture-pane", "events": [
        {"TextCommit": token} for token in oracle.SENTINELS]}}]
    return events, records


class PaletteOracleTests(unittest.TestCase):
    def test_positive(self):
        events, records = fixture()
        next(e for e in events if e["stage"] == "query")["state"]["palette"]["selected_bounds"] = None
        self.assertEqual(oracle.validate("herdr1", events, records)["target"], "fixture-pane")

    def test_core_peer_wire_shape(self):
        events, _ = fixture()
        for event in events:
            event["state"]["input_pane"] = "fixture-core-terminal"
            if event["state"]["palette"].get("open"):
                event["state"]["palette"]["host_kind"] = "herdr2"
        records = [dict(channel=1, terminal="fixture-core-terminal", bytes=list(token.encode()))
                   for token in oracle.SENTINELS]
        self.assertEqual(oracle.validate("herdr2", events, records)["target"], "fixture-core-terminal")

    def test_missing_or_stale_paint_rejected(self):
        for value in (None, 0, 999):
            events, records = fixture()
            events[1]["state"]["palette"]["painted_session"] = value
            with self.assertRaisesRegex(ValueError, "paint session"):
                oracle.validate("herdr1", events, records)

    def test_empty_field_and_model_only_rejected(self):
        events, records = fixture()
        events[1]["state"]["palette"]["field_bounds"] = [0, 0, 0, 0]
        with self.assertRaisesRegex(ValueError, "field_bounds"):
            oracle.validate("herdr1", events, records)

    def test_rotation_must_preserve_the_painted_session(self):
        events, records = fixture()
        rotation = next(e for e in events if e["stage"] == "rotation")["state"]
        rotation["palette"].update(session=99, painted_session=99)
        with self.assertRaisesRegex(ValueError, "rotated palette"):
            oracle.validate("herdr1", events, records)

    def test_duplicate_callback_and_query_leak_rejected(self):
        events, records = fixture()
        events.append(copy.deepcopy(events[-1]))
        with self.assertRaisesRegex(ValueError, "duplicated"):
            oracle.validate("herdr1", events, records)
        events, records = fixture()
        records[0]["ClientShellPaneInput"]["events"].append({"TextCommit": "palette-query-only"})
        with self.assertRaisesRegex(ValueError, "query leaked"):
            oracle.validate("herdr1", events, records)

    def test_fifo_duplicate_and_wrong_target_rejected(self):
        events, records = fixture()
        records[0]["ClientShellPaneInput"]["events"].append({"TextCommit": oracle.SENTINELS[0]})
        with self.assertRaisesRegex(ValueError, "duplicated"):
            oracle.validate("herdr1", events, records)
        events, records = fixture()
        records[0]["ClientShellPaneInput"]["pane_id"] = "wrong-pane"
        with self.assertRaisesRegex(ValueError, "wrong pane"):
            oracle.validate("herdr1", events, records)

    def test_a_return_that_never_arrives_is_no_refusal(self):
        for stage, field, value, says in (("return-run", "activation_count", 1, "Return did not run"),
                                          ("disabled-refused", "refused_count", 1, "never arrived"),
                                          ("disabled-refused", "activation_count", 3, "disabled command executed")):
            events, records = fixture()
            next(e for e in events if e["stage"] == stage)["state"]["palette"][field] = value
            with self.assertRaisesRegex(ValueError, says):
                oracle.validate("herdr1", events, records)

    def test_navigation_keys_and_unexpected_bytes_rejected(self):
        for code in ("Down", "Enter", "Esc"):
            events, records = fixture()
            records[0]["ClientShellPaneInput"]["events"].append({"Key": {"code": code, "kind": "Press"}})
            with self.assertRaisesRegex(ValueError, "unexpected terminal key"):
                oracle.validate("herdr1", events, records)
        events, _ = fixture()
        for event in events:
            event["state"]["input_pane"] = "fixture-core-terminal"
            if event["state"]["palette"].get("open"):
                event["state"]["palette"]["host_kind"] = "herdr2"
        for leaked in (b"\x1b[B", b"\r", b"\x1b"):
            records = [dict(terminal="fixture-core-terminal", bytes=list(("".join(oracle.SENTINELS)).encode() + leaked))]
            with self.assertRaisesRegex(ValueError, "unexpected terminal input"):
                oracle.validate("herdr2", events, records)

    def test_background_diagnostic_requires_real_transition_and_fifo(self):
        events, _ = fixture()
        states = {event["stage"]: event["state"] for event in events}
        opened = copy.deepcopy(states["status-open"])
        opened["palette"]["host_kind"] = "herdr2"
        opened["lifecycle_inactive"] = 1
        ready = dict(active=True, connected=True, input_pane="t3", lifecycle_inactive=2,
                     palette=dict(open=False, retirement_pending=False))
        events = [dict(stage="open", state=opened), dict(stage="ready", state=ready),
                  dict(stage="sent", state=dict(input_pane="t3")), dict(stage="fence", state=dict(input_pane="t3"))]
        wire = [dict(terminal="t3", bytes=list(b"background-sentinelbackground-fifo-fence"))]
        self.assertEqual(oracle.validate_background(events, wire)["target"], "t3")
        bad = copy.deepcopy(events)
        bad[1]["state"]["lifecycle_inactive"] = 1
        with self.assertRaisesRegex(ValueError, "background retirement"):
            oracle.validate_background(bad, wire)
        wire[0]["bytes"].append(27)
        with self.assertRaisesRegex(ValueError, "FIFO mismatch"):
            oracle.validate_background(events, wire)


if __name__ == "__main__":
    unittest.main()
