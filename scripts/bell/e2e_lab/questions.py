"""What the agent asks, what may be answered, and what must then have reached
the agent. Every question carries a number of its own, so an answer that went
to another one is seen in the tool result or in the files."""

from __future__ import annotations

from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Callable

from .model import tool, write_plan
from .phone import Pick, choose, fill, say

Json = dict[str, Any]
# From yebisu-bell-core, src/agent/claude.rs: what the two deny buttons say.
DENIED = ("The user denied this request from a paired device. Do not retry it or work around it; "
          "ask what they want instead.")
KEEP_PLANNING = "The user wants you to keep planning. Ask what should change in the plan."
WORDS = "いいえ。「rm」は使わず、\nまず `git status` を見てください 🍵 ({number})"
PLAN = "# 計画 {number}\n\n1. 設定の読み込みを直す。\n2. Report the *line number* of each error.\n"


@dataclass
class Way:
    """One way to answer: the press, and the check of what the agent got."""
    name: str
    pick: Pick
    result: Callable[[str], bool]
    effect: Callable[[], bool] = lambda: True

    def is_right(self, result: str) -> bool:
        return self.result(result) and self.effect()


@dataclass
class Question:
    kind: str
    marker: str  # stands on the card and on the terminal's screen
    ask: Any  # the model's step that asks
    ways: dict[str, Way]
    before: list[Any] = field(default_factory=list)
    enter: Way | None = None  # what Enter at the terminal does

    def __post_init__(self) -> None:
        self.enter = self.enter or self.ways.get("allow")

    def fits(self, card: Json) -> bool:
        texts = [card["title"], card["body"], *(part["text"] for part in card["parts"])]
        return any(self.marker in text for text in texts)


def ways(*all_of_them: Way) -> dict[str, Way]:
    return {way.name: way for way in all_of_them}


def _refusals(number: int, untouched: Callable[[], bool], button: str = DENIED) -> list[Way]:
    words = WORDS.format(number=number)
    return [Way("deny", choose("deny"), lambda got: got == button, untouched),
            Way("words", say(words), lambda got: got == words, untouched)]


def bash(number: int, folder: Path) -> Question:
    log = folder / "log.txt"
    ran = lambda: log.exists() and f"run-{number}\n" in log.read_text()
    return Question(
        "Bash", f"run-{number} ", tool("Bash", {
            "command": f"echo run-{number} >> log.txt && echo done-{number}", "description": f"Step {number}"}),
        ways(Way("allow", choose("allow"), lambda got: got.strip() == f"done-{number}", ran),
             *_refusals(number, lambda: not ran())))


def write(number: int, folder: Path) -> Question:
    path, text = folder / f"new-{number}.md", f"# 新しいファイル {number}\n\nHello.\n"
    return Question(
        "Write", path.name, tool("Write", {"file_path": str(path), "content": text}),
        ways(Way("allow", choose("allow"), lambda got: path.name in got,
                 lambda: path.exists() and path.read_text() == text),
             *_refusals(number, lambda: not path.exists())))


def edit(number: int, folder: Path) -> Question:
    path = folder / f"app-{number}.py"
    old = "".join(f"line_{at} = {at}\n" for at in range(1, 41))
    new = old.replace("line_20 = 20\n", f"line_20 = '二十 {number}'\n")
    path.write_text(old)
    return Question(
        "Edit", path.name, tool("Edit", {"file_path": str(path), "old_string": "line_20 = 20\n",
                                         "new_string": f"line_20 = '二十 {number}'\n"}),
        ways(Way("allow", choose("allow"), lambda got: path.name in got, lambda: path.read_text() == new),
             *_refusals(number, lambda: path.read_text() == old)),
        before=[tool("Read", {"file_path": str(path)})])


def read(number: int, folder: Path) -> Question:
    """A file outside the working folder. Claude Code asks for several of these
    at the same time, which it does with no other tool here."""
    path, text = folder.parent.parent / "tmp" / f"outside-{number}.txt", f"content {number}"
    path.write_text(text + "\n")
    return Question("Read", path.name, tool("Read", {"file_path": str(path)}),
                    ways(Way("allow", choose("allow"), lambda got: text in got.splitlines()[0]),
                         *_refusals(number, lambda: True)))


def option(label: str, description: str) -> Json:
    return {"label": label, "description": description}


def answered(*pairs: tuple[str, str]) -> Callable[[str], bool]:
    """Claude Code lists exactly these questions with exactly these answers."""
    listed = ", ".join(f'"{question}"="{answer}"' for question, answer in pairs)
    return lambda got: f"answered: {listed}. " in got


def single(number: int, _: Path) -> Question:
    text = f"どのデータベースを使いますか? ({number})"
    labels = [f"PostgreSQL {number}", f"SQLite {number}", f"何も使わない {number}"]
    options = [option(label, about) for label, about in zip(labels, (
        "Server database, best for concurrent writers", "One file, no server", "メモリ上だけに保存する"))]
    own = f"どちらでもなく、まず「小さく」始めたい ({number})"
    choices = [Way(f"label{at}", fill(([label], None)), answered((text, label))) for at, label in enumerate(labels)]
    return Question("AskUserQuestion, one answer", text,
                    tool("AskUserQuestion", {"questions": [
                        {"question": text, "header": "DB", "multiSelect": False, "options": options}]}),
                    ways(*choices, Way("own", fill(([], own)), answered((text, own)))), enter=choices[0])


def multi(number: int, _: Path) -> Question:
    text = f"Which checks should run before each commit? ({number})"
    options = [option("Unit tests", "Fast tests only"), option("Lint", "Static analysis"),
               option("Format", "Rewrite files in place"), option("型検査", "Type check the whole project")]
    own = f"日本語の校正も ({number})"
    return Question("AskUserQuestion, several answers", text,
                    tool("AskUserQuestion", {"questions": [
                        {"question": text, "header": "Checks", "multiSelect": True, "options": options}]}),
                    ways(Way("labels", fill((["Unit tests", "型検査"], None)), answered((text, "Unit tests, 型検査"))),
                         Way("own", fill((["Lint"], own)), answered((text, f"Lint, {own}")))))


def several(number: int, _: Path) -> Question:
    texts = [f"Which language? ({number})", f"Which outputs, if any? ({number})", f"いつ公開しますか? ({number})"]
    lists = [("Rust", "Python"), ("JSON", "Text", "HTML"), ("今すぐ", "明日")]
    own = f"来週の会議の後で ({number})"
    questions = [{"question": text, "header": f"Part {at}", "multiSelect": at == 1,
                  "options": [option(label, f"{label} is chosen") for label in labels]}
                 for at, (text, labels) in enumerate(zip(texts, lists))]
    return Question("AskUserQuestion, three questions", texts[0], tool("AskUserQuestion", {"questions": questions}),
                    ways(Way("labels", fill((["Python"], None), (["JSON", "HTML"], None), (["明日"], None)),
                             answered(*zip(texts, ("Python", "JSON, HTML", "明日")))),
                         Way("own", fill((["Rust"], None), (["Text"], None), ([], own)),
                             answered(*zip(texts, ("Rust", "Text", own))))))


def plan(number: int, _: Path) -> Question:
    words = WORDS.format(number=number)
    return Question("Plan", f"計画 {number}", tool("ExitPlanMode", {}),
                    ways(Way("allow", choose("allow"), lambda got: got.startswith("User has approved your plan")),
                         Way("deny", choose("deny"), lambda got: got == KEEP_PLANNING),
                         Way("words", say(words), lambda got: got == words)),
                    before=[write_plan(PLAN.format(number=number))])


def same_command(ran: int) -> Question:
    """Always the same bytes. An allowed run prints how many runs there were, so
    each result says whether exactly the allowed ones ran."""
    return Question("Bash", "echo x >> same.txt", tool("Bash", {
        "command": "echo x >> same.txt && wc -l < same.txt", "description": "Count one more"}),
        ways(Way("allow", choose("allow"), lambda got: got.strip() == str(ran + 1)),
             Way("deny", choose("deny"), lambda got: got == DENIED)))
