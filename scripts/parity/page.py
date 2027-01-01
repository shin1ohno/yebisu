#!/usr/bin/env python3
"""Build the public parity page into an empty folder: page.py OUT [--wasm FILE].

The page's sources are in crates/yebisu-parity-web/page; its tables come from
docs/parity. Values from issues and reviews are data: the page escapes them.
"""
import argparse
import base64
from collections import Counter
import json
from pathlib import Path
import shutil

ROOT = Path(__file__).resolve().parents[2]
LEDGER = ROOT / "docs" / "parity"
STORE_IDS = {"Herdr": 6828898364, "Moshi": 6757859949, "Heeler": 6797263135, "Rex": 6813649254, "Orca": 6766130217,
             "Paseo": 6758887924, "Conductor": 6791228564, "Termius": 549039908, "Blink": 1594898306}
PAGE = ROOT / "crates" / "yebisu-parity-web" / "page"
# Issues drawn before anyone read one; only the verification team has them (docs/parity/README.md).
SEALED = 238


def records(name):
    return json.loads((LEDGER / name).read_text(encoding="utf-8"))


def state(item):
    """The table's state of one decision."""
    if not item["applies"]:
        return "na"
    if item.get("state") in ("fixed", "tested"):
        return item["state"]
    if item.get("base") == "handled-tested":
        return "had"
    return "untested" if item.get("base") == "handled-untested" else "open"


def needs_device(item):
    """Whether the item's own test specification also asks for a check on a real iPad."""
    spec = item.get("spec", "").lower()
    return item.get("level") == "device" or "device check" in spec or "device step" in spec or "real ipad" in spec


def rows(issues, reviews):
    """One small record for each issue and review, in Japanese where there is a text."""
    out = []
    for item in issues + reviews:
        title, reason = item.get("ja") or (item.get("title") or item.get("behaviour"), item["reason"])
        row = {"t": title, "r": reason, "a": item["area"], "s": state(item)}
        if "issue" in item:
            row["n"] = item["issue"]
        else:
            row["app"] = f"{item['app']} のレビュー"
            row["u"] = f"https://apps.apple.com/{item['store']}/app/id{STORE_IDS[item['app']]}?see-all=reviews"
        if row["s"] in ("fixed", "tested") and needs_device(item):
            row["d"] = 1
        if item.get("tests"):
            row["x"] = ", ".join(test.rsplit("::", 1)[-1] for test in item["tests"][:3])
        out.append(row)
    return out


def write_lines(path, items):
    path.write_text("[\n" + ",\n".join(json.dumps(i, ensure_ascii=False) for i in items) + "\n]\n", encoding="utf-8")


def status(features, table, info, read):
    """The figures and texts above the tables; info holds what a person or a run recorded."""
    count = Counter(row["s"] for row in table if "n" in row)
    applies = sum(count[s] for s in ("fixed", "tested", "had", "untested", "open"))
    done = count["fixed"] + count["tested"]
    ready = sum(f["now"] == "yes" for f in features)
    decided = sum(count.values())
    had = f"ほかに {count['had']} 件は、元から正しく既存の検査もあると、コードを読んで判定しています。" if count["had"] else ""
    return {
        "summary": f"{info['date']} 現在: 機能は {len(features)} 項目中 {ready} がアプリの中で使えます。"
                   f"課題は {decided} 件を判定し、該当 {applies} 件のうち {done} 件を検査で確かめました"
                   f"（{count['fixed']} 件は直したもの、{count['tested']} 件は元から正しかったもの）。{had}{info['headline']}",
        "asks": info["asks"],
        "issues": f"公式アプリの課題 {decided + SEALED:,} 件のうち、作業側が受け持つ {decided} 件をすべて読み、該当するかどうかと理由を記録しました。"
                  f"残りの {SEALED} 件は、誰も読む前に抽選で封印し、別の環境の検証チームだけが持っています。公開レビューの判定も同じ表にあります。",
        "numbers": [
            {"name": "読んで判定した課題", "value": f"{decided:,}", "unit": "件"},
            {"name": "yebisu に当てはまる課題", "value": f"{applies}", "unit": "件"},
            {"name": "検査が通った課題", "value": f"{done}", "unit": f"/ {applies} 件"},
            {"name": "読んだ公開レビュー", "value": f"{read['open_reviews']:,}", "unit": f"件（封印した {read['held_back']:,} 件を除く）"},
            {"name": "1 件ずつ判定した公開レビュー", "value": str(sum("app" in r for r in table)), "unit": "件"},
            {"name": "使える機能", "value": f"{ready}", "unit": f"/ {len(features)} 項目"},
            *info["numbers"],
        ],
        "rules": info["rules"],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--wasm", type=Path)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    for source in PAGE.iterdir():
        shutil.copyfile(source, args.out / source.name)
    features, info = records("features.json"), records("page-info.json")
    table = rows(records("issues.json"), records("reviews.json"))
    write_lines(args.out / "issues.json", table)
    write_lines(args.out / "features.json", [
        {"id": f["id"], "ja": f["ja"], "url": f["official_source"], "base": f["base"], "now": f["now"],
         "note": f.get("now_note_ja") or f["base_note_ja"]} for f in features])
    (args.out / "status.json").write_text(json.dumps(status(features, table, info, records("reviews-read.json")), ensure_ascii=False, indent=1), encoding="utf-8")
    if args.wasm:
        (args.out / "play.wasm.txt").write_bytes(base64.b64encode(args.wasm.read_bytes()))


if __name__ == "__main__":
    main()
