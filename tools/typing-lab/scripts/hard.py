#!/usr/bin/env python3
"""Recorder scripts for hard cases: output while typing, long prompts, rows,
menus, pastes, history, resizes, `hc send`, bursts (record those with
`--uplink rtt200-stall`), and password prompts that are typed ahead of.

usage: hard.py <outdir>"""

import json, pathlib, sys

out = pathlib.Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
T = ["100420", "100582", "100984", "100124", "100477", "100135", "100504"]
READY = {"claude": r"^❯\s*$", "codex": "^› Ask Codex to do anything"}
n = 0


def save(
    name,
    program,
    steps,
    *,
    variant="default",
    version="",
    cols=100,
    rows=30,
    lang="en",
    mock=None,
    ready=None,
    timeout=40000,
):
    global n
    s = dict(
        name=name,
        program=program,
        variant=variant,
        version=version,
        cols=cols,
        rows=rows,
        lang=lang,
        ready=ready if ready is not None else READY[program],
        timeout_ms=timeout,
        typist=T[n % len(T)],
        mock=mock or {},
        steps=steps,
    )
    n += 1
    json.dump(s, open(out / f"{name}.json", "w"), ensure_ascii=False, indent=1)


def ty(t, **k):
    return {"type": t, **k}


def ks(*k, **o):
    return {"keys": list(k), **o}


def sen(i):
    return {"sentence": i}


def p(ms):
    return {"pause_ms": ms}


Q = {"wait_quiet_ms": 700}
JA = [
    "ログイン画面の",
    "ボタンを",
    "青に",
    "変えてください。",
    "テストが",
    "失敗する",
    "理由を",
    "調べて、",
    "直してください。",
    "一覧の",
    "並び順を",
    "新しい順に",
    "したい。",
    "確認メールを",
    "送る処理を",
    "別の関数に",
    "分けて、",
    "名前も",
    "わかりやすく",
    "してください。",
    "スマートフォンでは",
    "表が",
    "はみ出すので、",
    "横に",
    "スクロール",
    "できるように",
    "してください。",
]
JB = [
    "この関数は",
    "何を",
    "していますか？",
    "「保存」を",
    "押しても",
    "反応が",
    "ありません。",
    "エラーの",
    "文章を",
    "日本語に",
    "してください。",
    "まず",
    "計画を",
    "立ててから、",
    "少しずつ",
    "進めてください。",
    "ＡＢＣと",
    "カタカナ、",
    "数字の123も",
    "混ざった",
    "文章です。",
]
for a, versions in [("claude", ["", "2.1.330", "2.0.77"]), ("codex", ["", "0.170.0", "0.150.0"])]:
    newest = [ks("shift+enter"), ks("ctrl+j")]
    for v in versions:
        tag = f"{a}-{v}" if v else a
        first = v == ""
        save(
            f"{tag}-hard-stream",
            a,
            [
                Q,
                ty("explain the renderer"),
                ks("enter"),
                p(1200),
                sen(6),
                p(300),
                sen(7),
                ks("left", "left", "left", "left"),
                ty("ab "),
                ks("end"),
                sen(8),
                p(500),
            ],
            version=v,
            mock={"MOCK_TOKENS": "1500", "MOCK_TPS": "45", "MOCK_LANG": "en"},
            cols=96,
        )
        save(
            f"{tag}-hard-long",
            a,
            [
                Q,
                sen(3),
                ty(" "),
                sen(4),
                ty(" "),
                sen(5),
                ty(" "),
                sen(6),
                ks(*["left"] * 25, every_ms=90),
                ty("really "),
                ks(*["backspace"] * 4),
                ks("up", every_ms=300),
                ty("very "),
                ks("alt+b", "alt+b", every_ms=200),
                ty("not "),
                ks("ctrl+w", every_ms=300),
                ks("up", "down", every_ms=250),
                ks("ctrl+e", every_ms=250),
                ty(" done"),
                ks("ctrl+a", every_ms=300),
                ty("so "),
                p(400),
            ],
            version=v,
            cols=64 if first else 80,
        )
        ja = [
            Q,
            {"commit": JA[:9]},
            ks("backspace", "backspace", "backspace"),
            {"commit": ["した。"]},
            ks("left", "left", "left", "left"),
            {"commit": ["きれいに"]},
            ks("ctrl+e"),
            {"commit": JA[9:20]},
            ty(" OK "),
            {"commit": JA[20:]},
            p(300),
            ks("enter"),
            p(1200),
            {"commit": JB},
            p(400),
        ]
        save(
            f"{tag}-hard-ja",
            a,
            ja,
            version=v,
            lang="ja",
            cols=70 if first else 100,
            mock={"MOCK_LANG": "ja"},
        )
        if not first:
            continue
        save(
            f"{tag}-hard-ja-inline",
            a,
            ja,
            variant="inline",
            lang="ja",
            cols=50,
            mock={"MOCK_LANG": "ja"},
        )
        save(
            f"{tag}-hard-stream-inline",
            a,
            [
                Q,
                ty("explain the renderer"),
                ks("enter"),
                p(1200),
                sen(9),
                p(300),
                sen(10),
                sen(11),
                p(500),
            ],
            variant="inline",
            mock={"MOCK_TOKENS": "1500", "MOCK_TPS": "45"},
            cols=80,
        )
        save(
            f"{tag}-hard-paste",
            a,
            [
                Q,
                ty("compare this with the old one"),
                ks(*["left"] * 8, every_ms=100),
                {"paste": "https://example.com/a/b?c=1 ", "every_ms": 400},
                ty("and "),
                ks("ctrl+e"),
                {"paste": "one line", "every_ms": 500},
                ty(" then"),
                {"paste": "first row\nsecond row\nthird row\nfourth row", "every_ms": 700},
                ty(" please fix it"),
                ks(*["backspace"] * 6),
                ty("that"),
                {"commit": ["日本語も"]},
                {"paste": "貼り付けた文章", "every_ms": 500},
                ty(" ok"),
                p(400),
            ],
        )
        save(
            f"{tag}-hard-menus",
            a,
            [
                Q,
                ty("/he"),
                p(300),
                ks("backspace", "backspace", "backspace"),
                p(300),
                ty("/mo"),
                ks("down", "up", every_ms=250),
                ks("esc", every_ms=400),
                p(300),
                ks("ctrl+u"),
                p(300),
                ty("look at @src/gr"),
                p(400),
                ks("tab", every_ms=300),
                ty(" and @read"),
                p(300),
                ks("tab", every_ms=300),
                ty(" now"),
                ks(*["backspace"] * 5),
                p(400),
            ],
        )
        save(
            f"{tag}-hard-modes",
            a,
            [
                Q,
                ty("!"),
                ty("ls -la"),
                ks(*["backspace"] * 7),
                p(300),
                ks("backspace"),
                p(300),
                ty("?"),
                p(500),
                ks("esc", every_ms=300),
                p(400),
                ks("ctrl+u"),
                p(300),
                ty("is this ok?"),
                ty(" yes!"),
                p(300),
                ks("ctrl+u"),
                ty("! not a command"),
                p(400),
            ],
        )
        save(
            f"{tag}-hard-history",
            a,
            [
                Q,
                ty("first question about the header"),
                ks("enter"),
                p(2500),
                ty("second question, a longer one about the footer"),
                ks("enter"),
                p(2500),
                ks("up", every_ms=400),
                p(200),
                ks("up", every_ms=400),
                ty(" again"),
                ks("down", every_ms=400),
                ks("up", "up", every_ms=300),
                ks(*["backspace"] * 5),
                ty("menu"),
                p(400),
            ],
            mock={"MOCK_TOKENS": "30", "MOCK_DELAY_MS": "200"},
        )
        save(
            f"{tag}-hard-rows",
            a,
            [
                Q,
                ty("make a list:"),
                *newest[:1],
                ty("- one"),
                *newest[:1],
                ty("- two"),
                *newest[1:],
                ty("- three"),
                ks("up", "up", every_ms=250),
                ty(" and a half"),
                ks("left", "left", "left", "left"),
                ks("backspace"),
                ks("home", every_ms=250),
                ks("backspace", every_ms=300),
                ty(" "),
                ks("down", every_ms=250),
                ks("end", every_ms=250),
                *newest[1:],
                *newest[1:],
                ty("end of the list"),
                ks(*["backspace"] * 15),
                ks("backspace", "backspace", every_ms=250),
                p(400),
            ],
        )
        save(
            f"{tag}-hard-resize",
            a,
            [
                Q,
                sen(4),
                {"resize": [70, 30]},
                ty(" more text"),
                ks("left", "left", "left"),
                {"resize": [70, 18]},
                ty("xyz"),
                p(300),
                sen(5),
                {"resize": [110, 40]},
                ty(" and the end"),
                p(300),
                ks("enter"),
                p(800),
                ty("typed while it changes size"),
                {"resize": [60, 25]},
                ty(" again"),
                p(400),
            ],
        )
        save(
            f"{tag}-hard-host",
            a,
            [
                Q,
                ty("half of my own line"),
                {"host_send": "a note from the host"},
                p(2700),
                ty("ab"),
                p(150),
                ty(" cd ef"),
                p(4000),
                ty("and my next line"),
                p(500),
            ],
            mock={"MOCK_TOKENS": "40"},
        )
        for k, seed in enumerate((3, 4)):
            save(
                f"{tag}-burst-{k}",
                a,
                [
                    Q,
                    sen(5 + k),
                    ks("enter"),
                    p(1500),
                    sen(7 + k),
                    ks("enter"),
                    p(1000),
                    {"commit": JA[:4]},
                    ks("enter"),
                    p(800),
                    sen(9 + k),
                    p(400),
                ],
                cols=90,
            )
# Passwords typed before the prompt shows, and long ones.
sec = lambda t: {"type": t, "secret": True}
ent = {"keys": ["enter"], "secret": True}
# Typed before the prompt shows: the kernel may echo it, so the step is not
# marked secret. The terminal's own flags say which keys are.
ahead = lambda t: {"type": t, "input": False}
aent = {"keys": ["enter"], "input": False}
SH = {"wait_screen": r"^\$$"}
save(
    "password-ahead-read",
    "password",
    [
        sec("first secret"),
        ent,
        SH,
        ty("read -s token"),
        ks("enter"),
        ahead("hunter2 and more"),
        aent,
        {"wait_quiet_ms": 300},
        ty("echo ${#token}"),
        ks("enter"),
        {"wait_quiet_ms": 300},
        ty("read -s -p 'Code: ' code"),
        ks("enter"),
        ahead("9 8 7 6"),
        ks("backspace", "backspace", input=False),
        ahead("55"),
        aent,
        {"wait_quiet_ms": 300},
        ty("echo done"),
        p(400),
    ],
    variant="read",
    ready="^Type the secret",
)
save(
    "password-ahead-sudo",
    "password",
    [
        sec("not the password"),
        ent,
        {"wait_screen": r"Sorry(.|\n)*password for nobody:\s*$"},
        sec("still wrong"),
        ent,
        p(400),
        ahead("typed ahead"),
        aent,
        p(3000),
        ks("ctrl+c", input=False),
        SH,
        ty("sudo true"),
        ks("enter"),
        ahead("correct horse battery"),
        aent,
        p(3500),
        ks("ctrl+c", input=False),
        SH,
        ty("echo back"),
        p(400),
    ],
    variant="sudo",
    ready="password for nobody",
)
save(
    "password-ahead-git",
    "password",
    [
        ty("somebody"),
        ks("enter"),
        ahead("a long token 1234567890"),
        aent,
        p(1500),
        ks("ctrl+c", input=False),
        SH,
        ty("echo after"),
        p(400),
    ],
    variant="git",
    ready="^Username",
)
save(
    "password-ahead-ssh",
    "password",
    [
        ahead("typed before it asks"),
        aent,
        {"wait_screen": r"password:\s*$"},
        p(600),
        sec("second try"),
        ent,
        p(3000),
        sec("third"),
        ent,
        p(3000),
        ks("ctrl+c", input=False),
        SH,
        ty("echo after"),
        p(400),
    ],
    variant="ssh",
    ready="",
)
save(
    "password-getpass-again",
    "password",
    [
        sec("pässwörd 日本"),
        ent,
        SH,
        ty('python3 -c "import getpass; getpass.getpass()"'),
        ks("enter"),
        ahead("ahead of python"),
        aent,
        p(1500),
        ks("ctrl+c", input=False),
        SH,
        ty("echo after"),
        p(400),
    ],
    variant="getpass",
    ready="^Password:",
)
save(
    "password-passwd-again",
    "password",
    [
        sec("old one here"),
        ent,
        SH,
        ty("passwd"),
        ks("enter"),
        ahead("typed ahead"),
        aent,
        p(3000),
        ks("ctrl+c", input=False),
        SH,
        ty("echo after"),
        p(400),
    ],
    variant="passwd",
    ready="password:",
)
