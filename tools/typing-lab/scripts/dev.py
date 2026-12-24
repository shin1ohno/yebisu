#!/usr/bin/env python3
"""Recorder scripts for every program of the farm that takes typed text, with
real sentences of rotating typists (IDs of Dhakal et al., CHI 2018; their files
are not in this repository). See crates/yebisu-typing-lab/README.md.

usage: dev.py <outdir>"""

import json, pathlib, sys

here = pathlib.Path(__file__).resolve().parent
farm = json.load(open(here.parent / "programs" / "manifest.json"))["programs"]
out = pathlib.Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
typists = [
    "100984",
    "100124",
    "100477",
    "100135",
    "100504",
    "100420",
    "100582",
    "100091",
    "100188",
]
JA = [
    ["今日は", "良い天気", "ですね。"],
    ["日本語の", "確定文字を", "正しく", "表示する。"],
    ["会議は", "午後三時から", "始まります。"],
    ["サーバーの", "画面と", "一文字も", "違わないこと。"],
    ["ありがとう", "ございます。"],
]
MODEL = {"claude", "codex"}
EDITORS = {"vim", "nvim", "nano"}
SHELLS = {"bash", "zsh", "fish"}
cols = [100, 80, 64, 120, 50]


def clear(p):
    return [{"keys": p["clear"], "input": False, "every_ms": 160}, {"pause_ms": 400}]


number = 0
for p in farm:
    pid, variant, version = p["id"], p["variant"], p.get("version", "")
    if pid in ("less",):
        continue
    who = typists[number % len(typists)]
    label = "-".join(x for x in (pid, variant, version) if x)
    base = {
        "program": pid,
        "variant": variant,
        "version": version,
        "cols": cols[number % 5],
        "rows": 30 if number % 2 else 40,
        "ready": p["ready"],
        "timeout_ms": 40000,
        "typist": who,
    }
    number += 1
    start = [{"wait_quiet_ms": 700}] + (
        [{"keys": p["prepare"], "input": False}, {"pause_ms": 300}] if p["prepare"] else []
    )
    if pid == "password":
        if variant == "git":
            start = start + [
                {"type": "somebody"},
                {"keys": ["enter"]},
                {"wait_screen": r"^Password for "},
            ]
        steps = start + [
            {"type": "correct horse", "secret": True},
            {"keys": ["enter"], "secret": True},
            {"pause_ms": 2500},
        ]
        json.dump(
            {**base, "name": f"{label}-secret", "lang": "en", "steps": steps},
            open(out / f"{label}-secret.json", "w"),
            ensure_ascii=False,
            indent=1,
        )
        continue
    steps = list(start)
    for n in range(2, 6):
        steps.append({"sentence": n})
        if pid in EDITORS:
            steps.append({"keys": ["enter"], "input": True})
        elif n % 2:
            steps += [
                {"keys": ["left"] * 6, "every_ms": 130},
                {"type": "well "},
                {"keys": ["end"]},
                {"keys": ["backspace"] * 4},
            ] + clear(p)
        elif pid in MODEL:
            steps += [{"keys": ["enter"]}, {"pause_ms": 1500}]
        elif pid in SHELLS:
            steps += [{"keys": ["ctrl+a"]}, {"type": "# "}, {"keys": ["enter"]}, {"pause_ms": 300}]
        else:
            steps += clear(p)
    json.dump(
        {**base, "name": f"{label}-en", "lang": "en", "steps": steps},
        open(out / f"{label}-en.json", "w"),
        ensure_ascii=False,
        indent=1,
    )
    if pid in MODEL | EDITORS | SHELLS:
        steps = list(start)
        for i, pieces in enumerate(JA):
            steps.append({"commit": pieces})
            if i == 1:
                steps.append({"keys": ["backspace", "backspace", "left", "left"]})
            if i == 2:
                steps.append({"type": "LINE 2 "})
            if pid in EDITORS:
                steps.append({"keys": ["enter"], "input": True})
            elif i in (2, 4):
                steps += clear(p)
        json.dump(
            {**base, "name": f"{label}-ja", "lang": "ja", "steps": steps},
            open(out / f"{label}-ja.json", "w"),
            ensure_ascii=False,
            indent=1,
        )
