"""Record scripted sessions of real agent CLIs, several at a time. Resumable.

Usage: record.py SPECS.jsonl OUT_DIR [--workers N] [--root DIR] [--only TEXT] [--show]
A session whose OUT_DIR/<id>.jsonl exists is skipped, so an interrupted run just
continues. Needs root on Linux (private namespaces, see sandbox.py), tmux and
Python 3.11. DIR holds cli/ (install_clis.sh), shims/ (install_shims.sh),
repos-git/ (make_repos.py), trust/ (empty at first) and gitconfig.

One line of SPECS is one session (made by make_specs.py, race_specs.py, ...):
  id, agent (claude, codex), version, repo, width, height, lang, prompt
  turns       what the scripted model answers: lists of text blocks and calls;
              a call that will be asked about has "answer"
  subs        {prompt of a subagent: its turns}
  timeline    for races: exact steps instead of the calls' own answers
  hooks       pr (PermissionRequest), full (also PostToolUse), none
  hook_timeout, hook_count, mcp, settings, args, env, untrusted, setup, pre_keys,
  model, approval, sandbox, code_mode, app_server (Codex), snapshot
"answer": {"via": "pick", "pick": yes|always|no|no_msg|yes_msg|esc|ask|keys, ...}
in the terminal, {"via": "hook", "do": allow|deny, ...} through the hook,
{"via": "release", "pick": ...} for an empty hook answer and then the terminal,
{"via": "app", "result": {...}} through Codex's app-server.

One line of OUT_DIR/<id>.jsonl is one question; the first line describes the session.
"""

import argparse
import json
import os
import shutil
import signal
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

# All modules load here: inside the sandbox this folder has another path.
import agents  # noqa: E402
import mock_model  # noqa: E402
import sandbox  # noqa: E402
import session  # noqa: E402

LIMIT = 150
FREE_GIB = 10  # pause below this much free disk; a Codex home alone copies about 400 MB


def prepare(folder, root, spec):
    shutil.rmtree(folder, ignore_errors=True)
    os.makedirs(f"{folder}/home/work")
    os.makedirs(f"{folder}/data")
    cached = f"{root}/repos-git/{spec['repo']}"
    subprocess.run(["cp", "-a", cached, f"{folder}/home/work/{spec['repo']}"], check=True)
    if os.path.isdir(cached + ".git"):
        subprocess.run(["cp", "-a", cached + ".git", f"{folder}/home/work/.remote.git"], check=True)
    shutil.copy(f"{root}/gitconfig", f"{folder}/home/.gitconfig")


def inside(spec):
    on_ask = None
    if spec.get("snapshot"):

        def on_ask(run, record):
            target = f"/rec-data/snap/{record['call_id']}"
            shutil.copytree(run.repo, target, symlinks=True)

    trust = f"/trust/{spec['agent']}-{spec['version']}.toml"
    if os.path.exists(trust):
        with open(trust) as f:
            spec["trust_state"] = f.read()
    done = session.Session(spec, mock_model.Model(8940), on_ask).run()
    first = done.model.script.get("first_request") or {}
    done.summary["tools"] = [
        {"name": t.get("name") or t.get("type"), "kind": t.get("type")}
        for t in first.get("tools") or [t for i in first.get("input", []) for t in i.get("tools", [])]
    ]
    if spec.get("keep_request"):
        with open("/rec-data/first_request.json", "w") as f:
            json.dump(first, f, ensure_ascii=False)
    config = f"{agents.HOME}/.codex/config.toml"
    if spec["agent"] == "codex" and os.path.exists(config):
        with open(config) as f:
            state = f.read().partition("[hooks.state]")
        with open("/rec-data/trust.toml", "w") as f:
            f.write(state[1] + state[2])
    with open("/rec-data/out.jsonl", "w") as f:
        f.write(
            json.dumps(
                {"summary": done.summary, "spec": {k: v for k, v in spec.items() if k != "turns"}}, ensure_ascii=False
            )
            + "\n"
        )
        for record in done.records.values():
            f.write(json.dumps(record, ensure_ascii=False) + "\n")


def start(folder, root, spec):
    prepare(folder, root, spec)
    binds = {"/rec": HERE, "/agents": f"{root}/cli", "/shims": f"{root}/shims", "/trust": f"{root}/trust"}
    sys.stdout.flush()
    log = os.open(f"{folder}/log", os.O_WRONLY | os.O_CREAT | os.O_TRUNC)

    def body():
        os.dup2(log, 2)
        inside(spec)

    return sandbox.run(folder, binds, body, spec.get("host", "devbox"))


def collect(folder, root, out, spec, code):
    made = f"{folder}/data/out.jsonl"
    if not os.path.exists(made):
        with open(f"{folder}/log", errors="replace") as f:
            tail = f.read()[-1500:]
        with open(f"{out}/{spec['id']}.failed", "w") as f:
            f.write(f"exit {code}\n{tail}\n")
        return f"FAILED {spec['id']}: {tail.strip().splitlines()[-1:] or code}"
    learned = f"{folder}/data/trust.toml"
    if os.path.exists(learned) and "trusted_hash" in open(learned).read():
        shutil.copy(learned, f"{root}/trust/codex-{spec['version']}.toml")
    if spec.get("snapshot"):
        shutil.rmtree(f"{out}/{spec['id']}.snap", ignore_errors=True)
        if os.path.isdir(f"{folder}/data/snap"):
            shutil.move(f"{folder}/data/snap", f"{out}/{spec['id']}.snap")
    shutil.copy(made, f"{out}/{spec['id']}.part")
    os.rename(f"{out}/{spec['id']}.part", f"{out}/{spec['id']}.jsonl")
    failed = f"{out}/{spec['id']}.failed"
    if os.path.exists(failed):
        os.remove(failed)
    with open(made) as f:
        s = json.loads(f.readline())["summary"]
    return f"{spec['id']} {s['agent']} {s['version']} questions={s['questions']} {s['seconds']}s {s['problem'] or ''}"


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("specs")
    parser.add_argument("out")
    parser.add_argument("--workers", type=int, default=5)
    parser.add_argument("--root", default=os.path.dirname(HERE))
    parser.add_argument("--only", default="")
    args = parser.parse_args()
    os.makedirs(args.out, exist_ok=True)
    with open(args.specs) as f:
        todo = [json.loads(line) for line in f if line.strip()]
    todo = [s for s in todo if args.only in s["id"] and not os.path.exists(f"{args.out}/{s['id']}.jsonl")]
    print(f"{len(todo)} sessions to record", flush=True)
    todo.reverse()
    running = {}
    free = list(range(args.workers))
    while todo or running:
        while todo and free:
            if shutil.disk_usage(args.root).free < FREE_GIB << 30:
                if not running:
                    print(f"paused: less than {FREE_GIB} GiB free", flush=True)
                    time.sleep(30)
                break
            slot, spec = free.pop(), todo.pop()
            folder = f"{args.root}/work/{os.path.basename(args.out)}-{slot}"
            running[start(folder, args.root, spec)] = (slot, folder, spec, time.time())
        pid, status = os.waitpid(-1, os.WNOHANG)
        if pid in running:
            slot, folder, spec, _ = running.pop(pid)
            free.append(slot)
            print(collect(folder, args.root, args.out, spec, status), flush=True)
            shutil.rmtree(folder, ignore_errors=True)
            continue
        for pid, (_, _, spec, since) in running.items():
            if time.time() - since > LIMIT:
                print(f"time limit: {spec['id']}", flush=True)
                os.kill(pid, signal.SIGKILL)
        time.sleep(0.05)


if __name__ == "__main__":
    main()
