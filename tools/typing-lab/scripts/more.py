#!/usr/bin/env python3
"""Recorder scripts for more prose in Claude Code and Codex: other typists,
widths and versions than dev.py.

usage: more.py <outdir>"""

import json, pathlib, sys

out = pathlib.Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
T = [
    "100076",
    "100123",
    "100167",
    "100210",
    "100269",
    "100329",
    "100379",
    "100423",
    "100461",
    "100492",
    "100521",
    "100558",
    "100598",
    "100637",
    "100684",
    "100735",
]
W = [50, 58, 72, 90, 110, 132, 64, 100]
JA = [
    ["進捗を", "まとめて", "ください。"],
    ["設定画面の", "文字が", "小さすぎます。", "もう少し", "大きくできますか？"],
    ["検索の", "結果が", "0件のとき、", "別の言葉を", "すすめてください。"],
    ["データベースの", "索引を", "見直して、", "遅い問い合わせを", "三つ", "挙げてください。"],
    ["「戻る」を", "押すと、", "入力した内容が", "消えてしまいます。"],
]
READY = {"claude": r"^❯\s*$", "codex": "^› Ask Codex to do anything"}
VER = {"claude": ["", "2.1.352", "", "2.0.77"], "codex": ["", "0.170.0", "", "0.150.0"]}
for a in ("claude", "codex"):
    for i in range(8):
        t = T[(i + (8 if a == "codex" else 0)) % len(T)]
        steps = [{"wait_quiet_ms": 700}]
        for n in range(2, 7):
            steps.append({"sentence": n + i % 3})
            if n % 2 == 0:
                steps.append({"type": " "})
            elif i % 2:
                steps += [{"commit": JA[(n + i) % 5]}, {"keys": ["enter"]}, {"pause_ms": 900}]
            else:
                steps += [{"keys": ["enter"]}, {"pause_ms": 900}]
        steps += [
            {"keys": ["left"] * 12, "every_ms": 95},
            {"keys": ["backspace"] * 3},
            {"type": "abc "},
            {"keys": ["ctrl+e"]},
            {"type": " end"},
            {"pause_ms": 400},
        ]
        name = f"{a}-more-{i}"
        json.dump(
            {
                "name": name,
                "program": a,
                "variant": "inline" if i in (2, 6) else "default",
                "version": VER[a][i % 4] if i not in (2, 6) else "",
                "cols": W[i],
                "rows": 24 + 4 * (i % 4),
                "lang": "en+ja" if i % 2 else "en",
                "ready": READY[a],
                "timeout_ms": 40000,
                "typist": t,
                "mock": {"MOCK_TOKENS": "260"},
                "steps": steps,
            },
            open(out / f"{name}.json", "w"),
            ensure_ascii=False,
            indent=1,
        )
