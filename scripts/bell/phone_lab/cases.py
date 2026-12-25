"""What the agents ask, what the owner does with the app, and what must come out.

A case returns the problems it found and what the app showed. The owner finds a
question by its words and presses a button by its label, as a person does; the
script never tells the app which question or choice that is.
"""

from __future__ import annotations

import json
import threading
import time
from typing import Any, Callable

from e2e_lab.host import Failed

from . import oracle
from .agent import Agent, Call, bash, heard, option, question
from .desk import Desk, Stuck
from .host import PhoneHost, digits_of

Json = dict[str, Any]
ALLOW, DENY = "許可", "拒否"
TAKEN, UNUSED = "回答しました", "回答は使われませんでした"  # AnswerReport.title
# With marks and a new line. No Latin words: the Simulator's keyboard corrects them.
WORDS = "どちらでもなく、まず「小さく」始めてください。\n決まったら、理由も書いておいてください。"


class Stage:
    """One run: the host, the desk and the results so far."""

    def __init__(self, host: PhoneHost, desk: Desk):
        self.host, self.desk = host, desk
        self.results: list[Json] = []
        self.agents: list[Agent] = []

    def agent(self, name: str) -> Agent:
        self.agents.append(self.host.agent(name))
        return self.agents[-1]

    def run(self, name: str, case: Callable[["Stage"], tuple[list[str], Json]]) -> None:
        begun = time.monotonic()
        problems, shown = case(self)
        noise = [text for agent in self.agents for text in agent.noise]
        for agent in self.agents:
            agent.noise.clear()
        result = {"case": name, "problems": problems + noise, "app": shown, "seconds": round(time.monotonic() - begun, 1)}
        self.results.append(result)
        self.host.note(src="case", **result)
        print(f"{'FAILED' if result['problems'] else 'ok':7}{name} ({result['seconds']} s)", *result["problems"],
              sep="\n        " if result["problems"] else "", flush=True)

    def press(self, call: Call, asked: str, mark: str, wanted: Json, **press: str) -> tuple[list[str], Json]:
        """The owner opens the question with ``mark`` and answers it."""
        opened = self.desk.ask("open", mark=mark)
        shown = self.desk.ask("press", **press)
        if not call.wait(15):
            return ["the agent still waits after the answer"], {**opened, **shown}
        self.host.until("the end of the answer", lambda lines: oracle.of(lines, "answer_decided", asked)
                        and oracle.of(lines, "resumed", asked))
        problems = oracle.answered(self.host.lines(), asked, self.host.paired, heard(call.output), wanted)
        if shown.get("status") != TAKEN:
            problems.append(f"the app says {shown.get('status')!r} about an answer that was taken")
        return problems, {**opened, **shown}


Case = Callable[[Stage], "tuple[list[str], Json]"]


def pairing(stage: Stage) -> tuple[list[str], Json]:
    # Before the code is made: it lives for a minute, and a first start may be slow.
    stage.desk.ask("start", token=stage.host.token)
    device = stage.host.pair_app(lambda link: digits_of(stage.desk.ask("pair", link=link)["digits"]))
    shown = stage.desk.ask("list")
    listed = stage.host.until("the device", lambda lines: [
        line["device"] for line in lines if line["event"] == "device_paired"])
    problems = [] if listed == [device] else [f"the record has the devices {listed}, the command said {device}"]
    # Without its token the hub would send this app nothing.
    end = time.monotonic() + 20
    while (devices := json.loads(stage.host.bell("devices", "--json")))[0]["push"] != "ok":
        if time.monotonic() > end:
            problems.append("the app never registered its push token")
            break
        time.sleep(0.2)
    return problems, {**shown, "device": {name: devices[0][name] for name in ("name", "kind", "push")}}


def allow(stage: Stage) -> tuple[list[str], Json]:
    mark = "make 印-許可"
    asked, call = stage.host.ask(stage.agent("allow"), *bash(f"{mark} && echo 完了"))
    return stage.press(call, asked, mark, {"behavior": "allow"}, tap=ALLOW)


def deny(stage: Stage) -> tuple[list[str], Json]:
    mark = "make 印-拒否"
    asked, call = stage.host.ask(stage.agent("deny"), *bash(mark))
    return stage.press(call, asked, mark, {"behavior": "deny"}, tap=DENY)


def _database(mark: str) -> tuple[str, Json]:
    return question(f"どのデータベースを使いますか? ({mark})", "保存先",
                    option("PostgreSQL", "同時に書き込む人が多いとき"), option("SQLite", "ファイル1つ、サーバーなし"),
                    option("何も使わない", "メモリ上だけに保存する"))


def pick(stage: Stage) -> tuple[list[str], Json]:
    tool, given = _database("印-選択")
    asked, call = stage.host.ask(stage.agent("pick"), tool, given)
    text = given["questions"][0]["question"]
    return stage.press(call, asked, "印-選択", {
        "behavior": "allow", "updatedInput": {"questions": given["questions"], "answers": {text: "SQLite"}}}, tap="SQLite")


def words(stage: Stage) -> tuple[list[str], Json]:
    tool, given = _database("印-自由文")
    asked, call = stage.host.ask(stage.agent("words"), tool, given)
    text = given["questions"][0]["question"]
    return stage.press(call, asked, "印-自由文", {
        "behavior": "allow", "updatedInput": {"questions": given["questions"], "answers": {text: WORDS}}}, words=WORDS)


def refuse_in_words(stage: Stage) -> tuple[list[str], Json]:
    mark = "make 印-理由"
    asked, call = stage.host.ask(stage.agent("reason"), *bash(mark))
    said = "いいえ。先にテストを実行してください。"
    return stage.press(call, asked, mark, {"behavior": "deny", "message": said}, words=said)


def two_at_once(stage: Stage) -> tuple[list[str], Json]:
    """Two agents ask nearly the same. The younger one is answered first."""
    marks = ("make 印-甲", "make 印-乙")
    (first, one), (second, other) = (
        stage.host.ask(stage.agent(name), *bash(mark)) for name, mark in zip(("first", "second"), marks))
    problems, shown = stage.press(other, second, marks[1], {"behavior": "allow"}, tap=ALLOW)
    if not one.waits or oracle.of(stage.host.lines(), "answer_received", first):
        return [*problems, "WRONG: the answer to the second question touched the first"], shown
    more, then = stage.press(one, first, marks[0], {"behavior": "deny"}, tap=DENY)
    return problems + more, {"second": shown, "first": then}


def terminal_first(stage: Stage) -> tuple[list[str], Json]:
    """The page still offers a question that was just answered at the terminal,
    and the owner presses. The app cannot know better, so the host must."""
    mark = "make 印-端末が先"
    asked, call = stage.host.ask(stage.agent("terminal"), *bash(mark))
    opened = stage.desk.ask("open", mark=mark)
    stage.host.freeze()
    at_terminal = threading.Thread(target=call.allow_there)
    try:
        at_terminal.start()
        time.sleep(0.5)
        stage.desk.ask("strike", tap=ALLOW)
        # The press is on its way; the program hears of both at the same moment.
        time.sleep(1)
    finally:
        stage.host.thaw()
    shown = stage.desk.ask("status")
    at_terminal.join(30)
    problems = [] if call.wait(15) else ["the hook still waits for a question that is over"]
    stage.host.until("the result of the press", lambda lines: oracle.of(lines, "answer_decided", asked))
    problems += oracle.left_alone(stage.host.lines(), asked, heard(call.output), presses=1)
    if shown.get("status") != UNUSED:
        problems.append(f"the app says {shown.get('status')!r} about an answer that was not used")
    return problems, {**opened, **shown}


def replaced(stage: Stage) -> tuple[list[str], Json]:
    """The same agent asks its next, nearly equal question while the page of the
    last one is open. A press on that page must not reach the new question."""
    marks = ("make 印-前の質問", "make 印-次の質問")
    agent = stage.agent("replaced")
    before, old = stage.host.ask(agent, *bash(marks[0]))
    opened = stage.desk.ask("open", mark=marks[0])
    old.refuse_there()
    after, new = stage.host.ask(agent, *bash(marks[1]))
    stage.desk.ask("strike", tap=ALLOW)
    status = stage.desk.ask("status")
    # Time for a wrong press to arrive.
    time.sleep(2)
    lines = stage.host.lines()
    problems = [] if old.wait(15) else ["the hook still waits for a question that is over"]
    problems += oracle.left_alone(lines, before, heard(old.output))
    if oracle.of(lines, "answer_received", after) or not new.waits:
        return [*problems, "WRONG: a press on the old page reached the new question"], {"old": {**opened, **status}}
    more, then = stage.press(new, after, marks[1], {"behavior": "deny"}, tap=DENY)
    return problems + more, {"old": {**opened, **status}, "new": then}


def presence(stage: Stage) -> tuple[list[str], Json]:
    """No test can pass Face ID, so this question is only shown."""
    mark = "git push --force origin 印-本人確認"
    asked, call = stage.host.ask(stage.agent("presence"), *bash(mark))
    opened = stage.desk.ask("open", mark=mark)
    problems = [] if any("本人確認" in hint for hint in opened.get("hints", [])) else [
        "the page does not say that allowing needs the person"]
    call.refuse_there()
    call.wait(15)
    stage.host.until("the end of the question", lambda lines: oracle.of(lines, "resolved", asked))
    return problems + oracle.left_alone(stage.host.lines(), asked, heard(call.output), presses=0), opened


def started_again(stage: Stage) -> tuple[list[str], Json]:
    """The app was closed and starts again: its keys and its hub are still there."""
    mark = "make 印-再起動"
    asked, call = stage.host.ask(stage.agent("again"), *bash(mark))
    stage.desk.ask("start", token=stage.host.token)
    return stage.press(call, asked, mark, {"behavior": "allow"}, tap=ALLOW)


def notices(deliver: Callable[[Json], bool]) -> Case:
    """Pushes that the running program sealed for this very app, handed to the
    system by ``deliver``. What appears is written down and never a failure."""
    def case(stage: Stage) -> tuple[list[str], Json]:
        host, found = stage.host, {}
        stage.desk.ask("leave")
        before = len(host.pushes)
        asked, call = host.ask(stage.agent("notice"), *bash("make 印-通知"))
        problems = []
        for name in ("ask", "gone"):
            push = host.wait_push(before)
            if push is None:
                problems.append(f"the program sent no push `{name}`")
                break
            before = len(host.pushes)
            stage.desk.give("notice")
            # The test looks before the banner comes; it stays for few seconds only.
            time.sleep(1.5)
            taken = deliver(push["payload"])
            seen = stage.desk.seen()
            time.sleep(3)
            number = push["payload"]["push"]
            found[name] = {**seen, "taken": taken, "bytes": push["bytes"], **oracle.notice(host.lines(), number)}
            if name == "ask":
                call.refuse_there()
        call.wait(15)
        host.until("the end of the question", lambda lines: oracle.of(lines, "resolved", asked))
        problems += oracle.left_alone(host.lines(), asked, heard(call.output), presses=0)
        found["back"] = stage.desk.ask("front")
        return problems, found
    return case


CASES: dict[str, Case] = {
    "allow": allow, "deny": deny, "pick": pick, "words": words, "refuse-in-words": refuse_in_words,
    "two-at-once": two_at_once, "terminal-first": terminal_first, "replaced": replaced, "presence": presence,
    "started-again": started_again,
}


def play(host: PhoneHost, desk: Desk, names: list[str], deliver: Callable[[Json], bool]) -> list[Json]:
    """Runs the cases and then judges the whole run. A step that could not be done
    ends it: what follows would only repeat the same."""
    stage = Stage(host, desk)
    try:
        stage.run("pairing", pairing)
        for name in names:
            stage.run(name, notices(deliver) if name == "notices" else CASES[name])
        desk.ask("end")
    except Exception as error:  # noqa: BLE001 - whatever it was, the results so far are kept
        # The UI test would wait for its next order and then fail for that.
        desk.give("end")
        raise Unfinished(stage.results, error) from error
    host.stop()
    problems = oracle.whole(host.lines(), list(host.asked), host.paired)
    problems += oracle.reported(host.report(), len(host.asked))
    stage.results.append({"case": "record", "problems": problems, "app": {}, "seconds": 0})
    return stage.results


class Unfinished(Exception):
    """A step could not be done; ``results`` has what came before."""

    def __init__(self, results: list[Json], why: Exception):
        super().__init__(f"{type(why).__name__}: {why}")
        self.results = results
