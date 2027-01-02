"""Deliberate breaks and the intake of device results."""
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "device_check"))
import breaks  # noqa: E402
import ingest  # noqa: E402


class Judge(unittest.TestCase):
    def test_every_named_test_must_run_and_fail(self):
        self.assertEqual(breaks.judge(["a", "b"], True, {"a": "FAILED", "b": "FAILED"}), (True, ""))
        self.assertEqual(breaks.judge(["a", "b"], True, {"a": "FAILED", "b": "ok"}), (False, "still pass: b"))
        self.assertEqual(breaks.judge(["a", "b"], True, {"a": "FAILED"}), (False, "did not run: b"))
        self.assertEqual(breaks.judge(["a"], True, {"a": "ignored"}), (False, "still pass: a"))

    def test_a_break_that_does_not_compile_proves_nothing(self):
        self.assertEqual(breaks.judge(["a"], False, {}), (False, "the break does not compile"))

    def test_results_are_read_from_cargo(self):
        output = "Running unittests src/main.rs\ntest x::y ... ok\ntest z - should panic ... FAILED\n"
        self.assertEqual(dict(breaks.RESULT.findall(output)), {"x::y": "ok", "z": "FAILED"})


class Anchors(unittest.TestCase):
    def test_the_old_text_must_occur_once(self):
        with tempfile.TemporaryDirectory() as folder:
            (Path(folder) / "a.rs").write_text("one two two", encoding="utf-8")
            at = lambda old: breaks.anchor({"id": "i", "file": "a.rs", "old": old}, Path(folder))
            self.assertIsNone(at("one"))
            self.assertIn("2 times", at("two"))
            self.assertIn("0 times", at("three"))

    def test_shards_keep_a_file_together_and_lose_nothing(self):
        many = [{"id": f"{file}{n}", "file": file} for file, count in (("a", 5), ("b", 3), ("c", 1)) for n in range(count)]
        parts = [breaks.shard(many, f"{k}/3") for k in (1, 2, 3)]
        self.assertEqual(sorted(one["id"] for part in parts for one in part), sorted(one["id"] for one in many))
        self.assertEqual([{one["file"] for one in part} for part in parts], [{"a"}, {"b"}, {"c"}])

    def test_the_shipped_breaks_apply(self):
        self.assertEqual([why for why in map(breaks.anchor, breaks.load()) if why], [])


def results(**build):
    return {"build": {"environment": "device", "commit": "a" * 40, "model": "iPad16,6", "os": "27.2", **build},
            "session": "20261225T100000Z", "catalog": "1", "finished": True, "hands": False, "left": True,
            "claims": [], "items": [{"item": "x", "status": "pass"}], "events": ["not kept"]}


class Intake(unittest.TestCase):
    def check(self, value, known=("x",), exists=True):
        return ingest.check(value, known, lambda commit: exists)

    def test_device_results_are_kept_without_the_record(self):
        self.assertNotIn("events", self.check(results()))

    def test_a_session_is_kept_under_its_start_also_before_it_is_finished(self):
        for finished in (True, False):
            kept = self.check({**results(), "finished": finished})
            self.assertEqual((kept["date"], kept["finished"]), ("2026-12-25T10:00:00Z", finished))
            self.assertEqual(ingest.file_name(kept), "20261225T100000Z-aaaaaaa.json")
        with self.assertRaises(ingest.IngestError):
            self.check({**results(), "session": "../20261225T100000Z"})

    def test_what_proves_nothing_is_refused(self):
        for value, known, exists in ((results(environment="simulator"), ("x",), True), (results(environment="browser"), ("x",), True),
                                     (results(commit="a" * 40 + "-dirty"), ("x",), True), (results(), ("x",), False),
                                     (results(), ("y",), True), (results(model="Somebody's iPad"), ("x",), True)):
            with self.assertRaises(ingest.IngestError):
                self.check(value, known, exists)


if __name__ == "__main__":
    unittest.main()
