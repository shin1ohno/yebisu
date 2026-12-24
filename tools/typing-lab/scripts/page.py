#!/usr/bin/env python3
"""Recorder scripts for the public page: own texts, and key intervals drawn
from a log-normal distribution, so that nobody's typing is published.

usage: page.py <outdir>"""

import json, pathlib, sys

out = pathlib.Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
R = "lognormal:150:0.5"


def save(name, program, steps, lang="en", variant="", ready="", mock=None, version="", **k):
    json.dump(
        dict(
            name=name,
            program=program,
            variant=variant,
            version=version,
            cols=96,
            rows=28,
            lang=lang,
            ready=ready,
            timeout_ms=40000,
            typist=R,
            mock=mock or {},
            steps=steps,
            **k,
        ),
        open(out / f"{name}.json", "w"),
        ensure_ascii=False,
        indent=1,
    )


ty = lambda t, **k: {"type": t, **k}
ks = lambda *k, **o: {"keys": list(k), **o}
p = lambda ms: {"pause_ms": ms}
Q = {"wait_quiet_ms": 800}
M = {"MOCK_TOKENS": "170", "MOCK_TPS": "32", "MOCK_DELAY_MS": "500"}
save(
    "page-claude-en",
    "claude",
    [
        Q,
        ty("Add a dark mode switch to the settingd"),
        ks("backspace", every_ms=260),
        ty("s page of the shop."),
        p(500),
        ks("enter"),
        p(1100),
        ty("Also keep the choice after a reload, "),
        ks(*["left"] * 23, every_ms=70),
        ty("user's "),
        ks("ctrl+e", every_ms=300),
        ty("and add a test for it."),
        p(600),
        ks("enter"),
        p(900),
        ty("Thanks!"),
        p(900),
    ],
    variant="default",
    ready=r"^❯\s*$",
    mock={**M, "MOCK_LANG": "en"},
)
save(
    "page-claude-ja",
    "claude",
    [
        Q,
        {"commit": ["買い物かごの", "画面に", "「あとで買う」", "ボタンを", "追加してください。"]},
        p(500),
        ks("enter"),
        p(900),
        {"commit": ["スマートフォンでも", "押しやすい", "大きさに"]},
        ks("backspace", every_ms=350),
        {"commit": ["で", "お願いします。"]},
        p(500),
        ks(*["left"] * 16, every_ms=80),
        {"commit": ["少し", "大きめで"]},
        ks("ctrl+e", every_ms=300),
        {"commit": ["色は", "青が", "いいです。"]},
        p(600),
        ks("enter"),
        p(700),
        {"commit": ["ありがとう。"]},
        p(700),
    ],
    lang="ja",
    variant="default",
    ready=r"^❯\s*$",
    mock={**M, "MOCK_LANG": "ja"},
)
save(
    "page-codex-mixed",
    "codex",
    [
        Q,
        ty("Why is the product list slow on the first load?"),
        p(400),
        ks("enter"),
        p(1200),
        {"commit": ["画像の", "読み込みも", "確認して、"]},
        ty("lazy loading "),
        {"commit": ["にしてください。"]},
        p(500),
        ks(*["backspace"] * 5, every_ms=160),
        {"commit": ["ほしいです。"]},
        p(500),
        ks("enter"),
        p(900),
        ty("Then show me the numbers before and after, as a table."),
        p(800),
    ],
    lang="en+ja",
    variant="default",
    ready="^› Ask Codex to do anything",
    mock={**M, "MOCK_LANG": "mixed"},
)
save(
    "page-vim",
    "vim",
    [
        {"wait_quiet_ms": 500},
        ks("G", "o", input=False, every_ms=260),
        ks("backspace", every_ms=250),
        ks("enter", input=True),
        ty("def total(prices):"),
        ks("enter", input=True),
        ty('"""Add up the prices in the cart."""'),
        ks("enter", input=True),
        ty("return round(sum(prices), 2)"),
        ks("esc", every_ms=300),
        p(300),
        ks("k", "k", "A", input=False, every_ms=240),
        ks("left", "left", every_ms=180),
        ty(", tax=0.1"),
        ks("esc", every_ms=300),
        p(300),
        ks("j", "j", "A", input=False, every_ms=240),
        ks(*["backspace"] * 4, every_ms=110),
        ty(" * (1 + tax), 2)"),
        ks("esc", every_ms=300),
        p(300),
        ks("o", input=False),
        ks("backspace", every_ms=250),
        ks("enter", input=True),
        ty("print(total([3.5, 12.25]))"),
        ks("esc", every_ms=300),
        p(700),
    ],
    variant="rc",
    ready=r'"code\.py" \d+L',
)
save(
    "page-bash-password",
    "bash",
    [
        {"wait_quiet_ms": 400},
        ty("ls docs src"),
        ks("enter"),
        p(700),
        ty("grep -n greet src/*.py"),
        ks("enter"),
        p(700),
        ty('read -s -p "Deploy password: " pass'),
        ks("enter"),
        {"wait_screen": r"^Deploy password:$"},
        p(500),
        ty("correct horse 42", secret=True),
        ks("enter", secret=True),
        {"wait_quiet_ms": 300},
        ks("enter"),
        p(400),
        ty('echo "$'),
        ty('{#pass} characters, none of them shown"'),
        p(300),
        ks("enter"),
        p(800),
        ks("up", every_ms=400),
        ks("ctrl+a", every_ms=300),
        ty("clear; "),
        p(300),
        ks("enter"),
        p(700),
    ],
    variant="color",
    ready=r"^lab@ipad:~/demo\$$",
)
