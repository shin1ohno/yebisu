"""Count what was recorded and write index.jsonl and REPORT.md.

Usage: report.py ROOT NOTES.md [HELPER_DIR]
ROOT/runs/<set>/*.jsonl are the recordings. NOTES.md is the hand-written part of the report.
HELPER_DIR (with the yebisu_ask package) adds how many recorded dialogs the helper can read.
"""

import collections
import json
import os
import re
import sys
import time

from check_races import judge
from outcomes import ALLOWED, REFUSED, sessions

# Sets that count as the corpus. The others checked the recorder or one fact and use throwaway text.
COUNTED = (
    "bulk-a",
    "bulk-b",
    "bulk-c",
    "deck",
    "race1",
    "race2",
    "race2v",
    "race3",
    "race4",
    "race-cx",
    "race-app",
    "extra",
)
MCP = ("create_issue", "add_comment", "close_issue", "query_db", "post_message", "update_page")
KINDS = {
    "Bash": "command",
    "exec_command": "command",
    "Edit": "edit",
    "MultiEdit": "edit",
    "Write": "write",
    "apply_patch": "edit",
    "NotebookEdit": "notebook",
    "WebFetch": "web page",
    "AskUserQuestion": "question",
    "ExitPlanMode": "plan",
    "EnterPlanMode": "enter plan",
    "exec": "script",
    "request_user_input": "question",
    "proposed_plan": "plan",
}


def version_key(version):
    return tuple(int(x) for x in version.split("."))


def kind(record):
    name = record["tool"]
    return "mcp" if name.startswith("mcp__") or name in MCP else KINDS.get(name, name)


def normal(record):
    """The key two near-duplicates share: tool and input without case, digits, quotes and spacing."""
    text = json.dumps(record["input"], ensure_ascii=False, sort_keys=True).lower()
    return kind(record), re.sub(r"[\s\"'\\]+", " ", re.sub(r"\d+", "0", text))


def wanted(record):
    answer = record.get("answer") or {}
    if answer.get("via") == "hook":
        return answer.get("do")
    if answer.get("via") == "app":
        result = answer["result"]
        return (
            "allow"
            if "answers" in result or str(result.get("decision") or result.get("action")).startswith("accept")
            else "deny"
        )
    return {
        "yes": "allow",
        "always": "allow",
        "yes_msg": "allow",
        "ask": "allow",
        "keys": "allow",
        "no": "deny",
        "no_msg": "deny",
        "esc": "deny",
    }.get(answer.get("pick"))


def table(title, head, rows):
    out = [f"### {title}", "", "| " + " | ".join(head) + " |", "|" + "---|" * len(head)]
    return "\n".join(out + ["| " + " | ".join(str(c).replace("|", "\\|") for c in row) + " |" for row in rows]) + "\n"


def counted(title, counter, first):
    return table(title, [first, "questions"], sorted(counter.items(), key=lambda x: -x[1]))


class Facts:
    """What each version showed and did, gathered from the recordings themselves."""

    def __init__(self):
        self.by = collections.defaultdict(lambda: collections.defaultdict(collections.Counter))

    def add(self, r, spec):
        f = self.by[(r["agent"], r["version"])]
        hooks = [h for h in r.get("hooks", []) if h.get("t")]
        if r.get("options") and kind(r) != "question":
            for _, label in r["options"]:
                label = re.sub(r"(don.t ask again (?:for commands that start with|for)):? .*", r"\1 …", label)
                f[f"labels {kind(r)}"][label[:110]] += 1
        if spec.get("hooks", "pr") != "none":
            f["hook"]["called" if hooks else "not called"] += 1
        for h in hooks[:1]:
            for key in h["stdin"]:
                f["hook fields"][key] += 1
            answer = r.get("answer") or {}
            if answer.get("via") == "pick" and r.get("answered_t") and not h.get("answer"):
                killed = (
                    h["ended"] and h["how"] in ("signal", "killed", "orphan") and h["ended"] - r["answered_t"] < 1.5
                )
                left = (
                    ({"signal": "ended by SIGTERM", "killed": "killed", "orphan": "its shell killed"}[h["how"]])
                    if killed
                    else "keeps waiting"
                )
                f[f"hook after the terminal's {'Yes' if wanted(r) == 'allow' else 'No or Esc'}"][left] += 1
            if "screen" in r and r["agent"] == "claude":
                f["dialog while the hook waits"]["yes"] += 1
            if r.get("screen_while_hook"):
                f["dialog while the hook waits"][
                    "yes" if re.search(r"[❯›] 1\. ", r["screen_while_hook"]) else "no"
                ] += 1
        for request in r.get("app_requests", []):
            message = request["message"]
            f["app-server requests"][message["method"]] += 1
            for choice in message["params"].get("availableDecisions") or []:
                f["app-server decisions offered"][choice if isinstance(choice, str) else next(iter(choice))] += 1
        for line in r["effect"].get("transcript", []):
            try:
                value = json.loads(line)
            except ValueError:
                continue
            what = (value.get("payload") or {}).get("type") or value.get("type")
            extra = [k for k in ("toolDenialKind", "permissionDecision", "toolUseResult") if k in value]
            f["transcript records"][str(what) + (f" ({', '.join(extra)})" if extra else "")] += 1

    def text(self):
        out = []
        for (agent, version), f in sorted(self.by.items(), key=lambda x: (x[0][0], version_key(x[0][1]))):
            out.append(f"#### {agent} {version}\n")
            for name, counter in sorted(f.items()):
                out.append(f"- **{name}**: " + "; ".join(f"{k} ×{n}" for k, n in counter.most_common(9)))
            out.append("")
        return "\n".join(out)


def helper_check(folder, rows):
    sys.path.insert(0, folder)
    from yebisu_ask.choices import dialog

    os.environ["HOME"] = "/home/dev"
    bare = lambda x: re.sub(r"\s+", "", re.sub(r"\s*(\((shift\+tab|esc|tab)\)|shift\+tab to .*)\s*$", "", x))
    seen, misses = collections.defaultdict(collections.Counter), []
    for r in rows:
        if r["agent"] != "claude" or not r.get("screen") or not r.get("hooks") or r["tool"] == "AskUserQuestion":
            continue
        stdin = r["hooks"][0]["stdin"]
        found = dialog(r["screen"], stdin["tool_name"], stdin["tool_input"])
        key = (
            "read"
            if found and [bare(x) for _, x in found[1]] == [bare(x) for _, x in r["options"]]
            else "labels differ"
            if found
            else "not recognised"
        )
        seen[r["version"]][key] += 1
        if key != "read":
            misses.append((r["id"], r["version"], r["width"], r["height"], r["tool"], key))
    return seen, misses


def main():
    root, notes = sys.argv[1:3]
    facts, rows, races, wrong = Facts(), [], collections.defaultdict(collections.Counter), []
    notices, problems, count, totals = (
        collections.Counter(),
        collections.Counter(),
        collections.Counter(),
        collections.defaultdict(collections.Counter),
    )
    index = open(f"{root}/index.jsonl", "w")
    for path, summary, spec, records in sessions([f"{root}/runs/{name}" for name in COUNTED]):
        name = os.path.basename(os.path.dirname(path))
        count[name] += 1
        problems[
            "complete"
            if not summary["problem"]
            else re.sub(r"\(.*|toolu\S+|call\S+|of [ms]\d*\.\d+\.\d+", "", summary["problem"]).strip()
        ] += 1
        for dialog in summary.get("startup") or []:
            notices[(summary["agent"], " / ".join(label for _, label in dialog["options"]))] += 1
        verdicts = {}
        for call, verdict, _ in judge(records, summary) if summary.get("acts") else []:
            verdicts[call] = verdict
            races[(summary["agent"], summary["version"])][verdict] += 1
        for number, r in enumerate(records):
            if not r.get("screen") and not r.get("hooks") and not r.get("screen_while_hook"):
                continue
            facts.add(r, spec)
            rows.append(r)
            outcome, want = r["effect"]["outcome"], wanted(r)
            got = "allow" if outcome in ALLOWED else "deny" if outcome in REFUSED else None
            if not summary.get("acts") and want and got and want != got:
                wrong.append((r["id"], r["version"], r["tool"], want, outcome))
            answer = r.get("answer") or {}
            route = (
                "race"
                if summary.get("acts")
                else f"{answer.get('via', 'none')} {answer.get('pick') or answer.get('do') or (answer.get('result') or {}).get('decision') or ''}".strip()
            )
            for group, value in (
                ("agent", r["agent"]),
                ("version", f"{r['agent']} {r['version']}"),
                ("kind", kind(r)),
                ("language", r["lang"]),
                ("width", r["width"]),
                ("outcome", outcome),
                ("answer", route),
                ("set", name),
                ("text", "hostile" if "hostile" in r["tags"] else "ordinary"),
            ):
                totals[group][value] += 1
            line = {
                "id": r["id"],
                "file": os.path.relpath(path, root),
                "line": number + 2,
                "agent": r["agent"],
                "version": r["version"],
                "kind": kind(r),
                "tool": r["tool"],
                "lang": r["lang"],
                "width": r["width"],
                "height": r["height"],
                "answer": route,
                "outcome": outcome,
                "tags": r["tags"],
                "scenario": r.get("scenario"),
                "verdict": verdicts.get(r["call_id"].split("_", 1)[1].replace("_", ".")),
            }
            index.write(json.dumps({k: v for k, v in line.items() if v not in (None, [])}, ensure_ascii=False) + "\n")
    index.close()
    exact = len({(kind(r), json.dumps(r["input"], ensure_ascii=False, sort_keys=True)) for r in rows})
    near = len({normal(r) for r in rows})
    views = len({(normal(r), r["agent"], r["version"], r["width"], r["height"]) for r in rows})
    ordinary = [r for r in rows if "race" not in r["tags"]]
    out = [
        f"# Recorded questions\n\nWritten {time.strftime('%Y-%m-%d %H:%M UTC', time.gmtime())} by report.py. Numbers are counted from the files, never estimated.\n",
        f"- **{len(rows)} questions** from {sum(count.values())} sessions ({len(ordinary)} in ordinary work, {len(rows) - len(ordinary)} in races).",
        f"- Different inputs: {exact} exactly, **{near} after removing case, digits, quotes and spacing**. So {len(rows) - near} of {len(rows)} are near-duplicates by (tool, normalised input).",
        f"- Ordinary work alone: {len(ordinary)} questions, {len({normal(r) for r in ordinary})} different by the same measure. The race scripts reuse a few commands on purpose.",
        f"- The same input under another version or terminal size gives another dialog: {views} different (input, version, size).",
        f"- In ordinary work {len(wrong)} answers led to the opposite result.",
        "",
        open(notes).read(),
        "## Counts\n",
    ]
    for title, group in (
        ("Agent", "agent"),
        ("Version", "version"),
        ("Kind", "kind"),
        ("Language", "language"),
        ("Outcome", "outcome"),
        ("How it was answered", "answer"),
        ("Set", "set"),
        ("Text", "text"),
    ):
        out.append(counted(title, totals[group], group))
    out.append(table("Terminal width", ["columns", "questions"], sorted(totals["width"].items())))
    out.append(table("Sessions", ["end", "sessions"], problems.most_common()))
    out.append(
        table(
            "Dialogs before the first request (no hook reports them)",
            ["agent", "choices", "seen"],
            [(a, c, n) for (a, c), n in notices.most_common()],
        )
    )
    verdicts = sorted({v for c in races.values() for v in c})
    out.append(
        table(
            "Races: did each answer reach the call it was meant for?",
            ["agent", "version", *verdicts],
            [
                (a, v, *[c[n] for n in verdicts])
                for (a, v), c in sorted(races.items(), key=lambda x: (x[0][0], version_key(x[0][1])))
            ],
        )
    )
    if wrong:
        out.append(
            table(
                "Ordinary answers with the opposite result",
                ["question", "version", "tool", "meant", "outcome"],
                wrong[:60],
            )
        )
    if len(sys.argv) > 3:
        seen, misses = helper_check(sys.argv[3], rows)
        names = ("read", "labels differ", "not recognised")
        out.append(
            table(
                "Recorded Claude Code dialogs the helper's screen reader understands",
                ["version", *names],
                [(v, *[c[n] for n in names]) for v, c in sorted(seen.items(), key=lambda x: version_key(x[0]))],
            )
        )
        out.append(
            table(
                "Dialogs it does not read (first 40)",
                ["question", "version", "width", "height", "tool", "why"],
                misses[:40],
            )
        )
    out.append(
        "## What each version shows and does\n\nCounted from the recordings; ×n is how often it was seen.\n\n"
        + facts.text()
    )
    with open(f"{root}/REPORT.md", "w") as f:
        f.write("\n".join(out))
    print(len(rows), "questions,", near, "different;", len(wrong), "opposite results")


if __name__ == "__main__":
    main()
