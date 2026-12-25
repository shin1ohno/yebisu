#!/usr/bin/env python3
"""Makes a readable report of the probe's JSONL files.

    python3 report.py TRACE.jsonl [...] [--scenario PART] [--markers]

One block per scenario. A line is: sequence number, run loop turn since the last typed key, milliseconds since it,
what was on the stack (`P` sendEvent > pressesBegan, and so on), what ran the turn, the callback, the text after it.
"""
import argparse
import gzip
import json
from pathlib import Path
import sys

CHANGES = {"insertText", "setMarkedText", "unmarkText", "deleteBackward", "replaceRange", "setSelectedTextRange",
           "insertDictationResult"}
SHORT = {"sendEvent": "S", "pressesBegan": "B", "pressesChanged": "C", "pressesEnded": "E", "pressesCancelled": "X",
         "becomeFirstResponder": "become", "resignFirstResponder": "resign", "act": "act", "act.late": "late", "act.told": "told"}
QUIET = {"pressesBegan.return", "pressesEnded.return", "pressesChanged.return", "pressesCancelled.return",
         "sendEvent.return", "act.return", "calls", "becomeFirstResponder.return", "query"}


def lines(path):
    opened = gzip.open if Path(path).suffix == ".gz" else open
    with opened(path, "rt", encoding="utf-8") as stream:
        for text in stream:
            yield json.loads(text)


def scenarios(path):
    """[(name, [line, ...])] in the order they ran."""
    found = []
    for line in lines(path):
        if line["event"] == "scenario":
            found.append((line["name"], []))
        if found:
            found[-1][1].append(line)
    return found


def key(press):
    if "usage" not in press:
        return f"type={press.get('type')}"
    return (f"usage={press['usage']} chars={press['characters']!r} unmodified={press['unmodified']!r}"
            + (f" mods={press['modifiers']:#x}" if press["modifiers"] else ""))


def detail(line):
    event = line["event"]
    if event in CHANGES:
        words = []
        if "string" in line:
            words.append(repr(line["string"]))
        if event == "setMarkedText":
            words.append(f"selected={line['selected']}")
        if line.get("range") is not None:
            words.append(f"range={line['range']}")
        words.append(f"marked {line['marked_before']}->{line['marked']}")
        return " ".join(words)
    if event.startswith("presses") or event.startswith("controller.presses"):
        return "; ".join(key(press) for press in line.get("presses", []))
    if event == "notification":
        return line["name"].replace("UIKeyboard", "").replace("Notification", "") + (
            f" {line['object']['identifier']}" if "object" in line else f" {line['frame']}")
    if event.startswith("native."):
        shown = "; ".join(key(press) for press in line.get("presses", []))
        return shown or f"{line['string']!r} marked={line['marked']}"
    if event == "sent":
        return f"{line['string']!r} after {line['after']}"
    if event == "marker":
        return f"{line['kind']} of {line['of']}"
    return " ".join(f"{name}={line[name]}" for name in ("action", "note", "result", "mode", "characters", "input",
                                                       "leaving", "visible", "activity", "timestamp")
                    if name in line)


def evidence(block):
    """Whether an input method composed: a marked text, or Hangul or kana from Latin keys without one."""
    changes = [line for line in block if line["event"] in CHANGES]
    marks = [line["string"] for line in changes if line["event"] == "setMarkedText" and line["string"]]
    inserts = [line["string"] for line in changes if line["event"] == "insertText"]
    foreign = [text for text in inserts if any(ord(letter) > 0x2FF for letter in text)]
    ready = next((line for line in block if line["event"] == "scenario.ready"), {})
    return {"marked": marks, "inserted": inserts, "composed": bool(marks) or bool(foreign),
            "final": block[-1].get("text"), "visible": block[-1].get("visible"), "source": (ready.get("mode") or {}).get("identifier")}


def block_text(name, block, markers):
    facts = evidence(block)
    out = [f"## {name}  source={facts['source']}  composed={'yes' if facts['composed'] else 'NO'}  "
           f"final={facts['final']!r}  visible={facts['visible']!r}"]
    start = next((index for index, line in enumerate(block) if line["event"] == "scenario.ready"), 0)
    turn, clock = block[start]["turn"], block[start]["t"]
    language = None
    for line in block[start:]:
        event = line["event"]
        if event in QUIET or (event in ("marker", "loop") and not markers):
            continue
        if event == "note":
            turn, clock = line["turn"], line["t"]
            out.append(f"  {line['seq']:>6} ---- {line['note']}")
            continue
        now = (line.get("app_language"), line.get("view_language"))
        if now != language:
            language = now
            out.append(f"  {line['seq']:>6}      language app={now[0]} view={now[1]} first={line.get('first')}")
        inside = ">".join(SHORT.get(part, part) for part in line.get("in", []))
        where = f"[{inside or '-'} {line.get('origin', '')}]".replace(" ]", "]")
        view = f"v{line['on']}" if line.get("on") is not None else f"v{line.get('view')}"
        text = f" text={line.get('text')!r}" if event in CHANGES or event.startswith("act") else ""
        out.append(f"  {line['seq']:>6} +{line['turn'] - turn}t {line['t'] - clock:7.1f}ms {view} {where} {event} "
                   f"{detail(line)}{text}")
    return "\n".join(out) + "\n"


def render(paths, wanted="", markers=False):
    """(report text, {scenario: evidence}) of the JSONL files."""
    parts, found = [], {}
    for path in paths:
        parts.append(f"# {Path(path).name}\n")
        for name, block in scenarios(path):
            if wanted in name:
                parts.append(block_text(name, block, markers))
                found[name] = evidence(block)
    return "\n".join(parts), found


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("traces", nargs="+")
    parser.add_argument("--scenario", default="", help="only scenarios whose name contains this")
    parser.add_argument("--markers", action="store_true", help="show the async and delay-0 markers")
    args = parser.parse_args()
    sys.stdout.write(render(args.traces, args.scenario, args.markers)[0])


if __name__ == "__main__":
    main()
