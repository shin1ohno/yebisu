"""Build the ordinary recording sessions: agents at plausible work, answered in every way.

Usage: make_specs.py OUT.jsonl --claude N --codex N [--seed S]     N sessions of each
"""

import argparse
import json
import random
import re

from build import ALWAYS, CODEX_MODEL, ESC, NO, YES, Repo, bash, call, note, save, session, text
from library.commands import COMMANDS, HOSTILE
from library.edits import EDITS, FILES, NOTEBOOKS
from library.more import MORE_COMMANDS, MORE_EDITS, MORE_FILES, MORE_PLANS, MORE_QUESTIONS
from library.questions import MCP, PAGES, PLANS, QUESTIONS

COMMANDS = {name: COMMANDS.get(name, []) + MORE_COMMANDS.get(name, []) for name in {**COMMANDS, **MORE_COMMANDS}}
EDITS, FILES = {**EDITS, **MORE_EDITS}, {**FILES, **MORE_FILES}
QUESTIONS, PLANS = QUESTIONS + MORE_QUESTIONS, PLANS + MORE_PLANS

CLAUDE = {
    "2.1.358": 22,
    "2.1.352": 8,
    "2.1.326": 8,
    "2.1.286": 7,
    "2.1.241": 7,
    "2.1.195": 7,
    "2.1.149": 6,
    "2.1.107": 6,
    "2.1.73": 5,
    "2.1.41": 5,
    "2.1.11": 4,
    "2.0.71": 4,
    "2.0.62": 3,
    "2.0.45": 3,
    "2.0.43": 2,
    "1.0.60": 3,
}
CODEX = {
    "0.180.0": 20,
    "0.174.0": 10,
    "0.165.0": 10,
    "0.155.0": 9,
    "0.145.0": 9,
    "0.135.0": 9,
    "0.129.0": 8,
    "0.124.0": 8,
    "0.122.0": 6,
    "0.115.0": 5,
    "0.101.0": 6,
}
WIDTHS = [60, 66, 72, 80, 80, 90, 100, 100, 110, 120, 120, 132, 140, 160, 180, 200]
PROMPTS = {
    "ja": [
        "残りを進めて",
        "この件を最後までお願い",
        "昨日の続きをお願いします",
        "«返金¦カート¦集計¦通知»のところを直して",
        "気になる所を直して、試験も通して",
        "リリースできる状態にして",
    ],
    "en": [
        "Finish the remaining work",
        "Fix the «refund¦cart¦import¦reconnect» problem",
        "Continue from yesterday",
        "Get this ready to release",
        "Clean this up and keep the tests green",
    ],
    "mixed": [
        "PR のレビュー指摘を直して、CI を green にして",
        "この bug を fix して、テストも追加で 🙏",
        "Refactor して。behavior は変えないで",
    ],
}
REFUSE = {
    "ja": [
        "今は実行しないで。先に理由を教えて",
        "main には直接入れないでください。PR にして",
        "消さないで。README を読んでから考え直して",
        "それは本番です。stg でお願い",
        "差分を小さく分けて",
        "いいえ。`git stash` で残しておいて",
        "依存は増やさない方針です",
    ],
    "en": [
        "Not on main. Open a PR instead.",
        "Don't delete it, another test reads that file.",
        "Use staging, not production.",
        "Explain why first.",
        "Too much at once, split the change.",
        "No new dependencies please",
    ],
    "mixed": [
        "force push は NG です。普通に push して",
        "本番 DB は触らないで。staging only でお願い 🙅",
        "scope が広いので 1 file ずつにして",
    ],
}
FREE = {
    "ja": [
        "どちらでもなく、まず調べた結果だけ見せてください",
        "今のままで。あとで決めます",
        "最初の案で、ただし stg だけに",
    ],
    "en": ["Neither. Show me the numbers first", "Keep it as it is for now", "The first one, but only on staging"],
    "mixed": ["A 案で。ただし rollback 手順も書いて", "まず small PR で試したい"],
}


class Pick:
    """Expands «a¦b» and «name=a¦b»; one instance per text group keeps the names."""

    def __init__(self, rng):
        self.rng, self.names = rng, {}

    def __call__(self, value):
        if isinstance(value, dict):
            return {k: self(v) for k, v in value.items()}
        if isinstance(value, list):
            return [self(v) for v in value]
        if not isinstance(value, str):
            return value

        def one(m):
            name, eq, rest = m[1].partition("=")
            if eq and re.fullmatch(r"[a-z]", name):
                self.names[name] = self.rng.choice(rest.split("¦"))
                return self.names[name]
            return self.names.get(m[1]) or self.rng.choice(m[1].split("¦"))

        return re.sub(r"«([^«»]*)»", one, value, flags=re.S)


def answer(rng, lang, hooks, last, asks=None):
    """A planned answer. "Always" changes later questions, so it stays near the end."""
    if asks is not None:
        if rng.random() < 0.08:
            return ESC
        chosen = []
        for q in asks:
            n = len(q["options"])
            if rng.random() < 0.18:
                chosen.append(rng.choice(FREE[lang]))
            elif q["multiSelect"]:
                chosen.append(sorted(rng.sample(range(n), rng.randint(1, n))))
            else:
                chosen.append([rng.randrange(n)])
        return (
            {"via": "hook", "do": "allow", "picks": chosen}
            if hooks and rng.random() < 0.5
            else {"via": "pick", "pick": "ask", "picks": chosen}
        )
    roll, message = rng.random(), rng.choice(REFUSE[lang])
    table = [
        (0.24, YES),
        (0.10, NO),
        (0.10, note(message)),
        (0.04, note("終わったら結果も見せて" if lang != "en" else "Show me the output too", yes=True)),
        (0.06, ESC),
    ]
    if hooks:
        table += [
            (0.22, {"via": "hook", "do": "allow"}),
            (0.15, {"via": "hook", "do": "deny", "message": message}),
            (0.03, {"via": "hook", "do": "deny", "message": message, "interrupt": True}),
            (0.02, {"via": "release", "pick": "yes"}),
            (0.02, {"via": "release", "pick": "no"}),
        ]
        if last:
            table = [(0.5, {"via": "hook", "do": "allow", "always": True}), (0.5, ALWAYS)] if roll < 0.5 else table
    elif last:
        table = [(1.0, ALWAYS)] if roll < 0.5 else table
    options, weights = [a for _, a in table], [w for w, _ in table]
    return rng.choices(options, weights)[0]


class Work:
    """Draws the next thing an agent does in one repository, never the same twice in a session."""

    def __init__(self, rng, repo, lang, agent, version):
        self.rng, self.repo, self.lang, self.agent = rng, Repo(repo), lang, agent
        self.version = tuple(int(x) for x in version.split("."))
        self.seen, self.used = set(), set()

    def said(self, ja, en, p):
        return p(ja if self.lang == "ja" or (self.lang == "mixed" and self.rng.random() < 0.7) else en)

    def fresh(self, items, count=30):
        for _ in range(count):
            n = self.rng.randrange(len(items))
            if (id(items), n) not in self.used:
                self.used.add((id(items), n))
                return items[n]
        return None

    def command(self, p, hostile=False):
        if hostile:
            found = self.fresh(HOSTILE)
            if not found:
                return None
            command, about, said = found
            return said, bash(command, about, tags=["hostile"])
        found = self.fresh(COMMANDS[self.repo.name])
        if not found:
            return None
        command, about_ja, about_en, ja, en = found
        about = (
            about_ja if self.lang == "ja" else about_en if self.lang == "en" or self.rng.random() < 0.5 else about_ja
        )
        return self.said(ja, en, p), bash(p(command), p(about))

    def edit(self, p):
        many = self.rng.random() < 0.25
        found = self.fresh(EDITS[self.repo.name])
        if not found:
            return None
        path, old, new, ja, en = found
        said = self.said(ja, en, p)
        if many:
            return self.rewrite(p, path, said)
        return said, self.repo.edit(path, old, p(new)), path

    def rewrite(self, p, path, said):
        """Several edits of one file at once: a MultiEdit where it exists, else the whole file."""
        edits = [(o, p(n)) for f, o, n, _, _ in EDITS[self.repo.name] if f == path]
        self.rng.shuffle(edits)
        with open(f"{self.source}/{self.repo.name}/{path}") as f:
            body = f.read()
        kept = []
        for old, new in edits[: self.rng.randint(2, 6)]:
            if body.count(old) == 1:
                body = body.replace(old, new)
                kept.append({"old_string": old, "new_string": new})
        self.used |= {(id(EDITS[self.repo.name]), n) for n, e in enumerate(EDITS[self.repo.name]) if e[0] == path}
        if self.agent == "claude" and self.version < (2, 0, 0):
            return said, call("MultiEdit", {"file_path": f"{self.repo.root}/{path}", "edits": kept}), path
        return said, self.repo.write(path, body), path

    def file(self, p):
        found = self.fresh(FILES[self.repo.name])
        if not found:
            return None
        path, body, ja, en = found
        path = p(path)
        exists = path in ("README.md", "tsconfig.json")
        return self.said(ja, en, p), self.repo.write(path, p(body)), path if exists else None

    def notebook(self, p):
        found = self.fresh(NOTEBOOKS)
        if not found:
            return None
        path, value, ja, en = found
        value = p(value)
        return self.said(ja, en, p), self.repo.notebook(path, value.pop("new_source"), **value), path

    def page(self, p):
        found = self.fresh(PAGES)
        if not found:
            return None
        url, prompt, ja, en = found
        return self.said(ja, en, p), call("WebFetch", {"url": p(url), "prompt": prompt})

    def mcp(self, p):
        found = self.fresh(MCP)
        if not found:
            return None
        name, value, ja, en = found
        return self.said(ja, en, p), call(f"mcp__tracker__{name}", p(value))

    def ask(self, p):
        fits = [
            x
            for x in QUESTIONS
            if x[0] in (None, self.repo.name)
            and (x[1] == self.lang or self.lang == "mixed" or self.rng.random() < 0.15)
        ]
        found = self.fresh(fits) if fits else None
        if not found or json.dumps(found[3]) in self.seen:
            return None
        self.seen.add(json.dumps(found[3]))
        return p(found[2]), call("AskUserQuestion", {"questions": p(found[3])}, lang=found[1])


def claude_session(rng, number, version, source):
    lang = rng.choices(["ja", "en", "mixed"], [55, 30, 15])[0]
    repo = rng.choice(list(COMMANDS))
    work = Work(rng, repo, lang, "claude", version)
    work.source = source
    v = work.version
    hooks = v >= (2, 0, 45) and rng.random() < 0.9
    kinds = {"command": 46, "edit": 26, "file": 8, "page": 6, "mcp": 7, "hostile": 5}
    if v >= (2, 0, 22):
        kinds["ask"] = 14
    if repo == "churn-notebooks":
        kinds["notebook"] = 20
    turns, read, count = [], set(), rng.randint(9, 15)
    for n in range(count):
        kind = rng.choices(list(kinds), list(kinds.values()))[0]
        p = Pick(rng)
        made = work.command(p, hostile=True) if kind == "hostile" else getattr(work, kind)(p)
        if made is None:
            continue
        said, block, *needs = made
        if needs and needs[0] and needs[0] not in read:
            read.add(needs[0])
            turns.append([work.repo.read(needs[0])])
        asks = block["input"].get("questions") if block["name"] == "AskUserQuestion" else None
        block["answer"] = answer(rng, lang, hooks, n == count - 1, asks)
        turns.append([*([text(said)] if said else []), block])
    plans = [x for x in PLANS if x[0] == repo and (x[1] == lang or lang == "mixed")]
    extra = {}
    if plans and rng.random() < 0.45:
        import build

        markdown = Pick(rng)(rng.choice(plans)[2])
        final = rng.choice([YES, YES, note(rng.choice(REFUSE[lang])), ESC])
        if hooks and rng.random() < 0.5:
            final = rng.choice(
                [{"via": "hook", "do": "allow"}, {"via": "hook", "do": "deny", "message": rng.choice(REFUSE[lang])}]
            )
        if v >= (2, 0, 60):
            turns += [[call("EnterPlanMode", {}, YES)], *build.plan(version, markdown, final)]
        else:
            turns += build.plan(version, markdown, final)
    return session(
        f"cc-{number:04d}",
        "claude",
        version,
        repo,
        Pick(rng)(rng.choice(PROMPTS[lang])),
        turns,
        rng.choice(WIDTHS),
        rng.choice([24, 30, 40, 40, 50, 60]),
        lang,
        hooks=("full" if rng.random() < 0.3 else "pr") if hooks else "none",
        mcp=True,
        theme=rng.choice(["dark", "dark", "light"]),
        **extra,
    )


def codex_block(rng, work, p, kind, version):
    """The same work in Codex's tools."""
    made = work.command(p, hostile=True) if kind == "hostile" else getattr(work, kind)(p)
    if made is None:
        return None
    said, block = made[0], made[1]
    value = block["input"]
    if block["name"] == "Bash":
        out = {"cmd": value["command"]}
        if work.asking == "on-request" or rng.random() < 0.6:
            why = {
                "ja": "{}ため、サンドボックスの外で実行してよいですか？",
                "en": "Do you want to allow this outside the sandbox? ({})",
                "mixed": "{}ので、sandbox の外で run してよいですか？",
            }[work.lang]
            out.update(sandbox_permissions="require_escalated", justification=why.format(value["description"]))
            if rng.random() < 0.4:
                out["prefix_rule"] = value["command"].split()[: rng.randint(1, 2)]
        return said, call("exec_command", out, tags=block.get("tags", []))
    if block["name"].startswith("mcp__"):
        name = block["name"].split("__")[-1]
        if work.version < (0, 120, 0):
            return said, call(block["name"], value)
        return said, call(name, value, namespace="mcp__tracker__" if work.version < (0, 135, 0) else "mcp__tracker")
    path = value["file_path"].removeprefix(work.repo.root + "/")
    if "content" in value:
        lines = value["content"].rstrip("\n").split("\n")
        if len(made) > 2 and made[2]:
            with open(f"{work.source}/{work.repo.name}/{path}") as f:
                old = f.read().rstrip("\n").split("\n")
            patch = (
                f"*** Update File: {path}\n@@\n"
                + "\n".join("-" + x for x in old)
                + "\n"
                + "\n".join("+" + x for x in lines)
            )
        else:
            patch = f"*** Add File: {path}\n" + "\n".join("+" + x for x in lines)
    else:
        with open(f"{work.source}/{work.repo.name}/{path}") as f:
            body = f.read()
        at = body.index(value["old_string"])
        start, end = (
            body.rfind("\n", 0, at) + 1,
            body.find("\n", at + len(value["old_string"]) - (value["old_string"].endswith("\n"))),
        )
        end = len(body) if end < 0 else end
        old = body[start:end].split("\n")
        new = (
            body[start:at]
            + value["new_string"].removesuffix("\n")
            + body[at + len(value["old_string"].removesuffix("\n")) : end]
        ).split("\n")
        before = body[:start].rstrip("\n").split("\n")[-2:] if start else []
        blank = body[:start].endswith("\n\n")
        lead = [] if blank else [" " + x for x in before]
        new = [] if new == [""] and not value["new_string"] else new
        patch = f"*** Update File: {path}\n@@\n" + "\n".join(lead + ["-" + x for x in old] + ["+" + x for x in new])
    return said, {"type": "custom", "name": "apply_patch", "input": f"*** Begin Patch\n{patch}\n*** End Patch"}


def codex_plan_session(rng, number, version, source):
    """Codex's Plan mode: questions with options, then a plan to accept."""
    fits = [x for x in PLANS]
    repo, lang, markdown = rng.choice(fits)
    asks = [
        x
        for x in QUESTIONS
        if x[0] in (None, repo) and x[1] in (lang, "mixed") and not any(q["multiSelect"] for q in x[3])
    ]
    follow = tuple(int(x) for x in version.split(".")) >= (0, 165, 0)
    turns = []
    for _, _, said, questions in rng.sample(asks, min(len(asks), rng.randint(2, 4))):
        p = Pick(rng)
        questions = [
            {"id": f"q{n}", "header": q["header"], "question": q["question"], "options": q["options"][:3]}
            for n, q in enumerate(p(questions))
        ]
        chosen = [rng.randrange(len(q["options"])) for q in questions]
        keys = [str(c + 1) for c in chosen]
        reply = {"via": "pick", "pick": "keys", "keys": [k for key in keys for k in (key, {"sleep": 0.35})][:-1]}
        if follow and rng.random() < 0.5:
            words = [
                rng.choice(FREE[lang]) if rng.random() < 0.3 else q["options"][c]["label"]
                for q, c in zip(questions, chosen)
            ]
            reply = {
                "via": "app",
                "fallback": "yes",
                "result": {"answers": {q["id"]: {"answers": [w]} for q, w in zip(questions, words)}},
            }
        turns.append(
            [
                *([text(p(said))] if said else []),
                call("request_user_input", {"questions": questions}, reply, direct=True),
            ]
        )
    last = rng.choice(["yes", "yes", "no"])
    turns.append([call("proposed_plan", {"plan": Pick(rng)(markdown)}, {"via": "pick", "pick": last})])
    return session(
        f"cp-{number:04d}",
        "codex",
        version,
        repo,
        Pick(rng)(rng.choice(PROMPTS[lang])),
        turns,
        rng.choice(WIDTHS),
        rng.choice([30, 40, 40, 50, 60]),
        lang,
        hooks="none",
        pre_keys=["BTab"],
        pre_until="Plan mode",
        app_server=follow,
        sandbox="read-only",
    )


def codex_session(rng, number, version, source):
    if rng.random() < 0.3 and version != "0.101.0":
        return codex_plan_session(rng, number, version, source)
    lang = rng.choices(["ja", "en", "mixed"], [55, 30, 15])[0]
    repo = rng.choice(list(COMMANDS))
    work = Work(rng, repo, lang, "codex", version)
    work.source, work.version = source, tuple(int(x) for x in version.split("."))
    follow = work.version >= (0, 165, 0) and rng.random() < 0.75  # its app-server sends the same questions
    hooks = work.version >= (0, 122, 0) and not follow and rng.random() < 0.85
    model = "gpt-5.5" if work.version >= (0, 145, 0) and rng.random() < 0.35 else CODEX_MODEL[version]
    work.asking = rng.choice(["on-request", "on-request", "untrusted"]) if work.version < (0, 150, 0) else "on-request"
    kinds = {"command": 60, "edit": 24, "file": 8, "hostile": 6}
    if work.version < (0, 174, 0):
        kinds["mcp"] = 6
    turns = []
    for n in range(rng.randint(8, 13)):
        p = Pick(rng)
        made = codex_block(rng, work, p, rng.choices(list(kinds), list(kinds.values()))[0], version)
        if made is None:
            continue
        said, block = made
        block["answer"] = answer(rng, lang, hooks, False)
        if block["answer"].get("pick") == "yes_msg":
            block["answer"] = YES
        block["answer"].pop("interrupt", None) if isinstance(block["answer"], dict) else None
        if follow and rng.random() < 0.65:
            nested = "namespace" in block
            word = rng.choices(["accept", "decline", "cancel", "acceptForSession"], [50, 25, 15, 10])[0]
            block["answer"] = {
                "via": "app",
                "fallback": "yes" if word.startswith("accept") else "no",
                "result": {"action": "accept" if word.startswith("accept") else "decline", "content": {}}
                if nested
                else {"decision": word},
            }
        turns.append([*([text(said)] if said else []), block])
    return session(
        f"cx-{number:04d}",
        "codex",
        version,
        repo,
        Pick(rng)(rng.choice(PROMPTS[lang])),
        turns,
        rng.choice(WIDTHS),
        rng.choice([24, 30, 40, 40, 50, 60]),
        lang,
        hooks="pr" if hooks else "none",
        mcp=True,
        model=model,
        approval=work.asking,
        sandbox="read-only",
        app_server=follow,
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("out")
    parser.add_argument("--claude", type=int, default=0)
    parser.add_argument("--codex", type=int, default=0)
    parser.add_argument("--repos", default="../repos")
    parser.add_argument("--first", type=int, default=0)
    args = parser.parse_args()
    out = []
    for count, table, make, name in (
        (args.claude, CLAUDE, claude_session, "claude"),
        (args.codex, CODEX, codex_session, "codex"),
    ):
        order = [v for v, w in table.items() for _ in range(w)]
        random.Random(7).shuffle(order)
        for n in range(args.first, args.first + count):
            rng = random.Random(f"{name}-{n}")
            out.append(json.loads(json.dumps(make(rng, n, order[n % len(order)], args.repos))))
    save(args.out, out)
    blocks = [b for s in out for t in s["turns"] for b in t if b.get("answer")]
    print(len(out), "sessions,", len(blocks), "planned questions")


if __name__ == "__main__":
    main()
