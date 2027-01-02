#!/usr/bin/env python3
"""Prints what watch/Watch.m wrote down: every key and every call of UIKit, in order.

    callbacks.py callbacks/ja.terminal.fast-1.jsonl

One line each: milliseconds since the first key, `>` for every call it happened inside of, the event, what it carried.
A press that waited says for how long.
"""
import argparse
import json
from pathlib import Path
import sys

NAMES = {40: "return", 41: "escape", 42: "delete", 43: "tab", 44: "space", 57: "caps", 79: "right", 80: "left",
         81: "down", 82: "up", 144: "kana", 145: "eisu", 224: "control", 225: "shift", 226: "option", 227: "command"}
MODIFIERS = ((1 << 18, "control-"), (1 << 19, "option-"), (1 << 17, "shift-"), (1 << 20, "command-"))


def read(path):
    """The lines, without one that was cut off when the app ended."""
    found = []
    for text in Path(path).read_text(encoding="utf-8", errors="replace").splitlines():
        try:
            found.append(json.loads(text))
        except ValueError:
            continue
    return found


def key_name(key):
    usage = key["usage"]
    if usage in NAMES:
        name = NAMES[usage]
    else:
        name = key["characters"] or f"usage {usage}"
        if 4 <= usage <= 29 and not key["characters"].isascii():
            name = chr(ord("a") + usage - 4)
    held = "".join(word for bit, word in MODIFIERS if key["modifiers"] & bit) if usage < 224 else ""
    return held + name


def held_long(lines, limit=400):
    """The character keys that were down for more than `limit` ms: UIKit repeats such a letter. No scenario asks for
    that with a key it only types, so it is the machine that was busy."""
    found, down = [], {}
    for line in lines:
        for key in line.get("keys", []):
            if line["event"] == "down" and key["usage"] < 224:
                down[key["usage"]] = line["t"]
            elif line["event"] == "up" and key["usage"] in down:
                held = line["t"] - down.pop(key["usage"])
                if held > limit:
                    found.append(f"{key_name(key)} was down for {held:.0f} ms")
    return found


def misrouted(lines):
    """What is wrong with the app's answers to "is text marked?", as sentences.

    herdr-uikit asks once for every key that goes down, before it hands the key on; with text marked the app answers
    none there, so that its core hears of the key first. Every other question is UIKit's and gets the truth.
    """
    wrong, waiting, name = [], 0, ""
    for index, line in enumerate(lines):
        event = line["event"]
        if event == "down":
            named = [key_name(key) for key in line["keys"] if key["usage"] < 224]
            waiting, name = len(named), "+".join(named)
        elif event == "app":
            uikit = index + 1 < len(lines) and lines[index + 1]["event"] == "asked"
            if waiting and not uikit:
                waiting -= 1
                if line["marked"] and not line["routes"]:
                    wrong.append(f"{name}: went to UIKit unheard, text was marked")
            elif line["marked"] and line["routes"]:
                wrong.append(f"after {name}: {'UIKit' if uikit else 'somebody'} was told that no text is marked")
        elif event != "asked":
            waiting = 0
    return wrong


def detail(line):
    words = []
    if "keys" in line:
        words += [key_name(key) for key in line["keys"]]
        if line.get("late", 0) >= 20:
            words.append(f"(waited {line['late']:.0f} ms)")
    if "string" in line:
        words.append(json.dumps(line["string"], ensure_ascii=False))
    if "view" in line:
        words.append(line["view"])
    if "marked" in line:
        words.append("marked" if line["marked"] else "nothing marked")
    if line.get("routes"):
        words.append("(answered none: a press is routed)")
    if "x" in line:
        words.append(f"{line['x']:.0f},{line['y']:.0f}")
    return " ".join(words)


def render(lines, questions=False):
    first = next((line["t"] for line in lines if line["event"] == "down"), lines[0]["t"] if lines else 0)
    out, now = [], first
    for line in lines:
        # The app's own lines have no time: they stand where they were written.
        now = line.setdefault("t", now)
        if line["event"] in ("app", "asked") and not questions:
            continue
        depth = line["in"].count(">") + 1 if line.get("in") else 0
        out.append(f"{line['t'] - first:9.1f}  {'  ' * depth}{line['event']} {detail(line)}".rstrip())
    return "\n".join(out) + "\n"


def marked_at(lines):
    """[(key, what UIKit had marked when it went down)] for every key with Command or Control: what was on the screen
    when a shortcut left it."""
    marked, found = "", []
    for line in lines:
        if line["event"] == "setMarkedText":
            marked = line["string"] or ""
        elif line["event"] in ("unmarkText", "insertText"):
            marked = ""
        elif line["event"] == "down":
            found += [(key_name(key), marked) for key in line["keys"]
                      if key["usage"] < 224 and key["modifiers"] & (1 << 18 | 1 << 20)]
    return found


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("files", nargs="+", type=Path)
    parser.add_argument("--questions", action="store_true", help="also who asked whether text is marked")
    args = parser.parse_args()
    for path in args.files:
        lines = read(path)
        sys.stdout.write(f"# {path.name}\n" + render(lines, args.questions))
        sys.stdout.writelines(f"WRONG ANSWER {problem}\n" for problem in misrouted(lines))


if __name__ == "__main__":
    main()
