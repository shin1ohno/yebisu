"""The whole hook while herdr-core stands still, goes away or loses its replies."""

import os
from pathlib import Path
import shutil
import signal
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))

from hold_case import HoldCase  # noqa: E402
from support import real_locks  # noqa: E402


class Claims(HoldCase):
    def test_an_answer_taken_back_is_not_given(self):
        """The keeper stands still while the owner writes and takes back; then the slot holds the question again."""
        hook = self.hook()
        card = self.card()
        keeper = next(pid for pid in self.keepers() if pid != hook.pid)
        os.kill(keeper, signal.SIGSTOP)
        version = self.answer(card)
        self.assertTrue(self.core.set(card[0], card[1], version))
        os.kill(keeper, signal.SIGCONT)
        time.sleep(1)
        self.assertIsNone(hook.poll())
        again = self.card()
        self.assertEqual(again[1], card[1])
        self.answer(again, "tell", text="second")
        self.assertIn("second", self.output(hook)["message"])

    def test_a_lost_reply_to_the_claim(self):
        hook = self.hook()
        card = self.card()
        self.core.lose_reply_to = "received"
        self.answer(card)
        self.assertEqual(self.output(hook), {"behavior": "allow"})
        self.assertIsNone(self.core.lose_reply_to)

    def test_a_lost_reply_to_the_question_itself(self):
        """It is up, so its keeper must stay with it, and there must be no second one."""
        for late in (False, True):
            if late:
                self.core.late = ("doc.set", 2.5)
            else:
                self.core.lose_reply_to = "open"
            hook = self.hook()
            card = self.card()
            time.sleep(4)
            self.assertEqual([n for n in self.core.documents if self.core.get(n)[0]], ["yebisu-ask-00"])
            self.answer((card[0], *self.core.get(card[0])))
            self.assertEqual(self.output(hook), {"behavior": "allow"}, late)
            self.record(type="call-started", toolUseId="u1")
            hook.wait()
            for pid in self.keepers():
                os.kill(pid, signal.SIGTERM)
            self.until(lambda: not self.keepers(), "the keeper to end")
            self.core.documents.clear()

    def test_a_core_that_stands_still_at_the_first_question(self):
        self.core.late = ("doc.get", 2.5)
        hook = self.hook()
        self.answer(self.card())
        self.assertEqual(self.output(hook), {"behavior": "allow"})

    def test_a_core_that_refuses_the_question_leaves_it_in_the_terminal(self):
        self.core.refuse = "internal"
        self.assertIsNone(self.output(self.hook()))
        self.assertLess(self.log().count("\n"), 5)

    def test_the_core_goes_away_with_the_answer_and_comes_back(self):
        hook = self.hook()
        card = self.card()
        self.core.stop()
        self.answer(card)
        time.sleep(1.5)
        self.assertIsNone(hook.poll())
        self.core.start()
        self.assertEqual(self.output(hook), {"behavior": "allow"})

    def test_restored_documents_and_another_core(self):
        hook = self.hook()
        card = self.card()
        self.core.documents.clear()
        self.core.set("yebisu-ask-00", {"v": 2, "id": "older", "state": "applied", "at_ms": 1}, 0)
        self.assertEqual(self.card(other_than="older")[1], card[1])
        self.core.stop()
        self.core.documents.clear()
        self.core.identity += "-new"
        self.addCleanup(shutil.rmtree, real_locks() / self.core.identity, True)
        self.core.start()
        self.answer(self.card())
        self.assertEqual(self.output(hook), {"behavior": "allow"})

    def test_a_hidden_dialog_goes_back_when_the_deck_is_gone(self):
        seen, hidden = self.hook(), self.hook(more={"agent_id": "a7"})
        self.card(1)
        self.core.stop()
        self.assertIsNone(self.output(hidden, 16))
        self.assertIsNone(seen.poll(), "a dialog on the screen can wait")
        self.core.start()

    def test_a_hidden_dialog_stays_on_a_deck_that_nobody_touches(self):
        hook = self.hook(more={"agent_id": "a7"})
        card = self.card()
        time.sleep(17)
        self.assertIsNone(hook.poll())
        self.assertEqual(self.core.get(card[0]), card[1:])
        self.answer(card)
        self.assertEqual(self.output(hook), {"behavior": "allow"})

    def test_an_answer_written_while_the_keeper_stood_still_is_given(self):
        hook = self.hook(more={"agent_id": "a7"})
        card = self.card()
        keeper = next(pid for pid in self.keepers() if pid != hook.pid)
        os.kill(keeper, signal.SIGSTOP)
        self.answer(card)
        time.sleep(11)
        os.kill(keeper, signal.SIGCONT)
        self.assertEqual(self.output(hook), {"behavior": "allow"})

    def test_an_answer_that_came_to_nothing_is_reported(self):
        """The claim is written, the core is gone before it can say so, and the hidden dialog cannot wait."""
        hook = self.hook(more={"agent_id": "a7"})
        card = self.card()
        self.core.lose_reply_to = "received"
        self.core.stop_at_loss = True
        self.answer(card)
        self.assertIsNone(self.output(hook, 16))
        time.sleep(3)
        self.core.start()
        found = self.card(state="superseded")[1]
        self.assertEqual((found["why"], found["answer_id"]), ("unused", "a1"))
