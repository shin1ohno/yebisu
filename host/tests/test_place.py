"""Which terminal a question comes from, while herdr-core's own view of it is still old."""

from pathlib import Path
import sys
import time
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from yebisu_ask import hold  # noqa: E402

DIALOG = ("Bash command\n\n  ls\n\nDo you want to proceed?\n❯ 1. Yes\n  2. No", [(1, "Yes"), (2, "No")])
SCREEN = f"{'─' * 60}\n{DIALOG[0]}\n"


class Conversation:
    closed = 0

    def __init__(self, *screens):
        self.screens = list(screens) or [SCREEN]

    def call(self, method, **params):
        found = self.screens.pop(0) if len(self.screens) > 1 else self.screens[0]
        if isinstance(found, Exception):
            raise found
        return {"text": found}

    def close(self):
        self.closed += 1


class Place(unittest.TestCase):
    def keeper(self, answers, tool="Bash"):
        """A keeper whose core says `answers` one after another, the last one for good."""
        one = object.__new__(hold.Keeper)
        one.helper, one.tool, one.data, one.cwd, one.change = None, tool, {"command": "ls"}, "/", None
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

    def test_a_terminal_that_the_core_sees_a_moment_later(self):
        own = Conversation()
        one = self.keeper([None, None, None, ("t1", "default", own)])
        self.assertEqual(one.look_around(), ("t1", "default", *DIALOG))
        self.assertEqual(own.closed, 1)

    def test_an_agent_that_is_not_in_front_is_soon_given_up(self):
        began = time.monotonic()
        self.assertEqual(self.keeper([None]).look_around(), (None, "", "", None))
        self.assertLess(time.monotonic() - began, hold.SCREEN)

    def test_a_core_that_fails_is_asked_again_while_a_dialog_may_come(self):
        one = self.keeper([OSError("gone")])
        began = time.monotonic()
        self.assertEqual(one.look_around(), (None, "", "", None))
        self.assertLess(time.monotonic() - began, hold.SCREEN + 1)
        broken, whole = Conversation(OSError("late")), Conversation()
        one = self.keeper([OSError("gone"), ("t1", "default", broken), ("t1", "default", whole)])
        self.assertEqual(one.look_around(), ("t1", "default", *DIALOG))
        self.assertEqual((broken.closed, whole.closed), (1, 1))

    def test_a_dialog_read_in_the_middle_of_its_drawing(self):
        """Its last label still has the end of what stood there before, or a label lacks its own end."""
        rule = "Yes, and don't ask again for: npm run *"
        whole = SCREEN.replace("  2. No", f"  2. {rule}\n  3. No")
        half, cut = whole.replace("3. No", "3. Noome/dev/work"), whole.replace("npm run *", "npm run")
        found = self.keeper([("t1", "default", Conversation(SCREEN, half, cut, half, cut, whole))]).look_around()
        self.assertEqual(found[3], [(1, "Yes"), (2, rule), (3, "No")])
        found = self.keeper([("t1", "default", Conversation(half))]).look_around()
        self.assertEqual(found, ("t1", "default", "", None), "rather none than a wrong one")

    def test_labels_up_to_the_edge_of_the_screen_must_stay_longer(self):
        edge = f"{'─' * 30}\n{DIALOG[0]}".replace("  2. No", "  2. Yes, and allow access to /\n  3. No")
        began = time.monotonic()
        self.assertEqual(len(self.keeper([("t1", "default", Conversation(edge))]).look_around()[3]), 3)
        self.assertGreater(time.monotonic() - began, hold.STEADY_LONG)

    def test_outside_herdr_nothing_is_waited_for(self):
        one = self.keeper([None])
        one.in_herdr = lambda: False
        began = time.monotonic()
        one.look_around()
        self.assertLess(time.monotonic() - began, 0.5)


if __name__ == "__main__":
    unittest.main()
