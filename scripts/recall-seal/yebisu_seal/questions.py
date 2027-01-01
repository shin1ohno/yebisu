"""`questions`: what a person should know after a night, with the answers taken
from sources the recorder has no part in: git, GitHub and its checks, the exit
codes and states the core wrote down, the outages that `watch` saw, and the
owner's ledger or list."""

import datetime
import json
import os
import random
import re
import shlex
import subprocess
from dataclasses import dataclass, field
from pathlib import Path

from . import closing, core
from . import ledger as ledgers
from .home import clean_environment
from .say import ABOUT, QUESTIONS, Refusal, say
from .watch import LABEL, terminal_key, unpack

DAY = 86_400_000
CHOICES = 4
MAX_EACH = 2  # questions of one kind that are asked in one night
MAX_PAGES = 30
PAGE = 100

WORDING = {
    "ja": {
        "merged": "この夜にマージされたプルリクエストはどれですか。",
        "merged_count": "この夜にマージされたプルリクエストは何件ですか。",
        "opened_count": "この夜に作られたプルリクエストは何件ですか。",
        "committed": "この夜にコミットされた変更はどれですか。",
        "failed": "この夜に失敗で終わったのはどれですか。",
        "failed_count": "この夜に 0 以外の終了コードで終わった端末はいくつですか。",
        "checks_failed": "この夜の最後の CI が失敗だったのはどれですか。",
        "waiting": "この夜の終わりに、あなたの返事を待っていた端末はどれですか。",
        "waiting_count": "この夜の終わりに、あなたの返事を待っていた端末はいくつですか。",
        "at_work": "この夜の終わりに、まだ作業中だった端末はどれですか。",
        "outage": "この夜に、記録そのものが止まっていたのはいつですか。",
        "task_state": "「{task}」はこの夜の終わりにどうなっていましたか。",
        "task_waits": "あなたの返事を待っている作業はどれですか。",
        "never": "止まっていない", "around": "{time} ごろ",
        "finished": "終わった", "failed_state": "失敗した", "waits": "あなたを待っている", "working": "まだ作業中",
    },
    "en": {
        "merged": "Which pull request was merged in this night?",
        "merged_count": "How many pull requests were merged in this night?",
        "opened_count": "How many pull requests were opened in this night?",
        "committed": "Which change was committed in this night?",
        "failed": "Which of these ended in a failure in this night?",
        "failed_count": "How many terminals ended with an exit code other than 0 in this night?",
        "checks_failed": "Whose last checks on GitHub failed in this night?",
        "waiting": "Which terminal was waiting for an answer of yours at the end of this night?",
        "waiting_count": "How many terminals were waiting for an answer of yours at the end of this night?",
        "at_work": "Which terminal was still at work at the end of this night?",
        "outage": "When was nothing at all recorded in this night?",
        "task_state": "How did \"{task}\" stand at the end of this night?",
        "task_waits": "Which task waits for an answer of yours?",
        "never": "it never stopped", "around": "around {time}",
        "finished": "finished", "failed_state": "failed", "waits": "waits for you", "working": "still at work",
    },
}


@dataclass
class Sources:
    repositories: int = 0
    unread: int = 0  # repositories whose pull requests could not be read
    commits: list = field(default_factory=list)  # (moment, subject)
    pulls: list = field(default_factory=list)  # (created, merged, title)
    whole: bool = True  # whether every pull request of the night is there
    checks: list = field(default_factory=list)  # (title, whether its last checks failed)
    exits: list = field(default_factory=list)  # (moment, failed or None, label)
    states: list = field(default_factory=list)  # (state at the end of the night, `WAITS` or `UNSURE`, label)
    watched: bool = False  # whether `watch` was there, so that no outage means none
    outages: list = field(default_factory=list)  # moments at which one began
    tasks: list = field(default_factory=list)


def _output(command, cwd=None, timeout=60):
    environment = dict(clean_environment(), GIT_TERMINAL_PROMPT="0", GIT_OPTIONAL_LOCKS="0", GH_PROMPT_DISABLED="1")
    try:
        done = subprocess.run(command, cwd=cwd, env=environment, stdin=subprocess.DEVNULL, capture_output=True,
                              timeout=timeout, check=False)
    except (OSError, subprocess.TimeoutExpired):
        return None
    return done.stdout.decode("utf-8", "replace") if done.returncode == 0 else None


def label(terminal):
    """What a person would call a terminal."""
    words = terminal.get("name") or terminal.get("title")
    if not words:
        argv = [str(part) for part in terminal.get("argv") or []]
        words = argv[-1] if len(argv) == 3 and argv[1] in ("-c", "-lc") else shlex.join(argv)
    return " ".join(str(words).split())[:80]


SHELLS = ("ash", "bash", "csh", "dash", "elvish", "fish", "ksh", "mksh", "nu", "powershell", "pwsh", "sh", "tcsh", "xonsh", "zsh")


def failed(row):
    """Whether a program that ended says itself that it failed: None when its
    exit code does not tell. One that was killed did not choose it, and a
    shell passes on that of the last command somebody typed."""
    if not row.get("exit_code"):
        return False if row.get("exit_code") == 0 else None
    argv = row.get("argv")
    shell = argv is not None and (not argv or (os.path.basename(str(argv[0])).lstrip("-") in SHELLS and all(
        str(word).startswith("-") and (str(word).startswith("--") or "c" not in str(word)) for word in argv[1:])))
    return None if shell or row.get("reason") not in (None, "", "exited") else True


def repositories(terminals):
    roots = set()
    for directory in {row.get("cwd") for row in terminals if row.get("cwd")}:
        if os.path.isdir(directory):
            root = _output(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"], cwd=directory)
            if root:
                roots.add(root.strip())
    return sorted(roots)


def _slug(root):
    remote = _output(["git", "--git-dir", root, "remote", "get-url", "origin"]) or ""
    match = re.search(r"github\.com[:/]([\w.-]+)/([\w.-]+?)(?:\.git)?/?\s*$", remote)
    return f"{match[1]}/{match[2]}" if match else None


def _pages(slug, what, until=None):
    """Everything GitHub lists, page by page: `(rows, whether that is all)`.
    `until(row)` says that nothing newer can follow."""
    rows = []
    for page in range(1, MAX_PAGES + 1):
        out = _output(["gh", "api", f"repos/{slug}/{what}&per_page={PAGE}&page={page}"])
        try:
            got = json.loads(out or "")
            got = got.get("workflow_runs") if isinstance(got, dict) else got
            rows += got
        except (ValueError, TypeError):
            return rows, False
        if len(got) < PAGE or (until and until(got[-1])):
            return rows, True
    return rows, False


def _utc(at):
    return datetime.datetime.fromtimestamp(at / 1000, datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def _from_github(sources, slug, first, last):
    pulls, whole = _pages(slug, "pulls?state=all&sort=updated&direction=desc",
                          lambda pull: (ledgers.moment(pull.get("updated_at")) or 0) < first)
    runs, all_runs = _pages(slug, f"actions/runs?created={_utc(first)}..{_utc(last)}")
    try:
        for pull in pulls:
            sources.pulls.append((ledgers.moment(pull["created_at"]) or 0, ledgers.moment(pull.get("merged_at")),
                                  str(pull["title"])[:100]))
        checks = {}
        for run in sorted(runs, key=lambda run: run["created_at"]):
            if run.get("conclusion"):
                checks.setdefault(str(run["display_title"])[:100], {})[run.get("name")] = run["conclusion"]
    except (KeyError, TypeError, AttributeError):
        whole, checks = False, {}
    if all_runs:
        sources.checks += [(title, "failure" in ends.values()) for title, ends in checks.items()]
    sources.whole = sources.whole and whole
    sources.unread += not whole


def gather(terminals, first, last, ledger=None, github=True):
    """What happened in the night and in the two weeks before it, which give
    the wrong choices their plausible look."""
    sources = Sources()
    roots, slugs = repositories(terminals), set()
    sources.repositories = len(roots)
    for root in roots:
        log = _output(["git", "--git-dir", root, "log", "--all", "--no-merges", "--max-count=5000", "--format=%ct%x1f%s",
                       f"--since=@{(first - 14 * DAY) // 1000}", f"--until=@{last // 1000}"]) or ""
        for line in log.splitlines():
            at, _, subject = line.partition("\x1f")
            if at.isdigit() and subject.strip():
                sources.commits.append((int(at) * 1000, subject.strip()[:100]))
        slug = _slug(root) if github else None
        if slug:
            slugs.add(slug)
    for slug in sorted(slugs):
        _from_github(sources, slug, first, last)
    for row in terminals:
        at = row.get("finished_ms") or 0
        if row.get("state") == "finished" and first <= at <= last and row.get("exit_code") is not None:
            sources.exits.append((at, failed(row), label(row)))
    if ledger and not ledger.written:
        sources.tasks = ledger.tasks
    elif ledger:
        # Written in the morning after: it says how the night ended.
        sources.tasks = [ledgers.Task(task.title, task.state, last) for task in ledger.tasks if first <= task.at <= last + DAY]
    return sources


WAITS, UNSURE = "blocked", "unsure"


def stands(row):
    """The state that a program gave itself, or what its closing words make of it."""
    if row["state"] in (None, WAITS, "working", "error"):
        return row["state"]
    # Nobody looked at the words of one without `asks`.
    return WAITS if row.get("asks") else UNSURE if row.get("asks") is None else row["state"]


def watched(home, sources, terminals, first, last):
    """What `watch` saw of the night: how every terminal stood at its end, and
    when the recorder was away. The core passes on what programs say of
    themselves, so none of it is from the recording."""
    ends, screens = {}, {}
    for row in home.rows("watch/states.jsonl"):
        if row["at"] <= last:
            ends[row["k"]] = stands(row)
    for row in home.rows("watch/screens.jsonl"):
        if row["t"][0] <= last:
            screens[row["k"]] = row["a"]
    for row in terminals:
        there = row["created_ms"] <= last and not (row.get("finished_ms") and row["finished_ms"] <= last)
        if there and ends.get(row["k"]):
            sources.states.append((ends[row["k"]], label(row)))
        elif there and closing.prompts(unpack(screens[row["k"]]) if row["k"] in screens else ""):
            sources.states.append((UNSURE, label(row)))
    readings = [row for row in home.rows("watch/readings.jsonl") if first <= row["at"] <= last]
    sources.watched = len(readings) * 60_000 >= (last - first) * 0.9
    sources.outages = [row["at"] for row in home.rows("watch/failures.jsonl")
                       if row["kind"] in ("recorder_down", "reboot") and row["until"] >= first and row["at"] <= last]
    return sources


def _choice(kind, right, wrong, dice, **words):
    wrong = [option for option in dict.fromkeys(wrong) if option and option != right]
    if not right or len(wrong) < 2:
        return None
    options = dice.sample(wrong, min(CHOICES - 1, len(wrong))) + [right]
    dice.shuffle(options)
    return {"kind": kind, "options": options, "right": options.index(right), **words}


def _count(kind, number, dice):
    """The right number stands anywhere among the options: were they in order,
    a night in which nothing failed would always have its answer first."""
    step = max(1, number // 4)
    near = [number + step * n for n in range(-CHOICES + 1, CHOICES) if n and number + step * n >= 0]
    options = dice.sample(near, CHOICES - 1) + [number]
    dice.shuffle(options)
    return {"kind": kind, "options": [str(option) for option in options], "right": options.index(number)}


def _outage(sources, first, last, dice, words):
    """When the recording stopped, or that it never did."""
    def clock(at):
        return words["around"].format(time=datetime.datetime.fromtimestamp(at / 1000).strftime("%H:%M"))

    if not sources.watched and not sources.outages:
        return None  # nobody was there to see
    wrong = [at for at in (first + (last - first) * n // 40 for n in range(1, 40))
             if all(abs(at - other) > 1_800_000 for other in sources.outages)]
    options = [clock(at) for at in dice.sample(wrong, min(CHOICES - 1, len(wrong)))]
    right = clock(max(first, dice.choice(sources.outages))) if sources.outages else words["never"]
    if sources.outages:
        options[-1:] = [words["never"]]
    return _choice("outage", right, options, dice)


def pool(sources, first, last, dice, language="ja"):
    """Every question the sources support for this night."""
    words, made = WORDING[language], []

    def inside(at):
        return at is not None and first <= at <= last

    merged = [title for _, at, title in sources.pulls if inside(at)]
    other = [title for _, at, title in sources.pulls if not inside(at) and title not in merged]
    made += [_choice("merged", title, other, dice) for title in merged]
    if sources.pulls and sources.whole:
        made.append(_count("merged_count", len(merged), dice))
        made.append(_count("opened_count", sum(1 for at, _, _ in sources.pulls if inside(at)), dice))
    committed = [subject for at, subject in sources.commits if inside(at)]
    before = [subject for at, subject in sources.commits if not inside(at) and subject not in committed]
    made += [_choice("committed", subject, before, dice) for subject in dict.fromkeys(committed)]
    failed = [name for _, bad, name in sources.exits if bad]
    fine = [name for _, bad, name in sources.exits if bad is False and name not in failed]
    made += [_choice("failed", name, fine, dice) for name in dict.fromkeys(failed)]
    if sources.exits and all(bad is not None for _, bad, _ in sources.exits):
        made.append(_count("failed_count", len(failed), dice))
    bad = [title for title, failed in sources.checks if failed]
    good = [title for title, failed in sources.checks if not failed and title not in bad]
    made += [_choice("checks_failed", title, good + [title for title in other if title not in bad], dice)
             for title in dict.fromkeys(bad)]
    if sources.states:
        standing = {state: [name for one, name in sources.states if one == state] for state, _ in sources.states}
        waiting, working = standing.get(WAITS, []), standing.get("working", [])
        others = [name for state, name in sources.states if state not in (WAITS, UNSURE, "working")]
        made += [_choice("waiting", name, [one for one in others + working if one not in waiting], dice)
                 for name in dict.fromkeys(waiting)]
        made += [_choice("at_work", name, [one for one in others + waiting if one not in working], dice)
                 for name in dict.fromkeys(working)]
        if UNSURE not in standing:
            made.append(_count("waiting_count", len(waiting), dice))
    made.append(_outage(sources, first, last, dice, words))
    # The last word of the ledger is the truth only while the night is its last change.
    tasks = {task.title: task for task in sources.tasks if inside(task.at)}
    states = ("finished", "failed", "waits", "working")
    names = [words["failed_state"] if state == "failed" else words[state] for state in states]
    for task in tasks.values():
        made.append({"kind": "task_state", "options": names, "right": states.index(task.state), "task": task.title[:100]})
    waits = [title for title, task in tasks.items() if task.state == "waits"]
    made += [_choice("task_waits", title, [name for name in tasks if name not in waits], dice) for title in waits]
    questions = [question for question in made if question]
    for question in questions:
        question["text"] = words[question["kind"]].format(task=question.pop("task", ""))
    return questions


def pick(questions, count, dice):
    """`count` of them, spread over what they are about and over the kinds:
    whether the report hides what went wrong is asked every night."""
    dice.shuffle(questions)
    picked, used = [], {}
    # Outages are rare, so a question about them waits until the rest had one.
    first = dice.sample(("failures", "open", "results"), 3) + ["recording"]
    for limit in range(1, MAX_EACH + 1):
        for _ in questions:
            for about in first:
                kinds = [q for q in questions if q["kind"] in ABOUT[about] and used.get(q["kind"], 0) < limit and q not in picked]
                kinds.sort(key=lambda q: used.get(q["kind"], 0))
                if kinds and len(picked) < count:
                    picked.append(kinds[0])
                    used[kinds[0]["kind"]] = used.get(kinds[0]["kind"], 0) + 1
    dice.shuffle(picked)
    return picked


def make(home, night, options):
    """Writes the questions of one night, or returns the ones already there."""
    name = f"questions/{night['key']}.json"
    if made := home.get(name):
        return made
    dice = random.Random(home.salt() + night["key"])
    ledger = None
    if options.ledger:
        ledger = ledgers.read(options.ledger, options.ledger_fields)
        if ledger.given:
            say("ledger_given", files=ledger.files, tasks=len(ledger.tasks))
        else:
            say("ledger_schema", files=ledger.files, tasks=len(ledger.tasks), **ledger.fields)
        if ledger.unknown:
            say("ledger_unknown", count=ledger.unknown)
        if ledger.untimed:
            say("ledger_untimed", count=ledger.untimed)
    terminals = known_terminals(home, options.core_state)
    sources = watched(home, gather(terminals, night["from"], night["to"], ledger, options.github),
                      terminals, night["from"], night["to"])
    say("sources", repositories=sources.repositories, commits=len(sources.commits), pulls=len(sources.pulls),
        checks=len(sources.checks), exits=len(sources.exits), states=len(sources.states), tasks=len(sources.tasks))
    if sources.unread:
        say("source_missing", count=sources.unread)
    questions = pool(sources, night["from"], night["to"], dice, options.language)
    asked = pick(questions, options.questions, dice)
    if not asked:
        raise Refusal("no_questions")
    say("questions_made", count=len(questions), asked=len(asked))
    # Of those that will be asked: how many there are to choose from would tell
    # a person how many things failed or were merged.
    for kind in QUESTIONS:
        if number := sum(1 for question in asked if question["kind"] == kind):
            say("question_kind", kind=kind, count=number)
    home.put(name, asked)
    return asked


def every_terminal(home, root=None):
    """What `watch` saw, and what the core's own file says about the rest."""
    known = {row["k"]: row for row in home.rows("watch/terminals.jsonl")}
    for path in sorted(Path(root or core.state_root()).glob("*/terminals.json")):
        try:
            core_id = json.loads(path.with_name("core.json").read_bytes())["id"]
            for record in json.loads(path.read_bytes())["terminals"].values():
                key = terminal_key(core_id, record["address"], record["created_ms"])
                if known.get(key, {}).get("state") != "finished":
                    known[key] = {**known.get(key, {}), **record, "k": key, "core": core_id, "session": path.parent.name,
                                  "own": (record.get("labels") or {}).get(LABEL)}
        except (OSError, ValueError, KeyError, AttributeError, TypeError):
            continue
    return known


def known_terminals(home, root=None):
    return [row for row in every_terminal(home, root).values() if not row.get("own")]
