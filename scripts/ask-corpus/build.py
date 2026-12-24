"""Short names for writing session scripts. Paths are relative to the session's repository."""

import json

WORK = "/home/dev/work"
YES, NO, ALWAYS, ESC = ({"via": "pick", "pick": p} for p in ("yes", "no", "always", "esc"))
H_YES = {"via": "hook", "do": "allow"}
H_NO = {"via": "hook", "do": "deny", "message": "いいえ、今回は実行しないでください。"}
H_ALWAYS = {"via": "hook", "do": "allow", "always": True}


def note(message, yes=False):
    return {"via": "pick", "pick": "yes_msg" if yes else "no_msg", "message": message}


def hook_no(message, interrupt=None):
    out = {"via": "hook", "do": "deny", "message": message}
    if interrupt is not None:
        out["interrupt"] = interrupt
    return out


def picks(*chosen, via="pick"):
    """Answers for AskUserQuestion: a list of option numbers per question, or a string for free text."""
    return (
        {"via": "hook", "do": "allow", "picks": list(chosen)}
        if via == "hook"
        else {"via": "pick", "pick": "ask", "picks": list(chosen)}
    )


def text(value):
    return {"type": "text", "text": value}


def call(name, value, answer=None, **extra):
    return {"type": "tool_use", "name": name, "input": value, **({"answer": answer} if answer else {}), **extra}


def bash(command, description, answer=None, **extra):
    return call("Bash", {"command": command, "description": description}, answer, **extra)


class Repo:
    def __init__(self, name):
        self.name, self.root = name, f"{WORK}/{name}"

    def read(self, path):
        return call("Read", {"file_path": f"{self.root}/{path}"})

    def edit(self, path, old, new, answer=None, **extra):
        return call("Edit", {"file_path": f"{self.root}/{path}", "old_string": old, "new_string": new}, answer, **extra)

    def write(self, path, content, answer=None, **extra):
        return call("Write", {"file_path": f"{self.root}/{path}", "content": content}, answer, **extra)

    def notebook(self, path, source, answer=None, **value):
        return call("NotebookEdit", {"notebook_path": f"{self.root}/{path}", "new_source": source, **value}, answer)


def plan(version, markdown, answer=None, **extra):
    """Blocks of two turns that propose a plan: newer CLIs read it from a file they name."""
    if tuple(int(x) for x in version.split(".")) >= (2, 0, 60):
        return [
            [call("Write", {"file_path": "{PLAN_FILE}", "content": markdown})],
            [call("ExitPlanMode", {"plan": markdown}, answer, **extra)],
        ]
    return [[call("ExitPlanMode", {"plan": markdown}, answer, **extra)]]


def option(label, description):
    return {"label": label, "description": description}


def question(ask, header, *options, multi=False):
    return {
        "question": ask,
        "header": header,
        "multiSelect": multi,
        "options": [option(*o) if isinstance(o, tuple) else o for o in options],
    }


def ask(*questions, answer=None, **extra):
    return call("AskUserQuestion", {"questions": list(questions)}, answer, **extra)


CODEX_MODEL = {
    # keep-sorted start
    "0.101.0": "gpt-5.3-codex",
    "0.115.0": "gpt-5.4",
    "0.122.0": "gpt-5.4",
    "0.124.0": "gpt-5.4",
    "0.129.0": "gpt-5.5",
    "0.135.0": "gpt-5.5",
    "0.145.0": "gpt-5.6-sol",
    "0.155.0": "gpt-6-astra",
    "0.165.0": "gpt-6.1-sol",
    "0.174.0": "gpt-6.2-sol",
    "0.180.0": "gpt-6.2-sol",
    # keep-sorted end
}


CODE_MODE = {"gpt-5.6-sol", "gpt-6-astra", "gpt-6.1-sol", "gpt-6.2-sol"}


def session(ident, agent, version, repo, prompt, turns, width=100, height=40, lang="ja", **extra):
    if agent == "codex":
        extra.setdefault("model", CODEX_MODEL[version])
        extra.setdefault("code_mode", extra["model"] in CODE_MODE)
        if version in ("0.122.0", "0.123.0"):
            extra.setdefault("features", ["codex_hooks = true"])
    return {
        "id": ident,
        "agent": agent,
        "version": version,
        "repo": repo,
        "prompt": prompt,
        "turns": turns,
        "width": width,
        "height": height,
        "lang": lang,
        **extra,
    }


def save(path, sessions):
    names = [s["id"] for s in sessions]
    if len(names) != len(set(names)):
        raise ValueError("two sessions share an id")
    with open(path, "w") as f:
        for s in sessions:
            f.write(json.dumps(s, ensure_ascii=False) + "\n")
