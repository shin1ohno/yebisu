"""Which terminal a question comes from, while herdr-core's own view of it is still old."""

from pathlib import Path
import sys
import time
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from yebisu_ask import hold  # noqa: E402

DIALOG = ("Bash command\n\n  ls\n\nDo you want to proceed?\n❯ 1. Yes\n  2. No\n", ["Yes", "No"])


class Conversation:
    closed = 0

    def call(self, method, **params):
        return {"text": "screen"}

    def close(self):
        self.closed += 1


class Place(unittest.TestCase):
    def keeper(self, answers, tool="Bash"):
        """A keeper whose core says `answers` one after another, the last one for good."""
        one = object.__new__(hold.Keeper)
        one.helper, one.tool, one.data = None, tool, {"command": "ls"}
        one.record = type("Record", (), {"asked": True, "poll": lambda self: None})()
        one.over, one.pause, one.asked = lambda: False, time.sleep, 0

        def terminal():
            found = answers[min(one.asked, len(answers) - 1)]
            one.asked += 1
            if isinstance(found, Exception):
                raise found
            return found
        one.terminal, one.in_herdr = terminal, lambda: True
        return one

    def setUp(self):
        self.was = hold.dialog
        hold.dialog = lambda text, tool, data: DIALOG
        self.addCleanup(setattr, hold, "dialog", self.was)

    def test_a_terminal_that_the_core_sees_a_moment_later(self):
        own = Conversation()
        one = self.keeper([None, None, None, ("t1", "default", own)])
        self.assertEqual(one.look_around(), ("t1", "default", *DIALOG))
        self.assertEqual(own.closed, 1)

    def test_an_agent_that_is_not_in_front_is_soon_given_up(self):
        began = time.monotonic()
        self.assertEqual(self.keeper([None]).look_around(), (None, "", "", None))
        self.assertLess(time.monotonic() - began, hold.SCREEN)

    def test_a_core_that_fails_is_asked_once(self):
        one = self.keeper([OSError("gone")])
        self.assertEqual(one.look_around(), (None, "", "", None))
        self.assertEqual(one.asked, 1)

    def test_outside_herdr_nothing_is_waited_for(self):
        one = self.keeper([None])
        one.in_herdr = lambda: False
        began = time.monotonic()
        one.look_around()
        self.assertLess(time.monotonic() - began, 0.5)


if __name__ == "__main__":
    unittest.main()
