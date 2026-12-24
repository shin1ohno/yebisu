"""One line per CLI version from the race recordings: what waits together, what ends a hook, what survives.

Usage: version_facts.py RUNS_DIR...    Prints two Markdown tables.
"""

import collections
import sys

from outcomes import ALLOWED, sessions
from report import version_key


def call_of(ident):
    return ident.split("_", 1)[1].replace("_", ".") if ident else None


PLAIN = (
    "late-allow",
    "late-deny",
    "late-allow-at-once",
    "late-allow-same-command",
    "stale-other-command",
    "stale-continue-false",
    "stale-answer-next-question",
    "stale-answer-same-question",
)


def after_late(summary, records):
    """What the question on the screen did when an old hook answered: untouched, refused or ran."""
    acts = summary["acts"]
    late = next((n for n, a in enumerate(acts) if a["do"] == "hook" and not a.get("missing")), None)
    look = next((a for a in acts[late or 0 :] if a["do"] == "look"), None)
    if late is None or look is None:
        return None
    others = [
        r
        for r in records
        if call_of(r["call_id"]) != acts[late]["of"] and r["effect"].get("result_t", float("inf")) > acts[late]["t"]
    ]
    done = [r for r in others if r["effect"].get("result_t", float("inf")) < look["t"]]
    if done:
        return "ran unasked" if done[0]["effect"]["outcome"] in ALLOWED else "refused"
    if not look["dialog"]:
        return "ran unasked" if others and others[0]["effect"]["outcome"] in ALLOWED else "closed"
    allowed = {a.get("of") for a in acts if a["do"] == "pick" and a.get("pick") == "yes" and a["t"] > look["t"]}
    lost = any(call_of(r["call_id"]) in allowed and r["effect"]["outcome"] == "interrupted" for r in others)
    return "stays, but its Yes does not run" if lost else "untouched"


def main():
    facts = collections.defaultdict(lambda: collections.defaultdict(collections.Counter))
    for _, summary, spec, records in sessions(sys.argv[1:]):
        f = facts[(summary["agent"], summary["version"])]
        by = {call_of(r["call_id"]): r for r in records}
        acts, race = summary.get("acts"), spec.get("scenario")
        got = lambda call: by[call]["effect"]["outcome"] if call in by else "never asked"
        for r in records:
            answer, hook = r.get("answer") or {}, (r.get("hooks") or [None])[0]
            if (
                not acts
                and hook
                and hook.get("t")
                and answer.get("via") == "pick"
                and not hook.get("answer")
                and r["agent"] == "claude"
                and r.get("answered_t")
            ):
                ended = (
                    hook["ended"]
                    and hook["how"] in ("signal", "killed", "orphan")
                    and hook["ended"] - r["answered_t"] < 1.5
                )
                name = {
                    "yes": "Yes",
                    "always": "Yes",
                    "yes_msg": "Yes",
                    "ask": "Yes",
                    "no": "No, Esc",
                    "esc": "No, Esc",
                    "no_msg": "No with text",
                }.get(answer.get("pick"))
                if name:
                    f[f"after {name}"]["ends" if ended else "waits on"] += 1
            for line in r["effect"].get("transcript", []):
                for mark in (
                    "call-started",
                    "declined-call",
                    "hook_permission_decision",
                    "toolDenialKind",
                    '"permissionDecision"',
                ):
                    if mark in line:
                        f["records"][mark.strip('"')] += 1
        if not acts:
            continue
        looks = [a for a in acts if a["do"] == "look"]
        alive = lambda look: len({h["of"] for h in look["hooks"] if h["alive"] and h["of"]})
        if race == "two-second-hook-first" and looks:
            f["two calls at once"][f"{alive(looks[0])} hook(s) waiting"] += 1
        if race == "subagent-and-main" and looks:
            f["subagent and main"][f"{max(map(alive, looks[:2]))} hook(s) waiting"] += 1
        column = {
            "stale-interrupt": "late interrupt",
            "stale-rule-after-yes": "late rule",
            "stale-mode-edits": "late acceptEdits",
            "stale-mode-default": "late default mode",
            "stale-plan-default": "late default mode",
        }.get(race, "late plain answer" if race in PLAIN else None)
        if column:
            f[column][after_late(summary, records) or "not reached"] += 1
        if race == "terminal-closes":
            f["terminal closed"]["hook lives on" if looks and alive(looks[0]) else "hook ends"] += 1
            f["terminal closed"]["late allow ran" if got("m.0.1") in ALLOWED else "late allow did nothing"] += 1
        if race == "agent-killed":
            f["agent killed"]["hook lives on" if looks and alive(looks[0]) else "hook ends"] += 1
            f["agent killed"]["late allow ran" if got("m.0.1") in ALLOWED else "late allow did nothing"] += 1
        if race == "hook-times-out" and looks:
            f["hook timeout"]["dialog stays" if looks[0]["dialog"] else "no dialog"] += 1
    tables = {
        "Waiting hooks": (
            "two calls at once",
            "subagent and main",
            "after Yes",
            "after No, Esc",
            "after No with text",
            "terminal closed",
            "agent killed",
            "hook timeout",
            "records",
        ),
        "What a late hook answer did to the next question": (
            "late plain answer",
            "late interrupt",
            "late rule",
            "late acceptEdits",
            "late default mode",
        ),
    }
    for title, names in tables.items():
        print(f"### {title}\n\n| version | " + " | ".join(names) + " |\n|" + "---|" * (len(names) + 1))
        for (agent, version), f in sorted(facts.items(), key=lambda x: (x[0][0], version_key(x[0][1]))):
            if any(f[name] for name in names):
                cells = [
                    "; ".join(f"{k} ×{n}" if name != "records" else k for k, n in f[name].most_common()) or "-"
                    for name in names
                ]
                print(f"| {agent} {version} | " + " | ".join(cells) + " |")
        print()


if __name__ == "__main__":
    main()
