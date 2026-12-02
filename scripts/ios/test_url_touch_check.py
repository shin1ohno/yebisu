"""url-touch-check.py's evidence adapter (T12) on records shaped as the writers write them:
the private peer's serde-tagged ClientMessage lines (crates/yebisu/src/mock_peer.rs record_peer)
and the app's observation lines (terminal_links/open.rs `url-open`, touch.rs `url-card`).
Each check must reject the evidence it exists to reject."""
import hashlib
import importlib.util
import json
from pathlib import Path
import unittest

HERE = Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("url_touch_check", HERE / "url-touch-check.py")
check = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(check)
_live = importlib.util.spec_from_file_location("live_jsonl", HERE / "live_jsonl.py")
live_jsonl = importlib.util.module_from_spec(_live)
_live.loader.exec_module(live_jsonl)


def typed(text, pane="w1:p1"):
    """One typed key per record, as the terminal sends a hardware key's text."""
    return [{"ClientShellPaneInput": {"pane_id": pane, "events": [{"TextCommit": ch}]}} for ch in text]


def event(body, pane="w1:p1"):
    return {"ClientShellPaneInput": {"pane_id": pane, "events": [body]}}


WHEEL = {"Mouse": {"kind": "ScrollUp", "column": 4, "row": 1, "modifiers": 0, "lines": 1, "position": None}}
RESIZE = {"ClientShellResize": {"surface_size": {"cols": 80, "rows": 24}}}


def peer(*segments):
    """A peer log: a resize, then each (n, middle records) bracketed by its markers."""
    records = [RESIZE]
    for n, middle in segments:
        records += typed(f"qs{n}q") + middle + typed(f"qe{n}q")
    return records


def opened(url):
    return {"kind": "url-open", "host": "example.com", "bytes": len(url.encode()),
            "sha256": hashlib.sha256(url.encode()).hexdigest()}


def card(event_name):
    return {"kind": "url-card", "event": event_name, "token": 1, "phase": None}


class PeerSegments(unittest.TestCase):
    def good(self):
        return peer((0, typed("ok")), (1, []), (2, [RESIZE]), (51, [event(WHEEL), event(WHEEL)]))

    def test_a_clean_log_passes(self):
        found = check.check_peer(self.good(), {0, 1, 2, 51})
        self.assertEqual(sorted(found), [0, 1, 2, 51])

    def test_text_leaked_into_an_action_fails(self):
        with self.assertRaisesRegex(ValueError, "segment 1 sent the terminal"):
            check.check_peer(peer((1, typed("x"))), {1})

    def test_any_other_input_event_fails(self):
        for body in ({"Paste": "x"}, {"Key": {"code": "Enter"}}, WHEEL):
            with self.subTest(body=body), self.assertRaisesRegex(ValueError, "segment 2 sent"):
                check.check_peer(peer((2, [event(body)])), {2})

    def test_a_scroll_segment_takes_only_wheel_input(self):
        with self.assertRaisesRegex(ValueError, "scroll segment 51"):
            check.check_peer(peer((51, [event(WHEEL), event({"Paste": "x"})])), {51})
        with self.assertRaisesRegex(ValueError, "scroll segment 51"):
            check.check_peer(peer((51, [])), {51})

    def test_the_positive_control_must_arrive(self):
        with self.assertRaisesRegex(ValueError, "positive control"):
            check.check_peer(peer((0, [])), {0})
        with self.assertRaisesRegex(ValueError, "positive control"):
            check.check_peer(peer((0, typed("o"))), {0})

    def test_missing_unmatched_nested_and_duplicate_markers_fail(self):
        with self.assertRaisesRegex(ValueError, "missing"):
            check.check_peer(peer((1, [])), {1, 2})
        with self.assertRaisesRegex(ValueError, "never ended"):
            check.check_peer([RESIZE] + typed("qs3q"), {3})
        with self.assertRaisesRegex(ValueError, "unmatched"):
            check.check_peer(typed("qe4q"), {4})
        with self.assertRaisesRegex(ValueError, "inside segment"):
            check.check_peer(typed("qs5q") + typed("qs6q") + typed("qe6q") + typed("qe5q"), {5})
        with self.assertRaisesRegex(ValueError, "twice"):
            check.check_peer(peer((7, []), (7, [])), {7})

    def test_an_empty_log_fails(self):
        with self.assertRaisesRegex(ValueError, "missing"):
            check.check_peer([], {1})

    def test_a_malformed_input_record_fails(self):
        with self.assertRaisesRegex(ValueError, "malformed"):
            check.check_peer([{"ClientShellPaneInput": {"pane_id": "w1:p1", "events": "x"}}], {1})

    def test_markers_split_across_commits_are_read(self):
        records = [event({"TextCommit": "qs1"}), event({"TextCommit": "q"})] + typed("qe1q")
        self.assertEqual(sorted(check.check_peer(records, {1})), [1])


class AppReceipts(unittest.TestCase):
    def test_the_expected_opens_in_order_pass(self):
        records = [{"kind": "terminal"}, opened(check.PLAIN), card("opened"), opened(check.OSC8), card("opened")]
        self.assertEqual(len(check.check_app(records, [check.PLAIN, check.OSC8], True)), 2)

    def test_a_duplicate_open_fails(self):
        records = [opened(check.PLAIN), opened(check.PLAIN), card("opened")]
        with self.assertRaisesRegex(ValueError, "2 url-open receipts"):
            check.check_app(records, [check.PLAIN], True)

    def test_a_wrong_address_fails(self):
        with self.assertRaisesRegex(ValueError, "expected"):
            check.check_app([opened(check.OSC8), card("opened")], [check.PLAIN], True)

    def test_no_receipt_fails(self):
        with self.assertRaisesRegex(ValueError, "0 url-open receipts"):
            check.check_app([], [check.PLAIN], False)

    def test_card_receipts_must_match_the_opens(self):
        with self.assertRaisesRegex(ValueError, "card opens"):
            check.check_app([opened(check.PLAIN)], [check.PLAIN], True)

    def test_the_core_wrapped_address_needs_its_tail(self):
        whole = check.CORE_WRAPPED + "x" * 120
        self.assertEqual(len(check.check_app([opened(whole)], [check.CORE_WRAPPED], False)), 1)
        with self.assertRaisesRegex(ValueError, "core wrapped"):
            check.check_app([opened(check.CORE_WRAPPED)], [check.CORE_WRAPPED], False)

    def test_a_truncated_line_is_dropped_and_a_malformed_one_raises(self):
        line = json.dumps(opened(check.PLAIN))
        self.assertEqual(len(live_jsonl.parse((line + "\n" + line[:20]).encode())), 1)
        with self.assertRaises(json.JSONDecodeError):
            live_jsonl.parse(("{" + "\n").encode())


class XcodebuildLog(unittest.TestCase):
    LOG = ("Test Case '-[SmokeOracle.SmokeQA testUrlTouchHerdr1]' started.\n"
           "Test Case '-[SmokeOracle.SmokeQA testUrlTouchHerdr1]' passed (41.2 seconds).\n")

    def test_a_passed_case_is_read(self):
        self.assertTrue(check.passed(self.LOG, "testUrlTouchHerdr1"))
        self.assertTrue(check.executed(self.LOG, "testUrlTouchHerdr1"))

    def test_a_selection_that_ran_nothing_is_not_passed(self):
        log = "Executed 0 tests, with 0 failures (0 unexpected) in 0.000 seconds\n** TEST SUCCEEDED **\n"
        self.assertFalse(check.executed(log, "testUrlTouchHerdr1"))
        self.assertFalse(check.passed(log, "testUrlTouchHerdr1"))

    def test_a_failed_or_other_case_is_not_passed(self):
        failed = self.LOG.replace("passed (41.2", "failed (41.2")
        self.assertFalse(check.passed(failed, "testUrlTouchHerdr1"))
        self.assertFalse(check.passed(self.LOG, "testUrlTouchHerdr2"))

    def test_every_planned_case_is_selected(self):
        planned = {"testUrlTouchHerdr1", "testUrlTouchHerdr2", "testUrlTouchCancelAndScroll",
                   "testUrlTouchSelectionAndNativeMenu", "testUrlTouchStaleContext", "testUrlTouchLayout",
                   "testUrlCommandTapHerdr1", "testUrlCommandTapHerdr2", "testUrlCommandUnderlineShot"}
        self.assertEqual(set(check.TESTS), planned)
        swift = (HERE / "smoke-qa/Tests/SmokeQA+UrlTouch.swift").read_text() + \
            (HERE / "smoke-qa/Tests/SmokeQA+Url.swift").read_text()
        for name in planned:
            self.assertIn(f"func {name}()", swift, name)


if __name__ == "__main__":
    unittest.main()
