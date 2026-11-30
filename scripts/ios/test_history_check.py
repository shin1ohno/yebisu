import contextlib
import copy
import importlib.util
import io
import json
from pathlib import Path
import tempfile
import unittest

spec = importlib.util.spec_from_file_location("history_check", Path(__file__).with_name("history-check.py"))
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)

APP = "a" * 40
FORK = "1e7dbccdec9cfc0215b2f1168eb4d713466a92ea"
GIB = 1_073_741_824
BASELINE = 300_000_000
FIXTURES = Path(__file__).with_name("fixtures")


def sample(number, memory=BASELINE + 800_000_000):
    return {"index": number, "history_rows": 10_000, "memory_bytes": memory,
            "transfer_bytes": 8_080_000, "markers_ok": True}


def pane(number, terminal=None):
    terminal = terminal or f"t{number}"
    return {"terminal": terminal, "columns": 200, "history_rows": 50_000,
            "oldest_expected": f"{terminal}:0000000", "oldest_seen": f"{terminal}:0000000",
            "newest_expected": f"{terminal}:0049999", "newest_seen": f"{terminal}:0049999",
            "contiguous": True, "duplicates": 0}


def good():
    return {
        "schema": 2,
        "device": {"kind": "physical", "name": "owner iPad", "model": "iPad mini", "os": "27.2"},
        "app": {"bundle_id": "com.shin1ohno.yebisu", "git_sha": APP},
        "fork": {"revision": FORK},
        "host": {"name": "pro-dev", "history_mb": 50.0},
        "scenario": {"panes": 4, "columns": 200, "filled_rows": 50_000},
        "memory": {"metric": "phys_footprint", "tool": "Instruments Activity Monitor",
                   "arm64_cell_bytes": 24, "arm64_row_bytes": 32,
                   "baseline_bytes": BASELINE, "peak_bytes": BASELINE + 900_000_000},
        "fill": {"connection_kept": True, "memory_bytes": BASELINE + 850_000_000,
                 "panes": [pane(number) for number in range(1, 5)]},
        "returns": [sample(number) for number in range(1, 21)],
        "markers": {"oldest_expected": "t3:0009960", "oldest_seen": "t3:0009960",
                    "newest_expected": "t3:0059999", "newest_seen": "t3:0059999",
                    "contiguous": True, "duplicates": 0},
        "transfer": {"attaches": 24, "total_bytes": 200_000_000},
        "crash": {"terminated": False, "jetsam": False, "crash_reports": 0},
    }


def set_returns(bundle, series):
    """Gives the returns these memory readings; the peak and the fill follow."""
    for row, memory in zip(bundle["returns"], series):
        row["memory_bytes"] = memory
    bundle["memory"]["peak_bytes"] = max(series)
    bundle["fill"]["memory_bytes"] = min(bundle["fill"]["memory_bytes"], max(series))


def check(bundle, app=APP, fork=FORK):
    return module.validate(bundle, app, fork)


class AcceptTests(unittest.TestCase):
    def test_accepts_a_complete_measured_bundle(self):
        self.assertEqual(check(good()), 900_000_000)

    def test_accepts_exactly_one_gib_of_growth(self):
        bundle = good()
        bundle["memory"]["peak_bytes"] = BASELINE + GIB
        bundle["returns"] = [sample(n, BASELINE + GIB) for n in range(1, 21)]
        self.assertEqual(check(bundle), GIB)


class MemoryTests(unittest.TestCase):
    def test_rejects_one_byte_over_one_gib(self):
        bundle = good()
        bundle["memory"]["peak_bytes"] = BASELINE + GIB + 1
        with self.assertRaisesRegex(ValueError, "grew by"):
            check(bundle)

    def test_rejects_every_missing_measurement(self):
        for key in ("metric", "tool", "arm64_cell_bytes", "arm64_row_bytes",
                    "baseline_bytes", "peak_bytes"):
            with self.subTest(key=key):
                bundle = good()
                del bundle["memory"][key]
                with self.assertRaisesRegex(ValueError, key):
                    check(bundle)
        bundle = good()
        del bundle["memory"]
        with self.assertRaisesRegex(ValueError, "memory"):
            check(bundle)

    def test_rejects_a_measurement_that_is_not_a_positive_integer(self):
        for value in (0, -1, True, 1.5, "900000000", None):
            for key in ("baseline_bytes", "peak_bytes"):
                with self.subTest(key=key, value=value):
                    bundle = good()
                    bundle["memory"][key] = value
                    with self.assertRaises(ValueError):
                        check(bundle)

    def test_rejects_a_peak_below_the_baseline(self):
        bundle = good()
        bundle["memory"]["peak_bytes"] = BASELINE - 1
        with self.assertRaisesRegex(ValueError, "below"):
            check(bundle)

    def test_rejects_a_return_above_the_recorded_peak(self):
        bundle = good()
        bundle["returns"][5]["memory_bytes"] = bundle["memory"]["peak_bytes"] + 1
        with self.assertRaisesRegex(ValueError, "above memory.peak_bytes"):
            check(bundle)


class IdentityTests(unittest.TestCase):
    def test_rejects_another_app_or_fork_build(self):
        bundle = good()
        with self.assertRaisesRegex(ValueError, "build under test"):
            check(bundle, app="b" * 40)
        with self.assertRaisesRegex(ValueError, "build under test"):
            check(bundle, fork="c" * 40)

    def test_rejects_a_revision_that_is_not_forty_hex_characters(self):
        for value in ("abc1234", "A" * 40, "g" * 40, "", None):
            for section, key in (("app", "git_sha"), ("fork", "revision")):
                with self.subTest(section=section, value=value):
                    bundle = good()
                    bundle[section][key] = value
                    with self.assertRaises(ValueError):
                        check(bundle, app=value or "x", fork=value or "x")

    def test_rejects_a_simulator_or_another_bundle_id(self):
        bundle = good()
        bundle["device"]["kind"] = "simulator"
        with self.assertRaisesRegex(ValueError, "physical"):
            check(bundle)
        bundle = good()
        bundle["app"]["bundle_id"] = "com.example.other"
        with self.assertRaisesRegex(ValueError, "bundle_id"):
            check(bundle)

    def test_rejects_missing_identity_and_host_fields(self):
        for path in (("schema",), ("device", "name"), ("device", "model"), ("device", "os"),
                     ("app", "git_sha"), ("fork", "revision"), ("host", "name"),
                     ("host", "history_mb")):
            with self.subTest(path=path):
                bundle = good()
                parent = bundle
                for key in path[:-1]:
                    parent = parent[key]
                del parent[path[-1]]
                with self.assertRaises(ValueError):
                    check(bundle)

    def test_rejects_a_host_without_a_history_budget(self):
        for value in (0, -50.0, True, "50"):
            with self.subTest(value=value):
                bundle = good()
                bundle["host"]["history_mb"] = value
                with self.assertRaisesRegex(ValueError, "history_mb"):
                    check(bundle)


class ScenarioTests(unittest.TestCase):
    def test_rejects_a_smaller_scenario_than_the_gate(self):
        for key, value in (("panes", 2), ("columns", 120), ("filled_rows", 10_000)):
            with self.subTest(key=key):
                bundle = good()
                bundle["scenario"][key] = value
                with self.assertRaisesRegex(ValueError, key):
                    check(bundle)


class ReturnTests(unittest.TestCase):
    def test_rejects_too_few_returns(self):
        bundle = good()
        bundle["returns"].pop()
        with self.assertRaisesRegex(ValueError, "fewer than 20"):
            check(bundle)

    def test_rejects_a_return_missing_a_field_or_failing_its_markers(self):
        for key in ("index", "history_rows", "memory_bytes", "transfer_bytes", "markers_ok"):
            with self.subTest(key=key):
                bundle = good()
                del bundle["returns"][3][key]
                with self.assertRaisesRegex(ValueError, key):
                    check(bundle)
        bundle = good()
        bundle["returns"][3]["markers_ok"] = False
        with self.assertRaisesRegex(ValueError, "markers_ok"):
            check(bundle)

    def test_rejects_a_return_that_transferred_nothing(self):
        bundle = good()
        bundle["returns"][0]["transfer_bytes"] = 0
        with self.assertRaisesRegex(ValueError, "transfer_bytes"):
            check(bundle)

    def test_rejects_returns_out_of_order(self):
        bundle = good()
        bundle["returns"][4]["index"] = 9
        with self.assertRaisesRegex(ValueError, "out of order"):
            check(bundle)

    def test_rejects_comparing_an_empty_history_with_a_filled_one(self):
        bundle = good()
        bundle["returns"][0]["history_rows"] = 10_001
        with self.assertRaisesRegex(ValueError, "like for like"):
            check(bundle)

    def test_rejects_memory_that_keeps_growing_and_accepts_noise(self):
        bundle = good()
        set_returns(bundle, [BASELINE + 100_000_000 + n * 40_000_000 for n in range(20)])
        with self.assertRaisesRegex(ValueError, "kept growing"):
            check(bundle)
        bundle = good()
        series = [row["memory_bytes"] for row in bundle["returns"]]
        series[10:] = [memory + module.GROWTH_TOLERANCE_BYTES for memory in series[10:]]
        set_returns(bundle, series)
        bundle["memory"]["peak_bytes"] += 1
        check(bundle)

    def test_rejects_a_slow_steady_rise_that_stays_inside_one_gib(self):
        # 5 MiB more on every return is the reviewed case (95 MiB over 20
        # returns); 3 MiB (57 MiB) is the slowest rise the gate must see.
        for step in (5, 3):
            with self.subTest(mib_per_return=step):
                bundle = good()
                set_returns(bundle, [BASELINE + 700_000_000 + n * step * 1024 * 1024 for n in range(20)])
                with self.assertRaisesRegex(ValueError, "kept growing"):
                    check(bundle)

    def test_a_rise_hidden_behind_an_early_spike_is_still_growth(self):
        bundle = good()
        set_returns(bundle, [BASELINE + 800_000_000]
                    + [BASELINE + 600_000_000 + n * 8 * 1024 * 1024 for n in range(19)])
        with self.assertRaisesRegex(ValueError, "spread"):
            check(bundle)

    def test_rejects_the_reviewed_early_high_then_rising_bundle(self):
        # masked-growth.json: three early samples 300 MB above the rest hid
        # an 80 MiB rise from the old half-maximum and first-five baselines.
        bundle = json.loads((FIXTURES / "history-masked-growth.json").read_text())
        series = [row["memory_bytes"] for row in bundle["returns"]]
        self.assertEqual(series[3:], [900_000_000 + n * 5 * 1024 * 1024 for n in range(17)])
        self.assertGreater(series[-1] - series[3], module.GROWTH_TOLERANCE_BYTES)
        with self.assertRaisesRegex(ValueError, "spread"):
            check(bundle, bundle["app"]["git_sha"], bundle["fork"]["revision"])

    def test_rejects_a_rise_after_any_number_of_early_high_samples(self):
        tolerance = module.GROWTH_TOLERANCE_BYTES
        for early in (1, 3, 5, 8):
            with self.subTest(early=early):
                bundle = good()
                series = ([BASELINE + 900_000_000] * early
                          + [BASELINE + 500_000_000 + n * 3 * 1024 * 1024 for n in range(20 - early)])
                self.assertGreater(series[-1] - series[early], tolerance)
                set_returns(bundle, series)
                with self.assertRaisesRegex(ValueError, "spread"):
                    check(bundle)

    def test_rejects_early_high_samples_even_when_the_rest_stays_flat(self):
        # The spread covers every return: three samples 100 MB above a flat
        # remainder are not one steady level.
        bundle = good()
        set_returns(bundle, [BASELINE + 700_000_000] * 3 + [BASELINE + 600_000_000] * 17)
        with self.assertRaisesRegex(ValueError, "spread"):
            check(bundle)

    def test_rejects_a_fall_then_rise_that_ends_above_where_it_started(self):
        bundle = good()
        set_returns(bundle, [BASELINE + 700_000_000 - n * 4 * 1024 * 1024 for n in range(5)]
                    + [BASELINE + 700_000_000 + n * 4 * 1024 * 1024 for n in range(15)])
        with self.assertRaisesRegex(ValueError, "growing|spread"):
            check(bundle)

    def test_accepts_returns_that_stay_within_the_tolerance_of_each_other(self):
        tolerance = module.GROWTH_TOLERANCE_BYTES
        bundle = good()
        set_returns(bundle, [BASELINE + 600_000_000 + min(n, 3) * 5 * 1024 * 1024 for n in range(20)])
        check(bundle)
        bundle = good()
        set_returns(bundle, [BASELINE + 600_000_000 + (tolerance if n % 2 else 0) for n in range(20)])
        check(bundle)
        bundle = good()
        set_returns(bundle, [BASELINE + 600_000_000 + (tolerance + 1 if n % 2 == 0 else 0) for n in range(20)])
        with self.assertRaisesRegex(ValueError, "spread"):
            check(bundle)

    def test_rejects_a_return_that_replays_fewer_rows_than_the_attach_asks(self):
        bundle = good()
        for row in bundle["returns"]:
            row["history_rows"] = 1
        with self.assertRaisesRegex(ValueError, "history_rows"):
            check(bundle)


class FillTests(unittest.TestCase):
    """The B cap was measured on four attached, full panes before any return."""

    def test_rejects_a_bundle_without_the_fill_measurement(self):
        bundle = good()
        del bundle["fill"]
        with self.assertRaisesRegex(ValueError, "fill"):
            check(bundle)

    def test_rejects_declared_scenario_values_without_measured_rows(self):
        # The reviewed bundle: 4 x 50,000 declared, 1 row measured, one marker.
        bundle = good()
        bundle["fill"]["panes"] = [dict(pane(number), history_rows=1) for number in range(1, 5)]
        with self.assertRaisesRegex(ValueError, "not measured full"):
            check(bundle)

    def test_rejects_fewer_or_duplicated_panes(self):
        bundle = good()
        bundle["fill"]["panes"].pop()
        with self.assertRaisesRegex(ValueError, "4 measured panes"):
            check(bundle)
        bundle = good()
        bundle["fill"]["panes"][3] = pane(4, terminal="t1")
        with self.assertRaisesRegex(ValueError, "same terminal twice"):
            check(bundle)

    def test_rejects_a_pane_that_is_not_200_columns_or_not_full(self):
        for key, value, message in (("columns", 120, "columns"), ("history_rows", 49_999, "not measured full")):
            with self.subTest(key=key):
                bundle = good()
                bundle["fill"]["panes"][2][key] = value
                with self.assertRaisesRegex(ValueError, message):
                    check(bundle)

    def test_rejects_a_pane_whose_markers_do_not_match_or_repeat(self):
        for side in ("oldest", "newest"):
            with self.subTest(side=side):
                bundle = good()
                bundle["fill"]["panes"][1][side + "_seen"] = "t2:0000001"
                with self.assertRaisesRegex(ValueError, side):
                    check(bundle)
        bundle = good()
        bundle["fill"]["panes"][0]["contiguous"] = False
        with self.assertRaisesRegex(ValueError, "contiguous"):
            check(bundle)
        bundle = good()
        bundle["fill"]["panes"][0]["duplicates"] = 2
        with self.assertRaisesRegex(ValueError, "twice"):
            check(bundle)

    def test_rejects_a_fill_that_was_not_kept_attached(self):
        bundle = good()
        bundle["fill"]["connection_kept"] = False
        with self.assertRaisesRegex(ValueError, "connection_kept"):
            check(bundle)

    def test_rejects_a_missing_pane_field(self):
        for key in ("terminal", "columns", "history_rows", "oldest_expected", "oldest_seen",
                    "newest_expected", "newest_seen", "contiguous", "duplicates"):
            with self.subTest(key=key):
                bundle = good()
                del bundle["fill"]["panes"][0][key]
                with self.assertRaisesRegex(ValueError, key):
                    check(bundle)

    def test_the_filled_memory_lies_between_the_baseline_and_the_peak(self):
        bundle = good()
        bundle["fill"]["memory_bytes"] = BASELINE - 1
        with self.assertRaisesRegex(ValueError, "below"):
            check(bundle)
        bundle = good()
        bundle["fill"]["memory_bytes"] = bundle["memory"]["peak_bytes"] + 1
        with self.assertRaisesRegex(ValueError, "above"):
            check(bundle)


class MarkerTransferAndCrashTests(unittest.TestCase):
    def test_rejects_a_marker_that_is_not_the_expected_one(self):
        for side in ("oldest", "newest"):
            with self.subTest(side=side):
                bundle = good()
                bundle["markers"][side + "_seen"] = "t3:0000001"
                with self.assertRaisesRegex(ValueError, side):
                    check(bundle)

    def test_rejects_a_gap_or_a_duplicate(self):
        bundle = good()
        bundle["markers"]["contiguous"] = False
        with self.assertRaisesRegex(ValueError, "contiguous"):
            check(bundle)
        bundle = good()
        bundle["markers"]["duplicates"] = 1
        with self.assertRaisesRegex(ValueError, "twice"):
            check(bundle)

    def test_rejects_missing_markers(self):
        bundle = good()
        del bundle["markers"]
        with self.assertRaisesRegex(ValueError, "markers"):
            check(bundle)

    def test_rejects_transfer_below_what_the_returns_moved(self):
        bundle = good()
        bundle["transfer"]["total_bytes"] = 1
        with self.assertRaisesRegex(ValueError, "total_bytes"):
            check(bundle)
        bundle = good()
        bundle["transfer"]["attaches"] = 3
        with self.assertRaisesRegex(ValueError, "attaches"):
            check(bundle)

    def test_rejects_a_crash_a_jetsam_or_a_crash_report(self):
        for key, value in (("terminated", True), ("jetsam", True), ("crash_reports", 1)):
            with self.subTest(key=key):
                bundle = good()
                bundle["crash"][key] = value
                with self.assertRaises(ValueError):
                    check(bundle)

    def test_rejects_an_unreported_crash_result(self):
        for key in ("terminated", "jetsam", "crash_reports"):
            with self.subTest(key=key):
                bundle = good()
                del bundle["crash"][key]
                with self.assertRaisesRegex(ValueError, key):
                    check(bundle)
        bundle = good()
        del bundle["crash"]
        with self.assertRaisesRegex(ValueError, "crash"):
            check(bundle)


class CommandLineTests(unittest.TestCase):
    def run_main(self, content, *extra):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "bundle.json"
            path.write_text(content)
            out, err = io.StringIO(), io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                code = module.main(["history-check.py", str(path), "--app-sha", APP,
                                    "--fork-sha", FORK, *extra])
            return code, out.getvalue(), err.getvalue()

    def test_exits_zero_for_a_good_bundle_and_one_for_a_bad_one(self):
        code, out, _ = self.run_main(json.dumps(good()))
        self.assertEqual((code, "accepted" in out), (0, True))
        bundle = copy.deepcopy(good())
        bundle["crash"]["terminated"] = True
        code, _, err = self.run_main(json.dumps(bundle))
        self.assertEqual((code, "rejected" in err), (1, True))

    def test_rejects_unreadable_or_non_finite_json(self):
        for content in ("", "{", '{"memory": {"peak_bytes": NaN}}'):
            with self.subTest(content=content):
                self.assertEqual(self.run_main(content)[0], 1)

    def test_a_missing_file_is_rejected(self):
        err = io.StringIO()
        with contextlib.redirect_stderr(err):
            code = module.main(["history-check.py", "/nonexistent/bundle.json",
                                "--app-sha", APP, "--fork-sha", FORK])
        self.assertEqual(code, 1)

    def test_the_default_fork_is_the_one_the_manifest_pins(self):
        self.assertRegex(module.pinned_fork(), r"^[0-9a-f]{40}$")


if __name__ == "__main__":
    unittest.main()
