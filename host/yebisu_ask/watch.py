"""`yebisu-ask watch`: one process per user that puts Codex's questions on the deck.

It is a client of Codex's app-server daemon beside Codex's own terminal. The
daemon sends a waiting request to every client that joined the thread, and takes
one answer. Nothing is ever sent for a request but an answer the owner gave.
It also closes the slots of helpers that died.
"""

import fcntl
import hashlib
import json
import os
import select
import signal
import sys
import time

from .appserver import AppServer, Gone, control_socket
from .codex import PlanNote, Request
from .deck import Deck, Ended, Published
from .files import CoreError, log, state_dir
from .question import clean, fit, project_of
from .slots import sweep

RETRY = 5  # Seconds between two looks for a daemon that is not there.
REJOIN = 5  # Seconds a question outlives a broken connection to the same daemon.
UNRESOLVED = 2  # Seconds after Codex took an answer in which a refusal would have shown.
FORGET = 600  # Seconds to follow an answer that Codex says nothing about.
SWEEP = 60
IDLE = 5  # Seconds before a thread without a question is let go; its requests come right after it is joined.


class Ask:
    """One request of the daemon and its card."""

    def __init__(self, request, published):
        self.request, self.published = request, published
        self.open = True  # Whether it waits on the present connection.
        self.lost = None  # When the connection broke.
        self.yes = self.given = self.taken = None  # Our answer, when it was sent, when Codex said it took one.

    def on_item(self):
        """Whether an item of the thread will show what became of the request."""
        return self.request.KINDS.get(self.request.method) in ("command", "change")


class Watch:
    def __init__(self):
        self.deck, self.server, self.asks, self.threads, self.items = Deck(), None, {}, {}, {}
        self.identity, self.tried, self.swept = None, 0, 0
        self.ends, self.ended_at = [], 0  # Final states that are not written yet, and when that was last tried.
        self.stopped, self.wake = False, os.pipe()

    def signals(self):
        def stop(*_):
            self.stopped = True

        for end in self.wake:
            os.set_blocking(end, False)
        signal.set_wakeup_fd(self.wake[1])
        for number in (signal.SIGTERM, signal.SIGINT):
            signal.signal(number, stop)
        signal.signal(signal.SIGHUP, signal.SIG_IGN)
        signal.signal(signal.SIGPIPE, signal.SIG_IGN)

    # Codex.

    def connect(self):
        """Reach the daemon that runs, if one does, and join every thread that waits. Never starts one."""
        if self.server is not None or time.monotonic() - self.tried < (1 if self.asks else RETRY):
            return
        self.tried = time.monotonic()
        path = control_socket()
        if not os.path.exists(path):
            return
        try:
            server = AppServer(path)
        except Gone:
            return
        if server.identity != self.identity:
            self.close(lambda ask: True, "gone")
        self.server, self.identity, self.threads, self.items, self.fetched = server, server.identity, {}, {}, set()
        log("codex daemon joined")
        self.guarded(self.join_waiting)

    def guarded(self, action, *given):
        """Run a step that talks to the daemon. A lost daemon is noted, not raised."""
        try:
            return action(*given)
        except Gone:
            self.lose()
            return None

    def lose(self):
        """The connection broke. A question may come back with the same daemon, and until then takes no answer."""
        if self.server is not None:
            self.server.close()
            log("codex daemon lost")
        self.server = None
        for ask in self.asks.values():
            ask.open, ask.lost = False, ask.lost or time.monotonic()

    def join_waiting(self):
        for thread in self.server.call("thread/loaded/list").get("data", []):
            try:
                about = self.server.call("thread/read", threadId=thread)["thread"]
            except (ValueError, KeyError):
                continue
            if (about.get("status") or {}).get("activeFlags"):
                self.join(thread)
            elif (about.get("status") or {}).get("type") == "idle":
                self.look_for_plan(thread, about)

    def look_for_plan(self, thread, about=None):
        """A turn that ended with a plan leaves Codex's terminal asking whether to carry it out."""
        try:
            last = (self.server.call("thread/items/list", threadId=thread, limit=1, sortDirection="desc").get("data") or [{}])[0]
            if (last.get("item") or {}).get("type") != "plan":
                return
            about = about or self.server.call("thread/read", threadId=thread)["thread"]
        except (ValueError, KeyError, TypeError):
            return
        note = PlanNote(thread, last.get("turnId"), last["item"], str(about.get("cwd") or "/"))
        if note.key not in self.asks:
            self.publish(note, about)

    def join(self, thread):
        """Take part in a thread. The daemon then sends its open requests, each after the item it is about."""
        if thread in self.threads:
            return
        try:
            self.threads[thread] = dict(self.server.call("thread/resume", threadId=thread, excludeTurns=True)["thread"],
                                        joined=time.monotonic())
        except (ValueError, KeyError):
            log("codex thread not joined")

    def leave(self, thread):
        """Let go of a thread that asks nothing more, so that Codex can unload it as if nobody had watched."""
        if self.threads.pop(thread, None) is not None:
            self.items = {key: item for key, item in self.items.items() if key[0] != thread}
            try:
                self.server.call("thread/unsubscribe", threadId=thread)
            except ValueError:
                pass

    def last_words(self, thread):
        try:
            page = self.server.call("thread/items/list", threadId=thread, limit=20, sortDirection="desc")
        except ValueError:
            return ""
        said = [entry["item"].get("text") for entry in page.get("data", []) if entry.get("item", {}).get("type") == "agentMessage"]
        return next((text for text in said if text), "")

    def take_messages(self):
        while self.server is not None:
            messages = self.server.messages()
            if not messages:
                return
            for message in messages:
                self.message(message)

    def message(self, message):
        method, given = message.get("method"), message.get("params") or {}
        thread, item = given.get("threadId"), given.get("item") or {}
        if "id" in message and method:
            try:
                self.request(message)
            except (KeyError, TypeError, AttributeError, ValueError) as error:
                log("codex request not understood", error)  # Codex's own dialog asks it.
        elif method == "thread/status/changed":
            status = given.get("status") or {}
            if status.get("activeFlags"):
                self.join(thread)
            if status.get("type") == "active":
                self.close(lambda ask: ask.request.key == ("plan", thread), "terminal")
            else:
                self.ended(lambda ask: ask.request.thread == thread and ask.request.key != ("plan", thread))
                if status.get("type") == "idle":
                    self.look_for_plan(thread)
        elif method == "thread/closed":
            self.close(lambda ask: ask.request.thread == thread, "gone")
        elif method == "item/started":
            self.items[thread, item.get("id")] = item
        elif method == "item/completed":
            self.items.pop((thread, item.get("id")), None)
            for ask in self.of_call(thread, item.get("id")):
                state = ask.request.outcome(ask.yes, item) if ask.given else "superseded"
                self.settle(ask, state) if state else self.release(ask)
        elif method == "serverRequest/resolved":
            ask = self.asks.get(given.get("requestId"))
            if ask and ask.given:
                ask.taken = time.monotonic()
            elif ask:
                self.settle(ask, "superseded")
        elif method == "turn/completed":
            turn = (given.get("turn") or {}).get("id")
            self.ended(lambda ask: ask.request.thread == thread and ask.request.turn == turn)

    def of_call(self, thread, call):
        return [ask for ask in self.asks.values() if call and (ask.request.thread, ask.request.call) == (thread, call)]

    def request(self, message):
        """A request the daemon waits for. The same one comes again after a reconnect."""
        given = message.get("params") or {}
        about = self.threads.get(given.get("threadId")) or {}
        folder = str(about.get("cwd") or "/")
        this = (given.get("threadId"), given.get("itemId"))
        if message["method"] == "item/fileChange/requestApproval" and not self.item_of(given).get("changes") and this not in self.fetched:
            self.fetched.add(this)  # Once: it makes the daemon send this request again.
            self.fetch_items(given.get("threadId"))
        found = Request.of(message, self.item_of(given), folder)
        if found is None:
            return
        known = self.asks.get(found.key)
        if known and (known.request.thread, known.request.call) == (found.thread, found.call):
            known.open, known.lost, known.given = True, None, None  # It still waits, so an answer sent before was lost.
            return
        self.publish(found, about)

    def item_of(self, given):
        return self.items.get((given.get("threadId"), given.get("itemId"))) or {}

    def fetch_items(self, thread):
        """The items of the running turn. Before 0.180 whoever joins late is not told what began earlier, and a
        file change's request does not say what would change. Joining once more sends the open requests again."""
        try:
            page = self.server.call("thread/resume", threadId=thread, excludeTurns=True,
                                    initialTurnsPage={"limit": 1, "sortDirection": "desc", "itemsView": "full"})["initialTurnsPage"]
            for item in page["data"][0]["items"]:
                self.items.setdefault((thread, item["id"]), item)
        except (ValueError, KeyError, TypeError, IndexError) as error:
            log("codex items not read", error)

    def publish(self, request, about):
        published = self.compose(request, about, str(about.get("cwd") or "/"))
        if published is None:
            return log("codex question too large for the deck")
        self.asks[request.key] = Ask(request, published)

    def compose(self, request, about, folder):
        given = request.params
        name = [str(about.get("name") or about.get("preview") or "")[:80], str(about.get("agentNickname") or "")]
        began = given.get("startedAtMs") or int(time.time() * 1000)
        request.asked["context"] = self.last_words(request.thread)
        parts = [self.identity, request.key, request.thread, request.turn, request.call, given.get("startedAtMs")]
        identity = hashlib.sha256(json.dumps(parts).encode()).hexdigest()[:32]
        card = clean({
            "created_ms": began, "hold_until_ms": None, "host": self.deck.calls.host if self.deck.online() else os.uname().nodename, "agent": "codex",
            "agent_version": str(about.get("cliVersion") or ""), "agent_session": str(request.thread or ""),
            "session_name": " · ".join(part for part in name if part), "session": "", "terminal": None, "dialog_hidden": False,
            "attach": "", "project": project_of(folder), "session_cwd": folder, "cwd": request.cwd,
            "question": request.asked, "choices": [], "terminal_only": request.terminal_only})
        made = []

        def whole(card):
            if card["question"]["truncated"]:
                request.drop_yes()
            card["choices"] = clean(request.choices)
            made[:] = [Published(identity, json.dumps(card, ensure_ascii=False))]
            return made[0].size()

        return made[0] if fit(card, whole) else None

    # The deck.

    def settle(self, ask, state, why="terminal"):
        """This request is over."""
        self.asks = {key: one for key, one in self.asks.items() if one is not ask}
        ask.published.adviser.stop()
        log(f"codex question {state}")
        self.ends.append((ask.published, state, None if state == "applied" else why))
        self.write_ends()

    def write_ends(self):
        """Write what became of questions. Those that a missing core cannot take stay ours until it is back."""
        self.ended_at = time.monotonic()
        for end in list(self.ends):
            for _ in range(3):
                try:
                    if not self.deck.online():
                        return
                    end[0].finish(self.deck.calls, *end[1:])
                    self.ends.remove(end)
                    break
                except CoreError as error:
                    if error.kind != "conflict":
                        self.deck.offline()

    def close(self, which, why):
        for ask in [one for one in self.asks.values() if which(one)]:
            self.settle(ask, "superseded", why)

    def ended(self, which):
        """The turn of these requests is over. An answer that no item tells of stays at `received`: when the terminal
        stops the turn right after a Yes, the change may have been made or not, and nothing says which."""
        for ask in [one for one in self.asks.values() if which(one)]:
            if not ask.given:
                self.settle(ask, "superseded")
            else:
                self.release(ask)

    def still_open(self, ask):
        """The last look before an answer is claimed: only a request open on this very connection takes one."""
        self.guarded(self.take_messages)
        if not ask.open or ask not in self.asks.values():
            raise Ended("superseded", "gone")
        return False

    def look(self, ask):
        """Do what the slot of this question asks for, and give Codex an answer that was claimed."""
        claimed = ask.published.look(self.deck.calls, ask.request.reply, lambda: self.still_open(ask))
        if not claimed:
            return
        reply, words = claimed[0]
        if words is not None:
            try:
                self.server.call("turn/steer", threadId=ask.request.thread, expectedTurnId=ask.request.turn,
                                 input=[{"type": "text", "text": words, "text_elements": []}])
            except ValueError:  # Without its words this No is not the owner's answer: nothing is sent.
                log("codex refused the words, question shown again")
                return ask.published.reopen(self.deck.calls)
        choice = ask.published.answered["answer"]["choice"]
        ask.yes, ask.given = choice in ("accept", "answer"), time.monotonic()
        self.server.send({"id": ask.request.key, "result": reply})

    def tend(self):
        """Go through every question: read its slot, notice answers that Codex took and questions that ended."""
        now = time.monotonic()
        for ask in list(self.asks.values()):
            if ask not in self.asks.values():
                continue
            if ask.lost and now - ask.lost > REJOIN:
                self.settle(ask, "superseded", "gone")
            elif ask.given:
                if ask.taken and now - ask.taken > UNRESOLVED and (ask.yes or not ask.on_item()):
                    self.settle(ask, "applied") if ask.on_item() else self.release(ask)
                elif now - ask.given > FORGET:
                    self.release(ask)
            elif ask.open and self.deck.online():
                try:
                    self.guarded(self.look, ask)
                    if not ask.given:
                        ask.published.advise(self.deck.calls)
                except Ended as end:
                    if ask in self.asks.values():
                        self.settle(ask, end.state, end.why)
                except CoreError as error:
                    if error.kind != "conflict":
                        self.deck.offline()

    def release(self, ask):
        """Codex took an answer and its record cannot say more: `received` stays the last word."""
        self.asks = {key: one for key, one in self.asks.items() if one is not ask}
        if ask.published.slot:
            ask.published.slot.release()
            ask.published.slot = None

    def idle_threads(self):
        busy = {ask.request.thread for ask in self.asks.values()}
        for thread, about in list(self.threads.items()):
            if thread not in busy and time.monotonic() - about["joined"] > IDLE:
                self.leave(thread)

    def pause(self, seconds):
        watched = select.poll()
        for end in (self.wake[0], self.server, self.deck.news):
            if end is not None:
                watched.register(end, select.POLLIN)
        watched.poll(seconds * 1000)

    def run(self):
        self.signals()
        due, looked = True, 0
        while not self.stopped:
            self.connect()
            self.guarded(self.take_messages)
            now = time.monotonic()
            if (due or now - looked > 1) and self.asks:
                self.tend()
                looked = now
            if self.ends and now - self.ended_at > 1:
                self.write_ends()
            if self.server is not None and self.threads:
                self.guarded(self.idle_threads)
            if now - self.swept > SWEEP and self.deck.online():
                self.swept = now
                try:
                    sweep(self.deck.calls)
                except CoreError as error:
                    if error.kind != "conflict":
                        self.deck.offline()
            self.pause(0.25 if self.asks else 1 if self.ends else 2)
            # Read in any case: news left unread would end every pause at once.
            due = self.deck.changed()
        for ask in list(self.asks.values()):
            self.settle(ask, "superseded", "gone")


def lock_path():
    return os.path.join(state_dir(), "watch.lock")


def owner():
    """The process number of the watch that runs, or None."""
    with open(lock_path(), "a+", encoding="utf-8") as held:
        try:
            fcntl.flock(held, fcntl.LOCK_SH | fcntl.LOCK_NB)
            return None
        except OSError:
            held.seek(0)
            text = held.read().strip()
            return int(text) if text.isdigit() else 0


def detach():
    """Go on as a daemon. True in the daemon."""
    if os.fork():
        os.wait()
        return False
    os.setsid()
    if os.fork():
        os._exit(0)
    os.chdir("/")
    blank = os.open(os.devnull, os.O_RDWR)
    for end in (0, 1, 2):
        os.dup2(blank, end)
    return True


def watch(detached):
    """One per user: a second one ends at once."""
    if owner() is not None:
        return 0
    kept = {name: value for name, value in os.environ.items() if not name.startswith("HC_")}
    if detached and len(kept) < len(os.environ):  # herdr-core ends what carries the mark of a terminal together with it.
        os.execve(sys.executable, [sys.executable, "-I", os.path.abspath(sys.argv[0]), "watch", "--detach"], kept)
    if detached and not detach():
        return 0
    held = open(lock_path(), "a+", encoding="utf-8")
    try:
        fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError:
        return 0
    held.truncate(0)
    held.write(str(os.getpid()))
    held.flush()
    try:
        Watch().run()
    except Exception as error:
        log("watch failed", error)
        return 1
    finally:
        sys.stdout.flush()
        held.close()
    return 0
