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
    events[2]["state"]["palette"]["query"] = "palette-query-only"
    for index in (3, 4, 7, 8, 10, 11, 12):
        events[index]["state"]["palette"] = dict(open=False)
    events[5]["state"]["palette"].update(session=2, painted_session=2)
    events[6]["state"]["palette"].update(session=2, painted_session=2, selected_id="toggle_sidebar")
    events[7]["state"]["palette"].update(last_activation="toggle_sidebar", activation_count=1)
    events[9]["state"]["palette"].update(session=3, painted_session=3)
    records = [{"ClientShellPaneInput": {"pane_id": "fixture-pane", "events": [
        {"TextCommit": token} for token in oracle.SENTINELS]}}]
    return events, records


class PaletteOracleTests(unittest.TestCase):
    def test_positive(self):
        events, records = fixture()
        events[2]["state"]["palette"]["selected_bounds"] = None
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


if __name__ == "__main__":
    unittest.main()
