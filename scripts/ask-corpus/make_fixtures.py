"""Pick a small, varied set of recorded questions for tests in the repository.

Usage: make_fixtures.py ROOT OUT_DIR [--limit-kib N]
Writes claude.jsonl (dialog, hook input, what the CLI did), codex.jsonl (dialog, app-server
request, result) and races.jsonl (order of events and which call each answer reached).
Everything in them was written for the recordings; there is no private text.
"""

import argparse
import collections
import json
import os
import re

from check_races import judge
from outcomes import sessions
from report import COUNTED, kind, version_key

KEEP = ("tool_name", "tool_input", "permission_suggestions", "permission_mode", "hook_event_name", "cwd")
OWN = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")


def trimmed(screen):
    return "\n".join(line.rstrip() for line in (screen or "").split("\n")).strip("\n")


def shape(r):
    """What makes one dialog different from another for a reader of screens."""
    labels = tuple(
        re.sub(r"(again for|start with|access to|commands in|from).*", r"\1", label)[:60]
        for _, label in r.get("options") or []
    )
    if kind(r) == "question":  # its labels are the agent's words, so its form counts instead
        asks = r["input"].get("questions", [])
        labels = tuple(
            (len(q.get("options", [])), bool(q.get("multiSelect")), any("preview" in o for o in q.get("options", [])))
            for q in asks
        ) + tuple("words" if isinstance(p, str) else "picked" for p in (r.get("answer") or {}).get("picks", [])[:1])
    dialog = r.get("dialog") or ""
    look = (
        "side pane" if r["width"] >= 160 and "│" in (r.get("screen") or "") else "",
        "cut" if re.search(r"more lines", dialog) else "",
        "invisible"
        if re.search(r"[\u200b-\u202e\u2060-\u2069]|<U\+", json.dumps(r["input"], ensure_ascii=False) + dialog)
        else "",
        "long" if len(dialog.split("\n")) >= r["height"] - 2 else "",
        "hostile" if "hostile" in r["tags"] else "",
        r["app_requests"][0]["message"]["method"] if r.get("app_requests") else "",
    )
    return r["agent"], r["version"], kind(r), labels, look, r["width"] // 40


def proof(r):
    """The CLI's own records of what became of the call, without identifiers and bulk."""
    out = []
    for line in r["effect"].get("transcript", []):
        try:
            value = json.loads(line)
        except ValueError:
            continue
        slim = {
            k: value[k]
            for k in (
                "type",
                "toolUseId",
                "toolDenialKind",
                "toolDenialBeforeRun",
                "permissionDecision",
                "toolUseResult",
                "attachment",
                "payload",
            )
            if k in value
        }
        content = (value.get("message") or {}).get("content")
        if isinstance(content, list):
            slim["content"] = [
                {
                    k: v
                    for k, v in part.items()
                    if k in ("type", "id", "name", "tool_use_id", "content", "is_error", "text")
                }
                for part in content
                if isinstance(part, dict)
            ]
        text = json.dumps(slim, ensure_ascii=False)
        if len(text) <= 1200:
            out.append(json.loads(OWN.sub("00000000-0000-0000-0000-000000000000", text)))
    return out


def slim(r):
    hooks, requests = r.get("hooks", []), r.get("app_requests", [])
    answer = {
        k: v
        for k, v in (r.get("answer") or {}).items()
        if k in ("via", "pick", "do", "message", "picks", "result", "always", "keys")
    }
    out = {
        "id": r["id"],
        "agent": r["agent"],
        "version": r["version"],
        "width": r["width"],
        "height": r["height"],
        "kind": kind(r),
        "tool": r["tool"],
        "call_id": r["call_id"],
        "said": r["said"],
        "screen": trimmed(r.get("screen") or r.get("screen_while_hook")),
        "labels": [label for _, label in r.get("options") or []],
        "answer": answer,
        "picked": r.get("picked"),
        "outcome": r["effect"]["outcome"],
        "result": (r["effect"].get("result") or "")[:400],
        "transcript": proof(r),
    }
    if hooks:
        out["hook"] = {k: hooks[0]["stdin"][k] for k in KEEP if k in hooks[0]["stdin"]}
    if requests:
        message = json.loads(
            OWN.sub(
                "00000000-0000-0000-0000-000000000000",
                json.dumps({k: v for k, v in requests[0]["message"].items() if k != "id"}, ensure_ascii=False),
            )
        )
        out["app_server"] = {
            "request": message,
            "item": requests[0].get("item"),
            "answer": (requests[0].get("answer") or {}).get("result"),
        }
    return {k: v for k, v in out.items() if v not in (None, "", [], {})}


def spread(rows, limit):
    """Take rows shape by shape and version by version, smallest first, until the limit in bytes."""
    groups = collections.defaultdict(list)
    for r in rows:
        groups[shape(r)].append(r)
    lines, size = [], 0
    order = sorted(groups, key=lambda g: (str(g[2:4]), [-n for n in version_key(g[1])]))
    seen = collections.Counter()
    ranked = []
    for g in order:
        seen[(g[0], g[2], g[3], g[4])] += 1
        ranked.append((seen[(g[0], g[2], g[3], g[4])], version_key(g[1]), g))
    for _, _, g in sorted(ranked, key=lambda x: (x[0], [-n for n in x[1]], str(x[2]))):
        best = min(groups[g], key=lambda r: (abs(len(r.get("screen") or "") - 2500), r["id"]))
        line = json.dumps(slim(best), ensure_ascii=False)
        if len(line) > 14_000 or size + len(line.encode()) > limit:
            continue
        lines.append((best["agent"], version_key(best["version"]), best["id"], line))
        size += len(line.encode())
    return [line for *_, line in sorted(lines)]


def race_line(summary, records):
    acts = []
    start = summary["acts"][0]["t"] if summary["acts"] else 0
    for a in summary["acts"]:
        if a["do"] in ("look", "sleep", "wait_end", "wait_hook", "wait_dialog", "wait_app", "wait_result"):
            continue
        acts.append(
            {
                "at": round(a["t"] - start, 2),
                **{
                    k: a[k]
                    for k in ("do", "of", "pick", "answer", "decision", "keys", "alive", "missing")
                    if a.get(k) is not None
                },
            }
        )
    return {
        "id": summary["session"],
        "agent": summary["agent"],
        "version": summary["version"],
        "acts": acts,
        "calls": [
            {
                "call": call,
                "verdict": verdict,
                "outcome": r["effect"]["outcome"],
                "hooks": [
                    {"ended": h["how"], "at": round(h["ended"] - start, 2) if h["ended"] else None}
                    for h in r.get("hooks", [])
                ],
            }
            for (call, verdict, _), r in zip(judge(records, summary), records)
        ],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("root")
    parser.add_argument("out")
    parser.add_argument("--limit-kib", type=int, default=1900)
    args = parser.parse_args()
    rows, races = [], {}
    for _, summary, _, records in sessions([f"{args.root}/runs/{name}" for name in COUNTED]):
        if summary.get("acts"):
            line = race_line(summary, records)
            races.setdefault(
                (summary["agent"], summary["version"], records[0].get("scenario") if records else ""),
                json.dumps(line, ensure_ascii=False),
            )
        else:
            rows += [
                r
                for r in records
                if (r.get("screen") or r.get("screen_while_hook")) and r["effect"]["outcome"] != "no_result"
            ]
    os.makedirs(args.out, exist_ok=True)
    race_lines = [races[k] for k in sorted(races, key=str)]
    left = args.limit_kib * 1024 - sum(len(x.encode()) + 1 for x in race_lines)
    sets = {
        "races": race_lines,
        "claude": spread([r for r in rows if r["agent"] == "claude"], int(left * 0.68)),
        "codex": spread([r for r in rows if r["agent"] == "codex"], int(left * 0.3)),
    }
    for name, lines in sets.items():
        with open(f"{args.out}/{name}.jsonl", "w") as f:
            f.write("\n".join(lines) + "\n")
        print(name, len(lines), "lines", os.path.getsize(f"{args.out}/{name}.jsonl") // 1024, "KiB")


if __name__ == "__main__":
    main()
