"""What the prepared host's own log settles, and deliberate faults in it."""
import json
from pathlib import Path
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts/device_check"))
import host_checks  # noqa: E402
import ingest  # noqa: E402
import inventory  # noqa: E402

KEY = "restrict ecdsa-sha2-nistp256 AAAAown yebisu"


def piece(connection, text):
    return {"utc": 1, "connection": connection, "hex": text.encode().hex()}


def log(pieces, closed=True):
    first = {"connection": 1, "opened": 1, "bytes": 900, "last": 5}
    if closed:
        first.update(closed=9, by="ipad")
    return {"connections": {"x1": [first, {"connection": 2, "opened": 20, "bytes": 900}]},
            "input": pieces}


GOOD = [piece(1, "hello\r"), piece(2, "mik"), piece(2, "an\r")]


class Visit(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.say(log(GOOD))
        self.keys("# hosts\n" + KEY + "\n", KEY + "\n")

    def say(self, told):
        (self.folder / host_checks.LOG).write_text(json.dumps(told))

    def keys(self, known, own):
        (self.folder / host_checks.KEYS).write_text(known)
        (self.folder / host_checks.OWN_KEY).write_text(own)

    def status(self, item):
        settled = {one["item"]: one for one in host_checks.settle(self.folder, ingest.read_mac)}
        self.assertEqual(set(settled), set(host_checks.ITEMS))
        return settled[item]["status"]

    def test_the_key_is_one_that_the_host_was_given(self):
        item = "dc-p11-154/P11-2.2"
        self.assertEqual(self.status(item), "pass")
        # Options and a comment are no part of the key.
        self.keys("ecdsa-sha2-nistp256 AAAAown other", KEY)
        self.assertEqual(self.status(item), "pass")
        self.keys(KEY.replace("AAAAown", "AAAAold"), KEY)
        self.assertEqual(self.status(item), "fail")
        self.keys(KEY, "")
        self.assertEqual(self.status(item), "not_observed")
        self.keys(KEY, KEY)
        self.say({"connections": {"x1": []}, "input": []})
        self.assertEqual(self.status(item), "not_observed")

    def test_only_the_new_word_came_over_the_new_connection(self):
        item = "dc-p5p6/p5-5.3"
        self.assertEqual(self.status(item), "pass")
        for name, pieces, wanted in (
                ("a letter came late", [piece(2, "a"), *GOOD], "fail"),
                ("the letters came together", [GOOD[0], piece(2, "abcmikan\r")], "fail"),
                ("doubled", [*GOOD, piece(2, "mikan\r")], "fail"),
                ("cut", [GOOD[0], piece(2, "mikn\r")], "fail"),
                ("no Return", [GOOD[0], piece(2, "mikan")], "fail"),
                ("the same letters before the loss", [piece(1, "echo abc\r"), *GOOD[1:]], "pass"),
                ("nothing was typed", GOOD[:1], "not_observed")):
            with self.subTest(name):
                self.say(log(pieces))
                self.assertEqual(self.status(item), wanted)
        self.say(log(GOOD, closed=False))
        self.assertEqual(self.status(item), "not_observed")

    def test_a_session_without_a_prepared_host_says_nothing(self):
        (self.folder / host_checks.LOG).unlink()
        self.assertEqual(host_checks.settle(self.folder, ingest.read_mac), [])

    def test_its_items_are_in_the_inventory_and_are_nobody_elses(self):
        known = inventory.items(inventory.load())
        for item in host_checks.ITEMS:
            self.assertIn(item, known)
            self.assertNotIn(item, ingest.mac_checks.ITEMS)


if __name__ == "__main__":
    unittest.main()
