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
         81: "down", 82: "up", 224: "control", 225: "shift", 226: "option", 227: "command"}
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
    if "x" in line:
        words.append(f"{line['x']:.0f},{line['y']:.0f}")
    return " ".join(words)


def render(lines):
    first = next((line["t"] for line in lines if line["event"] == "down"), lines[0]["t"] if lines else 0)
    out = []
    for line in lines:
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
    for path in parser.parse_args().files:
        sys.stdout.write(f"# {path.name}\n" + render(read(path)))


if __name__ == "__main__":
    main()
