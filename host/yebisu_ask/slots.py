"""The deck's slots: documents yebisu-ask-00 to -63 of the `default` core, each owned through a file lock."""

import fcntl
import os
import time

from .files import CoreError, lock_dir, log

COUNT = 64
VERSION = 2
FINAL = ("received", "applied", "superseded")
ECHOED = ("answer_id", "choice", "from", "shown_digest")


def name_of(number):
    return f"yebisu-ask-{number:02d}"


def lock(core_id, number):
    """The lock of one slot as an open file, or None while its owner lives. It ends with its process."""
    handle = os.open(os.path.join(lock_dir(core_id), f"{number:02d}"), os.O_RDWR | os.O_CREAT | os.O_CLOEXEC, 0o600)
    try:
        fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
        return handle
    except OSError:
        os.close(handle)
        return None


def ours(value):
    return isinstance(value, dict) and value.get("v") == VERSION


def receipt(identity, state, answered=None, why=None):
    """A document without the question: what became of it, and whose answer that was."""
    note = {"v": VERSION, "id": identity, "state": state, "at_ms": int(time.time() * 1000)}
    if isinstance(answered, dict):
        given = answered.get("answer") if isinstance(answered.get("answer"), dict) else answered
        echo = dict(answered, choice=given.get("choice"))
        note.update({key: str(echo[key])[:200] for key in ECHOED if echo.get(key) is not None})
    if why:
        note["why"] = why
    return note


def everything(core):
    """[(number, value, version)] of every slot."""
    replies = core.calls([("doc.get", {"name": name_of(n)}) for n in range(COUNT)])
    return [(n, r["value"], r["version"]) for n, r in enumerate(replies) if not isinstance(r, CoreError)]


def drop_note(core, number):
    """A recommendation goes with its question."""
    note, version = core.get(name_of(number) + "-r")
    if note is not None:
        try:
            core.set(name_of(number) + "-r", None, version)
        except CoreError as error:
            if error.kind != "conflict":
                raise


def sweep(core):
    """Close what a dead owner left: its open question becomes free, its unread answer is reported."""
    for number, value, _ in everything(core):
        if value is None or (ours(value) and value.get("state") in FINAL):
            continue
        held = lock(core.id, number)
        if held is None:
            continue
        try:
            value, version = core.get(name_of(number))  # It may have changed before the lock was taken.
            if ours(value) and value.get("state") in FINAL or value is None:
                continue
            left = receipt(str(value.get("id")), "superseded", value, "gone") if ours(value) and value.get("state") == "answered" else None
            core.set(name_of(number), left, version)
            drop_note(core, number)
            log(f"slot {number} closed: its owner is gone")
        except CoreError as error:
            if error.kind != "conflict":
                raise
        finally:
            os.close(held)


class Slot:
    """A slot this process owns until it lets go."""

    def __init__(self, core, number, held):
        self.core_id, self.number, self.held, self.sure = core.id, number, held, False
        self.name = name_of(number)

    @classmethod
    def take(cls, core, document):
        """Publish in a free slot, else over the oldest final state. None when every slot is in use.
        Not `sure` when no reply came: read the slot on another connection."""
        known = everything(core)
        free = [n for n, value, _ in known if value is None]
        settled = sorted((value.get("at_ms") if isinstance(value.get("at_ms"), int) else 0, n)
                         for n, value, _ in known if ours(value) and value.get("state") in FINAL)
        for number in free + [n for _, n in settled]:
            held = lock(core.id, number)
            if held is None:
                continue
            slot = cls(core, number, held)
            try:
                value, version = core.get(slot.name)
                if value is None or (ours(value) and value.get("state") in FINAL):
                    slot.publish(core, document, version)
                    return slot
            except CoreError as error:
                if error.kind != "conflict":
                    slot.release()
                    raise
            slot.release()
        return None

    def publish(self, core, document, version):
        try:
            core.set(self.name, document, version)
            self.sure = True
        except CoreError as error:
            if error.kind not in ("closed", "timeout"):
                raise  # Refused. Without a reply the question may well be up, and the slot stays ours.

    def release(self):
        os.close(self.held)
