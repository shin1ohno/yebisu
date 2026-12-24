"""One waiting request of Claude Code: publish its question, wait, and give the answer to that one request.

Two processes. The hook, which Claude Code started, only waits for the keeper's
word, prints it and ends. The keeper is a daemon of its own: it owns the slot,
notices when the hook or its agent is gone, and reports what became of the answer.
"""

import hashlib
import json
import os
import re
import select
import signal
import sys
import time

from .choices import Choices, Refused, dialog, takes_lasting
from .core import Core, default_core
from .files import CoreError, agent_process, foreground_group, log, running
from .question import clean, describe, fit, project_of, read_text
from .record import Record
from .slots import VERSION, Slot, drop_note, receipt, sweep

INPUT_LIMIT = 16 * 1024 * 1024
TIMEOUT = 86400  # The hook's timeout in Claude Code's settings.
HOLD = TIMEOUT - 300
FIRST = 2  # Seconds to get the question onto the deck at all.
SCREEN = 2.5  # Seconds to wait for the agent's dialog.
UNSEEN = 10  # Seconds without a card before a question with a hidden dialog goes back to the terminal.
EVIDENCE = 3600  # Seconds to follow an answer that the agent's record does not show.
SWEEP = 60


class Ended(Exception):
    """The wait is over: with this final state and reason, or None to leave the slot free."""

    def __init__(self, state, why=None):
        super().__init__(state)
        self.state, self.why = state, why


class Keeper:
    def __init__(self, request, agent_pid, out, life):
        """`out` leads to the hook, whose end shows as end-of-file on `life`."""
        self.request, self.agent_pid, self.out, self.life = request, agent_pid, out, life
        self.tool, self.data = str(request.get("tool_name", "")), request.get("tool_input")
        self.data = self.data if isinstance(self.data, dict) else {"input": self.data}
        self.cwd = str(request.get("cwd") or os.getcwd())
        self.helper, self.started = request.get("agent_id"), time.time()
        self.record = Record(request.get("transcript_path"), self.tool, self.data, self.started, self.helper)
        self.id = self.card = self.digest = self.choices = None
        self.calls = self.news = self.slot = self.claim = self.answered = None
        self.seen = time.monotonic()  # When the deck last held this question.
        self.stopped, self.wake = False, os.pipe()

    # Ends.

    def signals(self):
        def stop(*_):
            self.stopped = True

        for end in self.wake:
            os.set_blocking(end, False)
        signal.set_wakeup_fd(self.wake[1])
        for number in (signal.SIGTERM, signal.SIGHUP, signal.SIGINT):
            signal.signal(number, stop)

    def pause(self, seconds, source=None):
        """Wait at most this long; whether `source` has something to read. Notices the end of the hook."""
        watched = select.poll()
        for end in (self.wake[0], self.life, source):
            if end is not None:
                watched.register(end, select.POLLIN)
        ready = dict(watched.poll(max(0, seconds) * 1000))
        if self.life is not None and self.life in ready:
            os.close(self.life)
            self.life = self.out = None
        return source is not None and source.fileno() in ready

    def over(self):
        return self.stopped or self.life is None or not running(self.agent_pid)

    def hand_over(self, text=""):
        """The hook's last word, after which the agent goes on. False when the hook is already gone."""
        self.pause(0)
        out, self.out = self.out, None
        if out is None:
            return False
        try:
            with open(out, "w", encoding="utf-8") as hook_end:
                hook_end.write(text)
            return True
        except OSError:
            return False

    # The question.

    def terminal(self):
        """(address, session, conversation) of the terminal whose foreground program is this agent, else None.
        HC_TERMINAL_ID alone can name another agent's terminal: in tmux, and in background sessions."""
        address, path = os.environ.get("HC_TERMINAL_ID"), os.environ.get("HC_TERMINAL_SOCKET")
        if not address or not path:
            return None
        own = Core(path)
        found = own.call("terminal.get", terminal=address).get("foreground") or {}
        if found.get("pid") is None or found["pid"] != foreground_group(self.agent_pid):
            own.close()
            return None
        session = os.environ.get("HC_SESSION") or os.path.basename(path).rpartition(".sock")[0] or "default"
        return address, session, own

    def look_around(self):
        """(address, session, dialog text, labels), once the dialog is drawn and the call is on record."""
        place, seen, began = None, None, time.monotonic()
        try:
            place = self.terminal()
        except (CoreError, OSError, ValueError, KeyError, TypeError, AttributeError) as error:
            log("terminal not known", error)
        wants = place is not None and not self.helper and self.tool != "AskUserQuestion"
        while not self.over():
            self.record.poll()
            waited = time.monotonic() - began
            try:
                if wants and seen is None:
                    seen = dialog(place[2].call("terminal.read", terminal=place[0])["text"], self.tool, self.data)
            except (CoreError, OSError, ValueError, KeyError, TypeError) as error:
                log("screen not read", error)
                wants = False
            if waited > SCREEN or ((seen or not wants) and (self.record.asked or waited > 0.5)):
                break
            self.pause(0.05)
        if place:
            place[2].close()
        text, labels = seen or ("", None)
        return (place[0], place[1], text, labels) if place else (None, "", "", None)

    def compose(self, core, around):
        """The card as one string, written once. Its digest is that of these bytes."""
        address, session, text, labels = around
        started_in = os.environ.get("CLAUDE_PROJECT_DIR") or self.cwd
        asked = describe(self.tool, self.data, self.cwd, started_in)
        asked["terminal_text"], asked["context"] = text, self.record.said
        name, attach, version = session_record(self.agent_pid)
        named = re.match(r"claude-code_(\d+)-(\d+)-(\d+)_", os.environ.get("AI_AGENT", ""))
        versions = [".".join(named.groups()) if named else "", version, self.record.version]
        card = {
            "created_ms": int(self.started * 1000), "hold_until_ms": int((self.started + HOLD) * 1000), "host": core.host,
            "agent": "claude", "agent_version": next(filter(None, versions), ""), "agent_session": str(self.request.get("session_id") or ""),
            "session_name": name, "session": session, "terminal": address, "dialog_hidden": bool(self.helper),
            "attach": attach, "project": project_of(started_in), "session_cwd": started_in, "cwd": self.cwd,
            "question": asked, "choices": [], "terminal_only": []}
        card, self.id = clean(card), os.urandom(16).hex()
        suggestions = [s for s in self.request.get("permission_suggestions") or [] if isinstance(s, dict)]

        def whole(card):
            self.choices = Choices(card["question"], self.data, labels, suggestions, self.cwd, bool(self.helper), takes_lasting(versions))
            card["choices"], card["terminal_only"] = clean(self.choices.shown), clean(self.choices.terminal_only)
            self.card = json.dumps(card, ensure_ascii=False)
            return json.dumps(self.document(), ensure_ascii=False).encode("utf-8")

        if not fit(card, whole):
            return False
        self.digest = hashlib.sha256(self.card.encode("utf-8")).hexdigest()
        return True

    def document(self):
        return {"v": VERSION, "id": self.id, "state": "open", "card": self.card}

    # The deck.

    def online(self):
        """Two conversations with the core, the listening one first. Never starts a core."""
        if self.calls is None:
            try:
                self.news = default_core()
                self.news.call("events.subscribe")
                self.calls = default_core()
            except (CoreError, OSError, ValueError):
                self.offline()
                return False
            if self.slot and self.slot.core_id != self.calls.id:
                self.slot.release()  # Another core has slots of its own.
                self.slot = None
        return True

    def offline(self):
        for one in (self.calls, self.news):
            if one is not None:
                one.close()
        self.calls = self.news = None

    def news_of_slot(self, seconds):
        """Wait at most this long; whether the slot may hold something new."""
        if self.news is None:
            self.pause(seconds)
            return True
        ready = b"\n" in self.news.buffer or self.pause(seconds, self.news)
        mine = f'"{self.slot.name}"'.encode() if self.slot else b'"doc"'
        try:
            while ready:
                line = self.news.line(0)
                if line is None:
                    return False
                # A heartbeat, every 15 s, also makes sure that no change was missed.
                if (b'"doc"' in line and mine in line) or b'"missed"' in line or b'"heartbeat"' in line:
                    return True
        except CoreError:
            self.offline()
            return True
        return False

    def look(self):
        """Read the slot and do what it asks for. The hook output once an answer is claimed, else None."""
        if self.slot is None:
            self.slot = Slot.take(self.calls, self.document())
            self.seen = time.monotonic() if self.slot else self.seen
            return None
        value, version = self.calls.get(self.slot.name)
        mine = isinstance(value, dict) and value.get("v") == VERSION and value.get("id") == self.id
        state = value.get("state") if mine else None
        if state == "open" and value.get("card") == self.card:
            self.seen = time.monotonic()
        elif state == "answered":
            self.seen = time.monotonic()
            return self.consider(value, version)
        elif state in ("received", "applied") and self.claim and value.get("answer_id") == self.claim[0]:
            return self.claim  # The reply to the claim was lost, the claim was not.
        else:  # Damaged, restored or overwritten: the same question goes back up.
            self.calls.set(self.slot.name, self.document(), version)
            self.seen = time.monotonic()
        return None

    def consider(self, value, version):
        """Claim an answer that fits, before a word of it is given to the agent."""
        self.answered = value
        try:
            if value.get("shown_digest") != self.digest or not isinstance(value.get("answer_id"), str):
                raise Refused("another question was shown")
            output = self.choices.reply(value.get("answer"))
        except (Refused, KeyError, TypeError, AttributeError) as error:
            log("answer refused, question shown again", error)
            self.answered = None
            self.calls.set(self.slot.name, self.document(), version)
            return None
        self.settle()  # The last look before the claim.
        if self.follow_plan():
            return None
        self.claim = (value["answer_id"], output)
        state = "applied" if output is None else "received"
        self.calls.set(self.slot.name, receipt(self.id, state, value), version)
        return self.claim

    def settle(self):
        """End the wait when the request was decided, or nobody can use an answer any more."""
        self.record.poll()
        if self.record.closed():
            raise Ended("superseded", "terminal")
        self.pause(0)
        if self.over():
            raise Ended("superseded", "gone")

    def wait(self):
        """Hold the question until an answer is claimed; its hook output, None for a release."""
        limit, swept, due = time.monotonic() + HOLD, 0, True
        while True:
            self.settle()
            now = time.monotonic()
            if now > limit or (self.helper and now - self.seen > UNSEEN):
                raise Ended(None)
            self.follow_plan()
            if due:
                try:
                    if self.online():
                        claimed = self.look()
                        if claimed:
                            return claimed[1]
                        if now - swept > SWEEP:
                            swept = now
                            sweep(self.calls)
                except CoreError as error:
                    if error.kind != "conflict":
                        log("core away", error)
                        self.offline()
                    self.pause(0.05)
                    continue
                except (OSError, ValueError) as error:
                    log("core not understood", error)
                    self.offline()
            due = self.news_of_slot(0.4) or time.monotonic() - swept > SWEEP

    def follow_plan(self):
        """The plan's file may be edited while its card is up. The new plan is a new question; whether it is."""
        path = self.data.get("planFilePath")
        if self.tool != "ExitPlanMode" or not path:
            return False
        text, _ = read_text(str(path))
        if text is None or text.rstrip("\n") == str(self.data.get("plan", "")).rstrip("\n"):
            return False
        self.data = dict(self.data, plan=text.rstrip("\n"))
        self.finish("superseded", "gone")
        self.answered = self.claim = None
        if not self.online() or not self.compose(self.calls, self.around):
            raise Ended(None)
        return True

    # Settling.

    def finish(self, state, why=None):
        """Write the final state over whatever the slot holds for this question, and let the slot go."""
        for _ in range(20):
            if self.slot is None:
                return
            try:
                if self.online() and self.slot:
                    value, version = self.calls.get(self.slot.name)
                    if isinstance(value, dict) and value.get("id") == self.id:
                        if value.get("state") == "answered":
                            self.answered = value
                        note = receipt(self.id, state, self.answered, why) if state else None
                        self.calls.set(self.slot.name, note, version)
                    drop_note(self.calls, self.slot.number)
                    self.slot.release()
                    self.slot = None
                    return
            except (CoreError, OSError, ValueError) as error:
                if getattr(error, "kind", "") != "conflict":
                    self.offline()
            time.sleep(0.1)

    def drop_note(self):
        try:
            if self.online() and self.slot:
                drop_note(self.calls, self.slot.number)
        except (CoreError, OSError, ValueError) as error:
            log("recommendation not removed", error)

    def deliver(self, output):
        """Give the claimed answer to the agent, then report what its record shows."""
        if output is None:
            self.hand_over()
            return self.drop_note()
        given = time.time()
        words = [output["message"]] if output.get("message") else list(output.get("updatedInput", {}).get("answers", {}).values())
        text = json.dumps({"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": output}})
        if not self.hand_over(text):
            raise Ended("superseded", "gone")
        self.drop_note()
        self.offline()
        end = time.monotonic() + EVIDENCE
        while time.monotonic() < end and not self.stopped:
            alive = running(self.agent_pid)
            self.record.poll()
            found = self.record.verdict(output["behavior"], words, given)
            if found:
                raise Ended(found, None if found == "applied" else "terminal")
            if not alive:
                raise Ended("superseded", "gone")
            self.pause(0.25)

    def run(self):
        self.signals()
        try:
            self.around = self.look_around()
            self.settle()
            with default_core(start=bool(os.environ.get("HC_TERMINAL_ID"))) as core:
                sweep(core)
                if not self.compose(core, self.around):
                    return log("question too large for the deck")
                self.slot = Slot.take(core, self.document())
            if self.slot is None:
                return log("no free slot")
            self.seen = time.monotonic()
            output = self.wait()
            log(f"slot {self.slot.number} answered")
            self.deliver(output)
        except Ended as end:
            log(f"slot {self.slot.number if self.slot else '-'} {end.state} {end.why}")
            self.hand_over()
            self.finish(end.state, end.why)
        finally:
            self.hand_over()
            self.offline()


def session_record(agent_pid):
    """(name, command that attaches to it, version) of the agent's session, as Claude Code notes it for itself."""
    home = os.environ.get("CLAUDE_CONFIG_DIR") or os.path.expanduser("~/.claude")
    text, _ = read_text(os.path.join(home, "sessions", f"{agent_pid}.json"))
    try:
        found = json.loads(text or "{}")
        job = str(found.get("jobId") or "")
        attach = f"claude attach {job}" if found.get("kind") == "bg" and job.replace("-", "").isalnum() else ""
        return str(found.get("name") or ""), attach, str(found.get("version") or "")
    except (ValueError, AttributeError):
        return "", "", ""


def print_word(said):
    """The hook's part: wait for the keeper's word, print it, end. Ends too when nobody reads its output."""
    text, watched = b"", select.poll()
    watched.register(said, select.POLLIN)
    watched.register(1, 0)
    while True:
        ready = dict(watched.poll())
        if said in ready:
            piece = os.read(said, 1 << 16)
            if not piece:
                break
            text += piece
        elif ready.get(1, 0) & (select.POLLHUP | select.POLLERR | select.POLLNVAL):
            return
    if text:
        sys.stdout.buffer.write(text)
        sys.stdout.flush()


def hook():
    """Never raises, never prints but a decision."""
    if os.environ.get("CLAUDE_CODE_ENTRYPOINT", "cli") != "cli":
        return  # `claude -p` and the like: no dialog, no user, and nobody should wait for one.
    try:
        request = json.loads(sys.stdin.buffer.read(INPUT_LIMIT))
        if request.get("hook_event_name") != "PermissionRequest":
            return
        agent_pid = agent_process()
        said, out = os.pipe()
        life, alive = os.pipe()
        child = os.fork()
        if child:
            os.close(out)
            os.close(life)
            os.waitpid(child, 0)
            print_word(said)
            return
    except BaseException as error:  # Whatever it is, the agent's own dialog must remain.
        log("hook failed", error)
        return
    try:
        os.setsid()
        if os.fork():
            os._exit(0)
        os.close(said)
        os.close(alive)
        blank = os.open(os.devnull, os.O_RDWR)
        for end in (0, 1, 2):
            os.dup2(blank, end)
        Keeper(request, agent_pid, out, life).run()
    except BaseException as error:
        log("keeper failed", error)
    os._exit(0)
