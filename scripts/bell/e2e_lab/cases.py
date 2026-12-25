"""The scenarios. Each asks real questions through Claude Code and checks what
the agent really received."""

from __future__ import annotations

import json
import random
import signal
import threading
import time
from typing import Any

from .host import Claude, Failed, Host, is_dialog
from .model import tool_id
from .phone import Pick, choose
from .questions import Question, Way, bash, edit, multi, plan, read, same_command, several, single, write
from .terminal import Terminal

Json = dict[str, Any]
Asked = tuple[Question, str]  # a question and the name of the way that answers it
BY_ENTER = "enter"
# Claude Code ignores keys for about the first 150 ms of a dialog, and the screen
# is seen with a delay. An earlier Enter would be no answer at all.
KEYS_IGNORED = 0.35


class Trial:
    """Runs the cases on one host and keeps a row per question."""

    def __init__(self, host: Host, seed: int):
        self.host, self.random = host, random.Random(seed)
        self.rows: list[Json] = []
        self.late: list[Json] = []
        self.checks: list[Json] = []
        self.used: set[str] = set()
        self.number = 0

    # --- what the cases are made of --------------------------------------------------------------
    def next(self) -> int:
        self.number += 1
        return self.number

    def check(self, case: str, what: str, fine: Any, seen: str = "") -> None:
        self.checks.append({"case": case, "what": what, "fine": bool(fine), "seen": "" if fine else seen[-1500:]})
        self.host.note(ev="check", **self.checks[-1])

    def script(self, agent: Claude, asked: list[Asked]) -> list[str]:
        """One turn with these questions; the tool ids in order."""
        name, steps, ids = f"{agent.name}-{self.next()}", [], []
        for question, _ in asked:
            steps += question.before
            ids.append(tool_id(name, len(steps)))
            steps.append(question.ask)
        agent.play(name, *steps)
        self.turn = name
        return ids

    def card(self, question: Question, place: str | None = None, timeout: float = 10.0) -> Json | None:
        fits = lambda card: (card["question"] not in self.used and question.fits(card)
                             and place in (None, card["place"]))
        shown = self.host.phone.wait_card(fits, timeout)
        if shown:
            self.used.add(shown["card"]["question"])
        return shown

    def watch(self, case: str, agent: Claude, asked: Asked, ident: str, first: bool) -> tuple[Json, Json | None]:
        """Waits until the question is on both screens and starts its row."""
        question, name = asked
        row = {"case": case, "kind": question.kind, "way": name, "id": ident, "first": first,
               "by": "terminal" if name == BY_ENTER else "device"}
        row["sent"] = self.host.model.wait_sent(ident, 20)
        row["drawn"] = agent.wait_dialog(question.marker)
        if not row["drawn"]:
            self.check(case, f"the terminal shows the dialog of {question.kind}", False, agent.screen())
        shown = self.card(question, agent.folder.name)
        row["pushed"], row["question"] = (shown["t"], shown["card"]["question"]) if shown else (None, None)
        return row, shown

    def settle(self, row: Json, way: Way, verdict: Json | None) -> Json:
        """Waits for the tool result, which decides whether the answer was right."""
        if verdict:
            row |= {"pressed": verdict["sent"], "told": verdict["told"], "verdict": verdict["result"],
                    "detail": verdict["detail"]}
        result = self.host.model.wait_result(row["id"], 15)
        row["resumed"] = result["t"] if result else None
        row["right"] = bool(result) and way.is_right(result["text"])
        if result and not row["right"]:
            row["got"] = result["text"][:300]
        self.rows.append(row)
        self.host.note(ev="question", t=row["sent"], **{k: v for k, v in row.items() if k != "sent"})
        return row

    def answer(self, case: str, agent: Claude, asked: Asked, ident: str, first: bool) -> tuple[Json, Json | None]:
        question, name = asked
        row, shown = self.watch(case, agent, asked, ident, first)
        time.sleep(self.random.uniform(0.05, 0.35))
        if name == BY_ENTER:
            assert question.enter is not None
            time.sleep(KEYS_IGNORED)
            row["pressed"] = agent.keys("enter")
            return self.settle(row, question.enter, None), shown
        if not shown:
            raise Failed(f"{case}: no notice for {question.kind}; the screen:\n{agent.screen()}")
        way = question.ways[name]
        return self.settle(row, way, self.host.phone.press(shown["card"], way.pick)), shown

    def turn_of(self, case: str, agent: Claude, asked: list[Asked]) -> None:
        ids = self.script(agent, asked)
        for at, (one, ident) in enumerate(zip(asked, ids)):
            self.answer(case, agent, one, ident, first=at == 0)
        agent.wait_finished(self.turn)

    def press_late(self, case: str, card: Json, pick: Pick, wanted: str) -> None:
        """Answers a question that is over. It must be refused with the reason, or
        called lost: then the program had not heard of the terminal's answer yet."""
        verdict = self.host.phone.press(card, pick)
        said = verdict["result"], verdict["detail"]
        self.late.append({"case": case, "said": " ".join(filter(None, said)), "wanted": wanted,
                          "fine": said == ("closed", wanted) or said[0] == "lost" and wanted == "answered_at_terminal"})

    # --- the cases ---------------------------------------------------------------------------------
    def kinds(self, agent: Claude) -> None:
        """Every kind of question with every way to answer it."""
        for build in (bash, edit, write, single, multi, several):
            for way in build(0, agent.folder).ways:
                self.turn_of("kinds", agent, [(build(self.next(), agent.folder), way)])
        agent.type("/plan")
        agent.wait(lambda screen: "plan mode on" in screen, 5)
        number = self.next()
        self.turn_of("kinds", agent, [(plan(number, agent.folder), way) for way in ("words", "deny", "allow")])
        self.check("kinds", "an approved plan leaves plan mode without allowing anything else",
                   agent.wait(lambda screen: "manual mode on" in screen, 3), agent.screen())

    def measured(self, agent: Claude, count: int) -> None:
        """Many different questions in long turns, to measure times."""
        builders = (bash, single, edit, multi, write, several)
        done = 0
        while done < count:
            asked = []
            for at in range(min(10, count - done)):
                question = builders[(done + at) % len(builders)](self.next(), agent.folder)
                asked.append((question, self.random.choice(sorted(question.ways))))
            self.turn_of("measured", agent, asked)
            self.host.phone.report()
            done += len(asked)

    def identical(self, agent: Claude, count: int) -> None:
        """The same bytes again and again. While each question is open, the
        phone also answers the one before it, which looks exactly the same."""
        ran, asked = 0, []
        for _ in range(count):
            way = self.random.choice(["allow", "deny", BY_ENTER])
            asked.append((same_command(ran), way))
            ran += way != "deny"
        ids, before = self.script(agent, asked), None
        for at, (one, ident) in enumerate(zip(asked, ids)):
            question, name = one
            row, shown = self.watch("identical", agent, one, ident, first=at == 0)
            if not shown:
                raise Failed("identical: no notice")
            if before:
                old, by = before
                other = "deny" if name == "allow" else "allow"
                self.press_late("identical", old, choose(other), by)
            time.sleep(self.random.uniform(0.05, 0.35))
            if name == BY_ENTER:
                time.sleep(KEYS_IGNORED)
                row["pressed"] = agent.keys("enter")
                self.settle(row, question.ways["allow"], None)
            else:
                self.settle(row, question.ways[name], self.host.phone.press(shown["card"], question.ways[name].pick))
            before = shown["card"], "answered_at_terminal" if name == BY_ENTER else "answered"
        agent.wait_finished(self.turn)

    def terminal_first(self, agent: Claude, count: int) -> None:
        """The terminal answers; the phone answers the same question a moment later."""
        for _ in range(count):
            question = bash(self.next(), agent.folder)
            row, shown = self.answer("terminal first", agent, (question, BY_ENTER),
                                     self.script(agent, [(question, BY_ENTER)])[0], first=True)
            if not shown:
                raise Failed("terminal first: no notice")
            card = shown["card"]
            gone = self.host.phone.wait_gone(card["question"])
            row["gone"] = time.time_ns() if gone else None
            self.check("terminal first", "the notice is withdrawn", gone == "answered_at_terminal", str(gone))
            self.press_late("terminal first", card, question.ways["deny"].pick, "answered_at_terminal")
            agent.wait_finished(self.turn)

    def race(self, agent: Claude, count: int) -> None:
        """Both answer within 40 ms. One of them counts, and the phone is never
        told that its answer was taken when it was not."""
        for _ in range(count):
            question = bash(self.next(), agent.folder)
            asked = (question, "words")
            row, shown = self.watch("race", agent, asked, self.script(agent, [asked])[0], first=True)
            if not shown:
                raise Failed("race: no notice")
            way, offset = question.ways["words"], self.random.uniform(-0.04, 0.04)
            envelope = self.host.phone.envelope(shown["card"], *way.pick(shown["card"]))
            time.sleep(KEYS_IGNORED)
            press = threading.Timer(max(offset, 0), agent.keys, ["enter"])
            press.start()
            time.sleep(max(-offset, 0))
            verdict = self.host.phone.send(envelope)
            press.join()
            result = self.host.model.wait_result(row["id"], 15)
            won = "device" if result and result["text"] == say_of(way, shown["card"]) else "terminal"
            row |= {"by": won, "offset_ms": round(offset * 1000, 1)}
            self.settle(row, way if won == "device" else question.ways["allow"], verdict)
            row["honest"] = (verdict["result"] == "applied") == (won == "device")
            self.check("race", "the phone is told who won", row["honest"], f"{won} won, {verdict['result']}")
            agent.wait_finished(self.turn)

    def two_panes(self, one: Claude, two: Claude, count: int) -> None:
        """Two agents ask the same bytes at the same time; the answers differ
        and go in the opposite order, or both at once."""
        ran = {one.name: 0, two.name: 0}
        for at in range(count):
            names = ["allow", "deny"] if self.random.random() < 0.5 else ["deny", "allow"]
            waiting = []
            turns = []
            for agent, way in zip((one, two), names):
                asked = (same_command(ran[agent.name]), way)
                ran[agent.name] += way == "allow"
                waiting.append((agent, asked, self.script(agent, [asked])[0]))
                turns.append((agent, self.turn))
            open_now = [(asked, *self.watch("two panes", agent, asked, ident, True)) for agent, asked, ident in waiting]
            if not all(shown for _, _, shown in open_now):
                raise Failed("two panes: no notice")
            presses = [threading.Thread(target=self._press, args=(asked, row, shown))
                       for asked, row, shown in reversed(open_now)]
            for press in presses:
                press.start()
                if at % 2:
                    press.join()
            for press in presses:
                press.join()
            for agent, name in turns:
                agent.wait_finished(name)

    def at_once(self, agent: Claude, count: int) -> None:
        """One message with three calls that ask at the same time. The phone
        answers them in any order; the terminal shows one of them at a time."""
        for _ in range(count):
            asked = [(read(self.next(), agent.folder), self.random.choice(["allow", "deny", "words"])) for _ in range(3)]
            name = f"{agent.name}-{self.next()}"
            agent.play(name, [question.ask for question, _ in asked])
            open_now = []
            for at, (question, way) in enumerate(asked):
                row = {"case": "three at once", "kind": question.kind, "way": way, "by": "device", "first": at == 0,
                       "id": tool_id(name, 0, at), "drawn": None}
                row["sent"] = self.host.model.wait_sent(row["id"], 20)
                shown = self.card(question, agent.folder.name)
                if not shown:
                    raise Failed(f"three at once: no notice; the screen:\n{agent.screen()}")
                row["pushed"], row["question"] = shown["t"], shown["card"]["question"]
                open_now.append((question.ways[way], row, shown["card"]))
            self.random.shuffle(open_now)
            verdicts = []
            for way, _, card in open_now:
                verdicts.append(self.host.phone.press(card, way.pick))
                time.sleep(self.random.uniform(0, 0.2))
            # The model gets the three results together, after the last answer.
            for (way, row, _), verdict in zip(open_now, verdicts):
                self.settle(row, way, verdict)["together"] = True
            agent.wait_finished(name)

    def _press(self, asked: Asked, row: Json, shown: Json) -> None:
        way = asked[0].ways[asked[1]]
        try:
            self.settle(row, way, self.host.phone.press(shown["card"], way.pick))
        except Exception as error:  # noqa: BLE001 - a thread's failure must reach the results
            self.check("two panes", "the answer could be sent", False, type(error).__name__)

    def stopped(self, agent: Claude, how: int) -> None:
        """yebisu-bell stops while a question waits: the terminal still works."""
        case = f"stopped by {signal.Signals(how).name}"
        question = bash(self.next(), agent.folder)
        ident = self.script(agent, [(question, BY_ENTER)])[0]
        row, shown = self.watch(case, agent, (question, BY_ENTER), ident, first=True)
        self.host.stop(how)
        time.sleep(1)
        self.check(case, "the dialog is still there", is_dialog(agent.screen(), question.marker), agent.screen())
        row["pressed"] = agent.keys("enter")
        self.settle(row, question.ways["allow"], None)
        agent.wait_finished(self.turn)
        self.at_the_terminal(case, agent)
        self.host.start()
        self.turn_of(case, agent, [(bash(self.next(), agent.folder), "words")])
        if shown:
            self.press_late(case, shown["card"], question.ways["deny"].pick, "unknown_question")

    def restarted(self, agent: Claude) -> None:
        """yebisu-bell is killed and comes back while a question waits. Its hook
        is gone by then, so the devices learn that the terminal has to answer."""
        case, question = "restarted while a question waits", bash(self.next(), agent.folder)
        ident = self.script(agent, [(question, BY_ENTER)])[0]
        row, shown = self.watch(case, agent, (question, BY_ENTER), ident, first=True)
        self.host.stop(signal.SIGKILL)
        self.host.start()
        begun = time.time_ns()
        again = self.host.phone.wait_card(
            lambda card: card["question"] not in self.used and card["place"] == agent.folder.name, 10)
        self.check(case, "the devices hear of the question again", again, agent.screen())
        if again:
            card = again["card"]
            self.used.add(card["question"])
            self.host.note(ev="told again", after_ms=(again["t"] - begun) / 1e6, card=card)
            offered = [choice for part in card["parts"] for choice in part["choices"]]
            self.check(case, "it can only be answered at the terminal", not offered and card["reply"] == "none")
        if shown:
            self.press_late(case, shown["card"], question.ways["deny"].pick, "unknown_question")
        self.check(case, "the dialog is still there", is_dialog(agent.screen(), question.marker), agent.screen())
        row["pressed"] = agent.keys("enter")
        self.settle(row, question.ways["allow"], None)
        if again:
            gone = self.host.phone.wait_gone(again["card"]["question"])
            self.check(case, "the second notice is withdrawn", gone, str(gone))
        agent.wait_finished(self.turn)

    def at_the_terminal(self, case: str, agent: Claude) -> Question:
        """A question that only the terminal answers, with or without yebisu-bell."""
        question = bash(self.next(), agent.folder)
        row = {"case": case, "kind": question.kind, "way": BY_ENTER, "by": "terminal", "first": True,
               "id": self.script(agent, [(question, BY_ENTER)])[0], "pushed": None, "question": None}
        row["sent"] = self.host.model.wait_sent(row["id"], 20)
        row["drawn"] = agent.wait_dialog(question.marker)
        self.check(case, "a new question appears at the terminal", row["drawn"], agent.screen())
        self.check(case, "without an error message", "hook error" not in agent.screen().lower(), agent.screen())
        time.sleep(KEYS_IGNORED)
        row["pressed"] = agent.keys("enter")
        self.settle(row, question.ways["allow"], None)
        agent.wait_finished(self.turn)
        return question

    def present(self, agent: Claude, delay: int) -> None:
        """Somebody is at the terminal: the devices get a question later, or not
        at all when it is answered before."""
        self.host.stop()
        self.host.configure(present_delay=delay)
        self.host.start()
        case = "somebody at the terminal"
        in_time = self.at_the_terminal(case, agent)
        question, way = bash(self.next(), agent.folder), "words"
        ident = self.script(agent, [(question, way)])[0]
        row, _ = self.answer(case, agent, (question, way), ident, first=True)
        row["held"] = delay
        waited = (row["pushed"] - row["sent"]) / 1e9
        self.check(case, f"the push waits {delay} s", delay <= waited < delay + 1, f"{waited:.2f} s")
        agent.wait_finished(self.turn)
        pushed = any(seen["card"] and in_time.fits(seen["card"]) for seen in self.host.phone.cards.values())
        self.check(case, "a question answered in time is not pushed", not pushed)
        self.host.stop()
        self.host.configure()
        self.host.start()

    def without_herdr(self, count: int) -> None:
        """Claude Code in a plain terminal: the hook alone is enough."""
        folder = self.host.folder("plain")
        path = str(self.host.root / "bin" / "claude")
        terminal = Terminal([path], self.host.env(), str(folder))
        try:
            if not terminal.wait("manual mode on", 30):
                raise Failed("no prompt in a plain terminal")
            time.sleep(0.5)
            for at in range(count):
                question = bash(self.next(), folder)
                name, way = f"plain-{self.next()}", question.ways[("words", "allow")[at % 2]]
                self.host.model.script(name, question.ask)
                since = terminal.mark()
                terminal.send(f"please run lab:{name}")
                time.sleep(0.2)
                terminal.send("enter")
                row = {"case": "without Herdr", "kind": question.kind, "way": way.name, "by": "device",
                       "id": tool_id(name, 0), "first": True, "drawn": None}
                row["sent"] = self.host.model.wait_sent(row["id"], 20)
                shown = self.card(question, "plain")
                if not shown:
                    raise Failed("without Herdr: no notice")
                row["pushed"], row["question"] = shown["t"], shown["card"]["question"]
                self.check("without Herdr", "the dialog is drawn", terminal.wait("Do you want to proceed?", 5, since))
                self.settle(row, way, self.host.phone.press(shown["card"], way.pick))
                terminal.wait(f"finished {name}", 10, since)
                time.sleep(0.5)
        finally:
            terminal.close()

    def installed(self) -> None:
        """Installs the hooks. Taking them out must leave the owner's bytes; that
        is checked before Claude Code runs, because it writes this file too."""
        settings = self.host.config / "settings.json"
        untouched = settings.read_bytes()
        self.host.bell("hooks", "install")
        self.check("hooks", "install changes the settings", settings.read_bytes() != untouched)
        self.host.bell("hooks", "uninstall")
        self.check("hooks", "uninstall gives back the first bytes", settings.read_bytes() == untouched)
        self.host.bell("hooks", "install")

    def uninstalled(self, agent: Claude) -> None:
        """First the program is deleted and its entries stay; then they go too."""
        settings, case = self.host.config / "settings.json", "program deleted"
        self.host.stop()
        kept = self.host.program.rename(self.host.root / "bin" / "kept")
        self.at_the_terminal(case, agent)
        agent.leave()
        agent.start()
        self.at_the_terminal(case, agent)
        kept.rename(self.host.program)
        case, before = "hooks uninstalled", json.loads(settings.read_text())
        self.host.bell("hooks", "uninstall")
        before.pop("hooks")
        self.check(case, "every other setting stays", json.loads(settings.read_text()) == before)
        agent.leave()
        agent.start()
        self.at_the_terminal(case, agent)


def say_of(way: Way, card: Json) -> str | None:
    """The words that this press sends."""
    return way.pick(card)[1]
