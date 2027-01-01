"""One waiting request of Claude Code: publish its question, wait, and give the answer to that one request.

Two processes. The hook, which Claude Code started, only waits for the keeper's
word, prints it and ends. The keeper is a daemon of its own: it owns the slot,
notices when the hook or its agent is gone, and reports what became of the answer.
"""

import json
import os
import re
import select
import signal
import sys
import time

from .choices import Choices, dialog, unfinished
from .core import Core, default_core
from .deck import Deck, Ended, Published
from .files import CoreError, agent_process, foreground_group, log, running
from .question import clean, describe, fit, project_of, read_text
from .record import Record
from .slots import drop_note, sweep
from .versions import takes_lasting

INPUT_LIMIT = 16 * 1024 * 1024
TIMEOUT = 86400  # The hook's timeout in Claude Code's settings.
HOLD = TIMEOUT - 300
SCREEN = 2.5  # Seconds to wait for the agent's dialog.
STEADY, STEADY_LONG = 0.1, 0.6  # Seconds in which a dialog must not change, and one that looks unfinished.
IN_FRONT = 1.5  # Seconds in which herdr-core, which looks about twice a second, sees what runs in a terminal.
UNSEEN = 10  # Seconds without a card before a question with a hidden dialog goes back to the terminal.
EVIDENCE = 3600  # Seconds to follow an answer that the agent's record does not show, or a core that is away.
UNUSED = 10  # Seconds after an answer in which the agent's dialog is gone if it took it.
SWEEP = 60
CHECKED = "YEBISU_ASK_CHECK"  # Names a file in which the hook only notes that it ran.


class Keeper:
    def __init__(self, request, agent_pid, out, life):
        """`out` leads to the hook, whose end shows as end-of-file on `life`."""
        self.request, self.agent_pid, self.out, self.life = request, agent_pid, out, life
        self.tool, self.data = str(request.get("tool_name", "")), request.get("tool_input")
        self.data = self.data if isinstance(self.data, dict) else {"input": self.data}
        self.cwd = str(request.get("cwd") or os.getcwd())
        self.helper, self.started = request.get("agent_id"), time.time()
        self.record = Record(request.get("transcript_path"), self.tool, self.data, self.started, self.helper, self.cwd)
        self.deck, self.question, self.choices, self.around, self.host = Deck(), None, None, None, ""
        self.stopped, self.wake, self.given, self.change = False, os.pipe(), False, None
        self.stray = self.check_plan()

    def check_plan(self):
        """A plan's file must hold the plan. Some versions pass on a path that the model made up, and what is
        in that file is none of the deck's business. The path then only shows on the card."""
        path = self.data.get("planFilePath")
        if self.tool != "ExitPlanMode" or path is None:
            return None
        plan = str(self.data.get("plan", "")).rstrip("\n")
        text, _ = read_text(str(path))
        if plan and text is not None and text.rstrip("\n") == plan:
            return None
        self.data = {key: value for key, value in self.data.items() if key != "planFilePath"}
        return str(path)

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
            self.given = bool(text)
            return True
        except OSError:
            return False

    # The question.

    def in_herdr(self):
        return bool(os.environ.get("HC_TERMINAL_ID") and os.environ.get("HC_TERMINAL_SOCKET"))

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
        asks_here = self.in_herdr() and not self.helper and self.tool != "AskUserQuestion"
        if asks_here and self.tool in ("Write", "Edit", "MultiEdit", "NotebookEdit"):
            self.change = next(iter(describe(self.tool, self.data, self.cwd, self.cwd)["files"]), None)
        place, seen, before, began, hope, failed = None, None, (None, 0), time.monotonic(), self.in_herdr(), False
        while not self.over():
            self.record.poll()
            waited = time.monotonic() - began
            try:
                if place is None and hope:
                    place = self.terminal()
                if place and asks_here and seen is None:
                    seen, before = self.read_dialog(place, before)
            except (CoreError, OSError, ValueError, KeyError, TypeError, AttributeError) as error:
                if not failed:
                    log("terminal not read", error)
                if place:
                    place[2].close()  # A late reply would be taken for that of the next call.
                place, failed = None, True
            hope = self.in_herdr() and place is None and waited < (SCREEN if failed else IN_FRONT)
            if waited > SCREEN or ((seen or not (place and asks_here)) and not hope and (self.record.asked or waited > 0.5)):
                break
            self.pause(0.05)
        if place:
            place[2].close()
        text, labels = seen or ("", None)
        return (place[0], place[1], text, labels) if place else (None, "", "", None)

    def read_dialog(self, place, before):
        """(this call's dialog or None, what the next look needs). The same dialog must be there twice: the screen can be
        read in the middle of a drawing, and right after the terminal became narrower labels lack their ends."""
        screen = place[2].call("terminal.read", terminal=place[0])["text"]
        found, now = dialog(screen, self.tool, self.data, self.cwd, self.change), time.monotonic()
        if found is None or found != before[0]:
            return None, (found, now)
        return found if now - before[1] > (STEADY_LONG if unfinished(screen, found[1]) else STEADY) else None, before

    def compose(self):
        """The question as it goes on the deck. False when it cannot be made small enough."""
        address, session, text, labels = self.around
        started_in = os.environ.get("CLAUDE_PROJECT_DIR") or self.cwd
        asked = describe(self.tool, self.data, self.cwd, started_in)
        if self.stray is not None:
            asked["extra"].append(["planFilePath, which does not hold this plan", self.stray])
        asked["terminal_text"], asked["context"] = text, self.record.said
        name, attach, version = session_record(self.agent_pid)
        named = re.match(r"claude-code_(\d+)-(\d+)-(\d+)_", os.environ.get("AI_AGENT", ""))
        versions = [".".join(named.groups()) if named else "", version, self.record.version]
        card = {
            "created_ms": int(self.started * 1000), "hold_until_ms": int((self.started + HOLD) * 1000), "host": self.host,
            "agent": "claude", "agent_version": next(filter(None, versions), ""), "agent_session": str(self.request.get("session_id") or ""),
            "session_name": name, "session": session, "terminal": address, "dialog_hidden": bool(self.helper),
            "attach": attach, "project": project_of(started_in), "session_cwd": started_in, "cwd": self.cwd,
            "question": asked, "choices": [], "terminal_only": []}
        card, identity = clean(card), os.urandom(16).hex()
        suggestions = [s for s in self.request.get("permission_suggestions") or [] if isinstance(s, dict)]

        def whole(card):
            self.choices = Choices(card["question"], self.data, labels, suggestions, self.cwd, bool(self.helper), takes_lasting(versions))
            card["choices"], card["terminal_only"] = clean(self.choices.shown), clean(self.choices.terminal_only)
            self.question = Published(identity, json.dumps(card, ensure_ascii=False))
            return self.question.size()

        return fit(card, whole)

    # The deck.

    def settle(self):
        """End the wait when the request was decided, or nobody can use an answer any more.
        True when the question has become another one."""
        self.record.poll()
        if self.record.closed():
            raise Ended("superseded", "terminal")
        self.pause(0)
        if self.over():
            raise Ended("superseded", "gone")
        return self.follow_plan()

    def publish(self):
        """Put the question on the deck. A core that is away is asked again for as long as the dialog waits, and started
        at most once. Only an agent outside Herdr with a hidden dialog does not wait for a core that is not there.
        False when the deck cannot take the question."""
        began, again, away = time.monotonic(), False, ("unreachable", "no hc", "not started")
        while True:
            try:
                with default_core(start=not again and bool(os.environ.get("HC_TERMINAL_ID"))) as core:
                    sweep(core)
                    self.host = core.host
                    if again and not self.around[2]:
                        self.around = self.look_around()  # The terminal was as much out of reach as the deck.
                    if not self.compose():
                        log("question too large for the deck")
                        return False
                    self.question.look(core, None, None)
                    if self.question.slot is None:
                        log("no free slot")
                    return self.question.slot is not None
            except CoreError as error:
                if self.question and self.question.slot:
                    return True  # Written, but without a reply: `wait` reads it.
                if error.kind not in ("timeout", "closed", *away):
                    raise
                if self.helper and not again and error.kind in away and not self.in_herdr():
                    raise
                if not again:
                    log("question not up yet", error)
            again = True
            self.pause(0.4 if time.monotonic() - began < 60 else 2)
            self.settle()
            if self.helper and time.monotonic() - began > UNSEEN:
                raise Ended(None)

    def wait(self):
        """Hold the question until an answer is claimed; its hook output, None for a release."""
        limit, swept, due = time.monotonic() + HOLD, 0, True
        while True:
            due = self.settle() or due
            now = time.monotonic()
            # Not every clock counts the time a computer sleeps.
            last = now > limit or time.time() > self.started + HOLD
            if due or last or (self.helper and now - self.question.seen > UNSEEN / 3):
                due = False
                try:
                    if self.deck.online():
                        claimed = self.question.look(self.deck.calls, self.choices.reply, self.settle)
                        if claimed:
                            return claimed[0]
                        self.question.advise(self.deck.calls)
                        if now - swept > SWEEP:
                            swept = now
                            sweep(self.deck.calls)
                except CoreError as error:
                    due = True
                    if error.kind != "conflict":
                        log("core away", error)
                        self.deck.offline()
                except (OSError, ValueError) as error:
                    log("core not understood", error)
                    self.deck.offline()
            if last or (self.helper and time.monotonic() - self.question.seen > UNSEEN):
                raise Ended(None)
            self.pause(0.05 if due else 0.4, self.deck.news)
            due = due or self.deck.changed() or time.monotonic() - swept > SWEEP or self.question.adviser.busy()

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
        slot = self.question.slot if self.question else None
        fits = self.compose()
        self.question.slot = slot  # Not let go when the core is away: the new plan then goes over the old one.
        if not fits:
            raise Ended(None)
        return True

    # Settling.

    def finish(self, state, why=None, patience=2):
        """Write what became of the question. A core that is away for longer learns it from the free lock."""
        began = time.monotonic()
        while self.question is not None and self.question.slot is not None:
            try:
                if self.deck.online():
                    return self.question.finish(self.deck.calls, state, why)
            except (CoreError, OSError, ValueError) as error:
                if getattr(error, "kind", "") != "conflict":
                    self.deck.offline()
            waited = time.monotonic() - began
            if waited > 2 and (self.stopped or waited > patience):
                return
            time.sleep(0.1 if waited < 2 else 1)

    def drop_note(self):
        try:
            if self.deck.online() and self.question.slot:
                drop_note(self.deck.calls, self.question.slot.number)
        except (CoreError, OSError, ValueError) as error:
            log("recommendation not removed", error)

    def deliver(self, output):
        """Give the claimed answer to the agent, then report what its record shows."""
        if output is None:
            self.hand_over()
            return self.drop_note()
        given = time.time()
        answers = output.get("updatedInput", {}).get("answers", {})  # The call's result repeats them, each with its question.
        words = [output["message"]] if output.get("message") else [f'"{ask}"="{answer}"' for ask, answer in answers.items()]
        lasting = any(update.get("mode") != "default" for update in output.get("updatedPermissions", []))
        text = json.dumps({"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": output}})
        if not self.hand_over(text + "\n"):
            raise Ended("superseded", "gone")
        self.drop_note()
        self.deck.offline()
        began = time.monotonic()
        checks = [began + UNUSED * n for n in (1, 2, 6)]
        while time.monotonic() < began + EVIDENCE and not self.stopped:
            alive = running(self.agent_pid)
            self.record.poll()
            found = self.record.verdict(output["behavior"], words, given, lasting)
            if found:
                raise Ended(found, None if found == "applied" else "terminal")
            if not alive:
                raise Ended("superseded", "gone")
            if checks and time.monotonic() > checks[0]:
                checks.pop(0)
                if len(self.record.matching()) == 1 and not self.record.since(given) and self.still_on_screen():
                    raise Ended("superseded", "unused")
            self.pause(0.25)

    def still_on_screen(self):
        """Whether the terminal still shows the dialog of this very call. Some calls take no answer from a hook."""
        if self.helper or self.tool in ("AskUserQuestion", "ExitPlanMode") or not self.around[2]:
            return False
        place = None
        try:
            place = self.terminal()
            screen = place and place[2].call("terminal.read", terminal=place[0])["text"]
            return bool(screen and dialog(screen, self.tool, self.data, self.cwd, self.change))
        except (CoreError, OSError, ValueError, KeyError, TypeError, AttributeError) as error:
            log("screen not read", error)
            return False
        finally:
            if place:
                place[2].close()

    def run(self):
        self.signals()
        try:
            self.around = self.look_around()
            self.settle()
            if not self.publish():
                return
            output = self.wait()
            log(f"slot {self.question.slot.number} answered")
            self.deliver(output)
        except Ended as end:
            log(f"slot {self.question.slot.number if self.question and self.question.slot else '-'} {end.state} {end.why}")
            self.hand_over()
            self.finish(end.state, end.why, EVIDENCE)
        except Exception as error:
            log("keeper failed", error)
            self.hand_over()
            if self.question and not self.question.claim:
                self.finish(None, None, EVIDENCE)
            elif not self.given:
                self.finish("superseded", "gone", EVIDENCE)
        finally:
            self.hand_over()
            self.deck.offline()


def session_record(agent_pid):
    """(name, command that attaches to it, version) of the agent's session, as Claude Code notes it for itself."""
    home = os.environ.get("CLAUDE_CONFIG_DIR") or os.path.expanduser("~/.claude")
    text, _ = read_text(os.path.join(home, "sessions", f"{agent_pid}.json"))
    try:
        found = json.loads(text or "{}")
        job = str(found.get("jobId") or "")
        attach = f"claude attach {job}" if found.get("kind") == "bg" and job.replace("-", "").isalnum() else ""
        return str(found.get("name") or ""), attach, str(found.get("version") or "")
    except (ValueError, AttributeError, RecursionError):
        return "", "", ""


def print_word(said):
    """The hook's part: wait for the keeper's word, print it, end. Ends too when nobody reads its output."""
    text, watched, reader = b"", select.poll(), select.poll()
    watched.register(said, select.POLLIN)
    reader.register(1, select.POLLOUT)  # macOS reports a hang-up only beside something else that is asked for.
    while True:
        if watched.poll(1000):
            piece = os.read(said, 1 << 16)
            if not piece:
                break
            text += piece
        elif any(state & (select.POLLHUP | select.POLLERR | select.POLLNVAL) for _, state in reader.poll(0)):
            return
    if text.endswith(b"\n"):  # Else the keeper died in the middle of it.
        sys.stdout.buffer.write(text)
        sys.stdout.flush()


def hook():
    """Never raises, never prints but a decision."""
    if os.environ.get(CHECKED):  # `install` looks whether Claude Code runs this hook at all.
        with open(os.environ[CHECKED], "a", encoding="utf-8") as seen:
            seen.write("ran\n")
        return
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
