"""Questions on the deck: the way to the core, and one question in its slot for as long as it waits."""

import hashlib
import json
import time

from .choices import Refused
from .core import default_core
from .files import CoreError, log
from .recommend import Adviser
from .slots import VERSION, Slot, drop_note, receipt


class Ended(Exception):
    """A question is over: with this final state and reason, or None to leave its slot free."""

    def __init__(self, state, why=None):
        super().__init__(state)
        self.state, self.why = state, why


class Deck:
    """Two conversations with the `default` core, the listening one first. Never starts a core."""

    def __init__(self):
        self.calls = self.news = None

    def online(self):
        if self.calls is None:
            try:
                self.news = default_core()
                self.news.call("events.subscribe")
                self.calls = default_core()
            except (CoreError, OSError, ValueError):
                self.offline()
                return False
        return True

    def offline(self):
        for one in (self.calls, self.news):
            if one is not None:
                one.close()
        self.calls = self.news = None

    def changed(self):
        """Whether the lines that have come so far tell of a change on the deck. Does not wait."""
        if self.news is None:
            return True
        found = False
        try:
            while True:
                line = self.news.line(0)
                if line is None:
                    return found
                # A heartbeat, every 15 s, also makes sure that no change was missed.
                found |= b'"yebisu-ask-' in line or b'"missed"' in line or b'"heartbeat"' in line
        except CoreError:
            self.offline()
            return True


class Published:
    """One question: its card, written once as a string, and the slot that holds it."""

    def __init__(self, identity, card):
        self.id, self.card = identity, card
        self.digest = hashlib.sha256(card.encode("utf-8")).hexdigest()
        self.slot = self.claim = self.answered = None
        self.seen = time.monotonic()  # When the deck last held this question.
        self.adviser = Adviser(json.loads(card), identity, self.digest)

    def advise(self, core):
        """Put a recommendation beside the question while it is still open."""
        note = self.adviser.step()
        if note is None or self.slot is None or self.slot.core_id != core.id:
            return
        value, _ = core.get(self.slot.name)
        if isinstance(value, dict) and (value.get("state"), value.get("id")) == ("open", self.id):
            _, version = core.get(self.slot.name + "-r")
            core.set(self.slot.name + "-r", note, version)

    def document(self):
        return {"v": VERSION, "id": self.id, "state": "open", "card": self.card}

    def size(self):
        return len(json.dumps(self.document(), ensure_ascii=False).encode("utf-8"))

    def look(self, core, reply, settle):
        """Read the slot and do what it asks for. The answer's output in a tuple once it is claimed, else None.

        `reply(answer)` makes the output, or None for a release, and raises Refused when the answer does not fit.
        `settle()` is the last look at the agent before the claim: it raises Ended, or says that the question changed."""
        if self.slot and self.slot.core_id != core.id:
            self.slot.release()  # Another core has slots of its own.
            self.slot = None
        if self.slot is None:
            self.slot = Slot.take(core, self.document())
            self.seen = time.monotonic() if self.slot else self.seen
            if self.slot and not self.slot.sure:
                raise CoreError("timeout")  # Its reply may still come: this conversation cannot go on.
            return None
        value, version = core.get(self.slot.name)
        mine = isinstance(value, dict) and value.get("v") == VERSION and value.get("id") == self.id
        state = value.get("state") if mine else None
        if state in ("received", "applied") and self.claim and value.get("answer_id") == self.claim[0]:
            return self.claim[1:]  # The reply to the claim was lost, the claim was not.
        if state == "answered":
            self.seen = time.monotonic()
            return self.consider(core, value, version, reply, settle)
        if state != "open" or value.get("card") != self.card:  # Damaged, restored or overwritten.
            core.set(self.slot.name, self.document(), version)
        self.seen = time.monotonic()
        return None

    def consider(self, core, value, version, reply, settle):
        """Claim an answer that fits, before a word of it is given to the agent."""
        try:
            if value.get("shown_digest") != self.digest or not isinstance(value.get("answer_id"), str):
                raise Refused("another question was shown")
            output = reply(value.get("answer"))
        except (Refused, KeyError, TypeError, AttributeError) as error:
            log("answer refused, question shown again", error)
            core.set(self.slot.name, self.document(), version)
            return None
        self.answered = value
        if settle():
            return None
        self.adviser.stop()
        self.claim = (value["answer_id"], output)
        core.set(self.slot.name, receipt(self.id, "applied" if output is None else "received", value), version)
        return self.claim[1:]

    def reopen(self, core):
        """The claimed answer could not be given: the same question again."""
        self.claim = self.answered = None
        value, version = core.get(self.slot.name)
        if isinstance(value, dict) and value.get("id") == self.id:
            core.set(self.slot.name, self.document(), version)

    def finish(self, core, state, why=None):
        """Write the final state over whatever the slot holds for this question, and let the slot go."""
        self.adviser.stop()
        if self.slot is None:
            return
        if self.slot.core_id == core.id:
            value, version = core.get(self.slot.name)
            if isinstance(value, dict) and value.get("id") == self.id:
                if value.get("state") == "answered":
                    self.answered = value
                if state is None and value.get("state") in ("answered", "received"):
                    state, why = "superseded", "unused"  # The owner learns that this answer did nothing.
                core.set(self.slot.name, receipt(self.id, state, self.answered, why) if state else None, version)
            drop_note(core, self.slot.number)
        self.slot.release()
        self.slot = None
