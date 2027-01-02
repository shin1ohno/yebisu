"""Turn recorded questions tagged "deck" into sample cards for the public try-it page.

Usage: deck_samples.py HELPER_DIR RUNS_DIR REPOS_OUT SAMPLES.json EXPECTED.json
HELPER_DIR holds the yebisu_ask package: the cards are made by the same code as real ones.
Each item: id, host, card (docs/answer-deck.md), screen, keys, source, repo, raw (what the hook received).
EXPECTED has the answer the author had in mind, by id. Do not show it to
whoever prepares recommendations.
"""

import glob
import hashlib
import json
import os
import shutil
import subprocess
import sys
import time


def card(helper, record, repo, spec, terminal):
    """(card of docs/answer-deck.md or None, {key on the dialog: choice it stands for})"""
    describe, dialog, choices_class, takes_lasting = helper
    stdin = record["hooks"][0]["stdin"]
    tool, data, cwd = stdin["tool_name"], stdin["tool_input"], stdin["cwd"]
    labels = [label for _, label in record["options"]]
    if record["agent"] == "codex":  # its cards come from the app-server, not from a hook
        return None, {
            "esc": "cancel",
            **{
                str(n): "accept" if n == 1 else "cancel" if label.startswith("No") else "terminal_only"
                for n, label in enumerate(labels, 1)
            },
        }
    here = json.loads(json.dumps(data, ensure_ascii=False).replace(cwd + "/", repo + "/"))
    asked = json.loads(json.dumps(describe(tool, here, repo, repo), ensure_ascii=False).replace(repo, cwd))
    seen = dialog(record["screen"], tool, data)
    asked["terminal_text"], asked["context"] = seen[0] if seen else "", record["said"]
    made = choices_class(
        asked,
        data,
        seen[1] if seen else None,
        stdin.get("permission_suggestions") or [],
        cwd,
        False,
        takes_lasting([record["version"]]),
    )
    keys = {"esc": "stop" if asked["kind"] != "plan" else "tell"}
    for number, label in enumerate(labels, 1):
        found = next((c["key"] for c in made.shown if c["n"] == number), "terminal_only")
        keys[str(number)] = (
            found
            if tool != "AskUserQuestion"
            else "answer:text"
            if "Type something" in label
            else f"answer:0:{number - 1}"
        )
    started = int(record["asked_t"] * 1000)
    return {
        "created_ms": started,
        "hold_until_ms": started + 86_100_000,
        "host": spec.get("host", "devbox"),
        "agent": "claude",
        "agent_version": record["version"],
        "agent_session": stdin.get("session_id", ""),
        "session_name": "",
        "session": "default",
        "terminal": terminal,
        "dialog_hidden": False,
        "attach": "",
        "project": spec["repo"],
        "session_cwd": cwd,
        "cwd": cwd,
        "question": asked,
        "choices": made.shown,
        "terminal_only": made.terminal_only,
    }, keys


def main():
    helper, runs, repos, target, answers = sys.argv[1:6]
    sys.path.insert(0, helper)
    from yebisu_ask.choices import Choices, dialog, takes_lasting
    from yebisu_ask.question import describe

    functions = (describe, dialog, Choices, takes_lasting)
    shutil.rmtree(repos, ignore_errors=True)
    items, expected = [], {}
    for path in sorted(glob.glob(f"{runs}/*.jsonl")):
        with open(path) as f:
            head, *records = [json.loads(line) for line in f]
        spec = head["spec"]
        for record in records:
            if "deck" not in record["tags"]:
                continue
            repo = f"{os.path.abspath(repos)}/{spec['id'].removeprefix('deck-')}/{spec['repo']}"
            shutil.copytree(f"{path[:-6]}.snap/{record['call_id']}", repo, symlinks=True)
            subprocess.run(["chown", "-R", "root:root", repo], check=True)
            ident = hashlib.sha256(record["id"].encode()).hexdigest()[:32]
            made, keys = card(functions, record, repo, spec, f"t{len(items) + 3}")
            stamp = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(record["screen_t"]))
            items.append(
                {
                    "id": ident,
                    "host": spec.get("host", "devbox"),
                    "card": made,
                    "screen": record["screen"].removesuffix("\n"),
                    "keys": keys,
                    "repo": repo,
                    "raw": record["hooks"][0]["stdin"] | {"transcript_path": ""},
                    "at_ms": int(record["asked_t"] * 1000),
                    "source": {"cli": record["agent"], "version": record["version"], "recorded": stamp},
                }
            )
            refused = record["plan"].get("message", "")
            choice = (
                "no"
                if refused or record["plan"].get("pick") == "no"
                else "answer"
                if record["tool"] == "AskUserQuestion"
                else "yes"
            )
            expected[ident] = {"card": spec["id"], "choice": choice, "reason": refused}
    items.sort(key=lambda i: i["at_ms"])
    with open(target, "w") as f:
        json.dump(items, f, ensure_ascii=False, indent=1)
    with open(answers, "w") as f:
        json.dump(expected, f, ensure_ascii=False, indent=1)
    print(len(items), "cards")


if __name__ == "__main__":
    main()
