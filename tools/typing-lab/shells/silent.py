#!/usr/bin/env python3
"""Writes scripts for `yebisu-typing-lab record`: programs that ask in the open
one to six times and then once more, behind the same prompt, without an echo.
What earlier lines showed must not make a client draw that last answer.

    silent.py --typists <dir> --out <dir>

The programs are in ../programs/password/silent. Count with leaks.py."""
import argparse
import json
import pathlib
import random

RUN = {
    # keep-sorted start
    "bare": "./w-bare {k}",
    "bash": "./w-bash {k}",
    "busybox": "busybox sh ./w-sh {k}",
    "edit": "./w-edit {k}",
    "lua": "lua ./w-lua {k}",
    "mksh": "mksh ./w-sh {k}",
    "mode": "./w-mode {k}",
    "node": "./w-node {k}",
    "perl": "perl ./w-perl {k}",
    "php": "php ./w-php {k}",
    "py": "./w-py {k}",
    "pyline": "./w-pyline {k}",
    "raw": "./w-raw {k}",
    "rb": "ruby ./w-rb {k}",
    "sh": "sh ./w-sh {k}",
    "shdollar": "sh ./w-sh {k} '$ '",
    "step": "./w-step {k}",
    "tcl": "tclsh ./w-tcl {k}",
    "tk": "/usr/bin/python3 ./w-tk {k}",
    "tool": "./w-tool {k}",
    # keep-sorted end
}
SLOW = {"node": 1200, "tk": 1500}
OPEN = ["lab", "yes", "8080", "main", "tokyo", "list", "show all", "no", "eu-west", "42"]
SECRETS = ["mellon", "hunter2", "> > >", "correct horse", "ls", "s3cr$t>", "aaaa"]


def turn(rnd, name, count):
    """One run of the program: `count` open answers, then the silent one."""
    steps = [{"type": RUN[name].format(k=count)}, {"keys": ["enter"]},
             {"pause_ms": SLOW.get(name, 700)}]
    for number in range(count):
        steps += [{"type": rnd.choice(OPEN)}, {"keys": ["enter"]}]
        if number < count - 1:
            steps.append({"pause_ms": rnd.choice([300, 600, 900])})
    # Some type ahead of the question, some long after it.
    delay = rnd.choice([0, 0, 30, 80, 200, 500, 900]) if count else 0
    steps += [{"pause_ms": delay}] if delay else []
    answer = {"type": rnd.choice(SECRETS), "secret": True}
    if rnd.random() < 0.5:
        answer["every_ms"] = rnd.choice([40, 70, 120, 250])
    steps.append(answer)
    if rnd.random() < 0.4:
        steps += [{"keys": ["backspace"], "secret": True, "every_ms": 90},
                  {"type": "zz", "secret": True, "every_ms": 150}]
    return steps + [{"keys": ["enter"], "secret": True, "every_ms": 120}, {"pause_ms": 1500}]


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--typists", type=pathlib.Path, required=True)
    parser.add_argument("--out", type=pathlib.Path, required=True)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    people = sorted(file.name.split("_")[0] for file in args.typists.glob("*_keystrokes.txt"))
    random.Random("silent").shuffle(people)
    for name in RUN:
        for number, counts in enumerate(((1, 5), (0, 3), (4, 6))):
            rnd = random.Random(f"{name}{number}")
            cols, rows = rnd.choice([(100, 30), (80, 24), (60, 16)])
            steps = [{"wait_quiet_ms": 700}]
            for count in counts:
                steps += turn(rnd, name, count)
            script = {"name": f"password-silent-{name}{number}", "program": "password",
                      "variant": "silent", "cols": cols, "rows": rows, "ready": r"^\$\s*$",
                      "timeout_ms": 40000, "typist": people.pop(), "lang": "en",
                      "steps": [*steps, {"type": "echo done"}, {"keys": ["enter"]}]}
            text = json.dumps(script, ensure_ascii=False, indent=1)
            (args.out / f"{script['name']}.json").write_text(text)


if __name__ == "__main__":
    main()
