#!/usr/bin/env python3
"""Cases for record.py: directed ones at the row ends, and a random walk.

    cases.py --cols 80 --seed 7 --walks 12 > cases.json

The texts are made up here; they find layout differences and are no score
(docs/typing-lab.md).
"""

import argparse
import json
import random

ENGLISH = ("the server keeps two copies of every screen and compares them before it draws a "
           "single cell, so please check whether the caret moves with the text or stays behind").split()
LONG = ["internationalization", "src/renderer/frame-buffer/compose_overlay.rs",
        "https://example.com/a/very/long/path/that-wraps?x=1&y=2#part", "aaaaaaaaaabbbbbbbbbbccccccccccdddddddddd",
        "--no-verify", "well-known", "state-of-the-art", "foo_bar_baz(qux)", "x=1&&y=2||z", "v1.2.3-rc.4+build",
        "$HOME/.config/app.toml", "(parenthesised)", "[link](docs/a.md)", "\"quoted\"", "'single'", "`code`", "50%",
        "1,000,000.50", "2026-12-24T10:20:30Z", "e.g.,", "...", "->", "=>", "don't", "a/b", "*.rs", "~/x", "#12", "key:value;", "{a}"]
JAPANESE = ["今日は天気がいいので散歩に行きました。", "この関数のテストを追加してください。", "「はい」と答えた。", "エラーが出ます", "カタカナとひらがな、漢字を混ぜる",
            "それでは、よろしくお願いします。", "（注）全角の括弧", "３つの例", "…と思う", "・箇条書き", "サーバー", "っていう", "々", "ァー", "！？"]
MIXED = ["Claudeに頼む", "PRを出す", "v2の仕様", "testを実行", "mainブランチ", "50個", "rowとcolumn"]
# Without Ctrl+D: in an empty box it quits the program.
KEYS = ["<bs>"] * 6 + ["<left>"] * 4 + ["<right>"] * 3 + ["<a-b>", "<a-f>", "<c-w>", "<a-bs>", "<c-a>", "<c-e>", "<home>", "<end>",
        "<c-u>", "<c-k>", "<up>", "<down>", "<delete>", "<c-b>", "<c-f>", "<c-h>", "<a-d>", "<c-left>", "<c-right>",
        "<up>", "<down>", "<s-enter>"]


def plain(text):
    return text.replace("{", "<lc>").replace("}", "<rc>")


def filler(width, words):
    """Words that end a few columns before a row of `width` does."""
    text = ""
    for word in words:
        if len(text) + len(word) + 1 > width:
            break
        text += word + " "
    return text


def directed(width):
    start = filler(width - 7, ENGLISH)
    more = filler(width - 9, ENGLISH[7:])
    room = width - len(start)
    ja = "".join(JAPANESE[0:8])
    ja = (ja * (1 + width // len(ja)))[: (width - 6) // 2]
    fill, wide = f"<paste:{start}>", f"<paste:{ja}>"
    return {
        "word-wraps": fill + "wrapping words here" + "<bs>" * 19 + "ab",
        "word-exact": fill + "x" * room + " y z" + "<bs>" * 5 + "z  w",
        "word-one-less": fill + "x" * (room - 1) + " y z" + "<bs>" * 4,
        "word-one-more": fill + "x" * (room + 1) + " y" + "<bs>" * 4,
        "blanks-at-end": fill + "x" * (room - 2) + "      yy" + "<bs>" * 9 + "z",
        "blanks-move": fill + "x" * (room - 1) + "    yy<home>a<end><left><left><left><left>b<up><down><end>c",
        "long-word": fill + "y" * (width + 6) + "<bs>" * 9,
        "long-only": "<paste:" + "abcdefghij" * ((width * 2) // 10) + ">klmnop" + "<bs>" * 4 + "<home>z<up>z",
        "url": fill + LONG[2] + " and " + LONG[1] + " ok",
        "punctuation": fill + "(a, b); [c] {d} \"e\" - f: g! h? i... j/k/l".replace("{", "<lc>").replace("}", "<rc>"),
        "hyphens": fill + "state-of-the-art --no-verify a-b-c 1-2 -x",
        "newlines": f"one<s-enter>{fill}two<s-enter><s-enter>four<bs><bs><bs><bs><bs><bs><bs>x<up><up><end>y",
        "newline-full": fill + "x" * room + "<s-enter>ab<up><end><left><right><right>c<bs><bs><bs>",
        "newline-ctrl-j": "ab<c-j>cd<left><left><bs>",
        "newline-alt-enter": "ab<a-enter>cd<left><left><bs>",
        "japanese": wide + "散歩に行きました。明日も、「晴れ」だといいですね。" + "<bs>" * 26,
        "japanese-odd": "a" + wide + "散歩に行きました。明日も、「晴れ」だ" + "<bs>" * 19,
        "japanese-commit": wide + "{散歩に行きました。}{明日も、}{「晴れ」だといいですね。}",
        "japanese-words": "Claudeに 頼む " + wide + " テスト を追加 する",
        "mixed": fill + "日本語textを混ぜて入力するときのwrapを確かめる。OK?",
        "mixed-insert": fill + "テスト を書く" + "<left>" * 12 + "日本 a語 <end>。",
        "insert-reflows": fill + "one two three four" + "<up><home>" + "new words " + "<bs>" * 6 + "<down><end>!",
        "insert-row": f"<paste:{start}{more}{more}>" + "<up>" + "zz zz<left><left><left> q" + "<c-k>ab<c-u>c",
        "edges": f"<paste:{start}{more}{more}>" + "<up><home><left>a<right><end><right>b<left><left><down><end>c",
        "columns": f"<paste:{start}{more}{start}>" + "<up><end><down><up><up><end><down><down><left><up><up>",
        "words": f"<paste:{start}{more}>" + "foo-bar baz_q 1,0.5 it's" + "<a-b>" * 9 + "<a-f>" * 4 + "<c-w><a-bs><a-d>" * 2,
        "lines": "one two<s-enter>three four<s-enter>five<c-a><c-a><c-e><up><c-a><c-k><c-k><c-e><c-u><c-u><c-u>",
        "shift-keys": "ab c<s-left><s-right>",
        "symbols": fill + "…—“q”‘s’→※×÷±§°①②Ⅳ○●◎△▲☆★♪αβγДé ñ ü €£¥",
        "wide-symbols": "ＡＢＣ　１２３！？（）【】『』〈〉〜：；・ー％＆＠＃",
    }


def walk(seed, width, keys):
    draw = random.Random(seed)
    language = draw.choice(["en", "en", "ja", "mixed"])
    pools = {"en": [ENGLISH, ENGLISH, ENGLISH, LONG], "ja": [JAPANESE], "mixed": [ENGLISH, JAPANESE, MIXED, LONG]}[language]
    text = []
    for _ in range(draw.randint(3, 3 + width // 4)):
        text.append(draw.choice(draw.choice(pools)))
    glue = "" if language == "ja" else " "
    head = glue.join(text)[: draw.randint(width // 2, width * 3)]
    case = "a <paste:" + head.replace("<", "").replace(">", "") + ">"
    count = 0
    while count < keys:
        if draw.random() < 0.45:
            for _ in range(draw.choice([1, 1, 2, 4])):
                case += draw.choice(KEYS)
                count += 1
        else:
            word = draw.choice(draw.choice(pools))[: draw.randint(1, 14)]
            for c in word + draw.choice(["", " ", " ", " ", "  "]):
                case += {"{": "<lc>", "}": "<rc>", "<": "<lt>", ">": "<gt>"}.get(c, c)
                count += 1
    return case


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--cols", type=int, required=True)
    parser.add_argument("--margin", type=int, default=4, help="columns of the box that hold no text")
    parser.add_argument("--seed", type=int, default=0)
    parser.add_argument("--walks", type=int, default=0)
    parser.add_argument("--keys", type=int, default=45, help="keys of one walk")
    parser.add_argument("--no-directed", action="store_true")
    args = parser.parse_args()
    width = args.cols - args.margin
    cases = {} if args.no_directed else directed(width)
    for index in range(args.walks):
        seed = args.seed * 1000 + index
        cases[f"walk-{seed}"] = walk(seed, width, args.keys)
    print(json.dumps(cases, ensure_ascii=False, indent=1))


if __name__ == "__main__":
    main()
