#!/usr/bin/env python3
"""Puts the results of several builds side by side: scenario, language, what arrived where, pass or fail.

    table.py --suite suites/public.json --out DIR results-old/results.json results-new/results.json

Writes DIR/table.json for a page and prints the same as Markdown for a job summary.
"""
import argparse
from collections import Counter
import json
from pathlib import Path
import sys

import received
import suite as suites

WORDS = {"pass": "pass", "fail": "**FAIL**", "unstable": "**FAIL** (one of two tries)", "blocked": "not driven",
         "missing": "not played"}


def words_of(text):
    """What a field should show, or either of what it may."""
    return " or ".join(text) if isinstance(text, list) else text or "nothing"


def expected_of(scenario):
    expect = scenario["expect"]
    words = [f"{name}: {received.shown(received.joined(items))}" for name, items in expect.get("terminals", {}).items()
             if items]
    fields = dict(expect.get("fields", {}))
    for step in scenario["steps"]:
        if isinstance(step, dict):
            words.append(f"{step['field']} shows {words_of(step['shows'])}")
    words += [f"{name} shows {words_of(text)}" for name, text in fields.items()]
    return "; ".join(words) or "nothing anywhere"


def got_of(result):
    """What arrived, in the words of `expected_of`."""
    if result["verdict"] in ("blocked", "missing"):
        return "; ".join(result["problems"])
    words = [f"{name}: {received.shown(items)}" for name, items in result["arrived"].items() if items]
    if any(problem.endswith("show it right") for problem in result["problems"]):
        words[-1] += " (a line editor would show it right)"
    words += [problem for problem in result["problems"] if problem.startswith("the shortcut")]
    words += [f"{look['field']} shows {'no field' if look['shows'] is None else look['shows'] or 'nothing'}"
              for look in result["fields"]]
    return "; ".join(words) or "nothing anywhere"


def merge(suite, results):
    """{"suite", "builds", "rows"}: one row per scenario of the file, one cell per build."""
    builds = [{key: result.get(key) for key in ("build", "commit", "run", "runtime", "error")} for result in results]
    known = [{entry["id"]: entry for entry in result["scenarios"]} for result in results]
    rows = []
    for scenario in suite["scenarios"]:
        cells = []
        for played in known:
            entry = played.get(scenario["id"], {"verdict": "missing", "problems": ["not played"]})
            cells.append({"verdict": entry["verdict"], "got": got_of(entry), "problems": entry["problems"],
                          "arrived": entry.get("arrived"), "fields": entry.get("fields")})
        rows.append({"id": scenario["id"], "about": scenario.get("about", ""), "note": scenario.get("note", ""),
                     "language": suites.languages_of(scenario)[0], "surface": scenario["surface"],
                     "pace": scenario.get("pace", "person"), "steps": scenario["steps"],
                     "expected": expected_of(scenario), "builds": cells})
    return {"format": 1, "suite": suite["name"], "builds": builds, "rows": rows}


def cell(text):
    for old, new in (("&", "&amp;"), ("<", "&lt;"), ("|", "\\|"), ("\r", "␍"), ("\n", "␊"), ("`", "&#96;")):
        text = text.replace(old, new)
    return text


def tally(rows, index, key):
    """`ja 5/8` for each value of `key`: passed of those that could be driven."""
    passed, driven = Counter(), Counter()
    for row in rows:
        verdict = row["builds"][index]["verdict"]
        if verdict in ("pass", "fail", "unstable"):
            driven[row[key]] += 1
            passed[row[key]] += verdict == "pass"
    return ", ".join(f"{name} {passed[name]}/{driven[name]}" for name in sorted(driven)) or "nothing was driven"


def markdown(table):
    lines = [f"## Typing on real UIKit: {cell(table['suite'])}", "",
             "Simulator only: it proves nothing about an iPad with a Magic Keyboard.", ""]
    for index, build in enumerate(table["builds"]):
        count = Counter(row["builds"][index]["verdict"] for row in table["rows"])
        failed = count["fail"] + count["unstable"]
        lines += [f"**{cell(build['build'])}** ({cell((build['commit'] or 'commit unknown')[:12])}): {count['pass']} "
                  f"passed, {failed} failed, {count['blocked']} not driven, {count['missing']} not played",
                  "", f"- by language: {tally(table['rows'], index, 'language')}",
                  f"- by surface: {tally(table['rows'], index, 'surface')}", ""]
        if build["error"]:
            lines += [f"- the run ended early: {cell(build['error'])[:600]}", ""]
    names = [cell(build["build"]) for build in table["builds"]]
    head = ["Scenario", "Language", "Expected"]
    head += [f"{name}: {what}" for name in names for what in ("arrived", "result")]
    lines += ["| " + " | ".join(head) + " |", "|" + "---|" * len(head)]
    for row in table["rows"]:
        note = f" ({cell(row['note'])})" if row["note"] else ""
        cells = [cell(row["id"]) + note, row["language"], cell(row["expected"])]
        for build in row["builds"]:
            cells += [cell(build["got"])[:300], WORDS[build["verdict"]]]
        lines.append("| " + " | ".join(cells) + " |")
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--suite", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("results", nargs="+", type=Path)
    args = parser.parse_args()
    try:
        suite = suites.load(args.suite)
    except suites.SuiteError as error:
        print(error, file=sys.stderr)
        return 1
    results = [json.loads(path.read_text(encoding="utf-8")) for path in args.results if path.is_file()]
    if not results:
        print("there is no result to show", file=sys.stderr)
        return 1
    table = merge(suite, sorted(results, key=lambda result: (result["build"] != "old", result["build"])))
    args.out.mkdir(parents=True, exist_ok=True)
    (args.out / "table.json").write_text(json.dumps(table, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    text = markdown(table)
    (args.out / "table.md").write_text(text, encoding="utf-8")
    print(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
