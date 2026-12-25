#!/usr/bin/env python3
"""Writes scripts for `yebisu-typing-lab record`: people at work in shells and
line editors, and secrets typed before, at and after prompts that do not echo.

    sessions.py work    --typists <dir> --out <dir> [--seed a] [--people 5] [--only zsh]
    sessions.py secrets --typists <dir> --out <dir> [--seed a] [--people 5]

The same seed gives the same scripts. Record them without a busy host and with
`env --default-signal=INT`, then see leaks.py."""
import argparse
import json
import pathlib
import random

WIDTHS = [(100, 30), (80, 24), (64, 40), (120, 40), (52, 30)]
SHELLS = ("bash", "zsh", "fish")
COMMANDS = ["ls -la", "cd src", "git status", "pwd", "echo $HOME", "ls docs", "uname -a", "cd ..",
            "cat README.md | wc -l", "grep -n def src/greet.py", "mkdir -p tmp/a && ls tmp"]
PYTHON = ["x = 1 + 2", 'print("hello, world")', "import math", "[n * n for n in range(10)]",
          'name = "lab"', "len(name)", '"a,b,c".split(",")']
NODE = ["const a = [1, 2, 3]", "a.map(x => x * 2)", 'console.log("hi")', "process.version",
        "let n = 5", "n ** 3", "JSON.stringify({a: 1})"]


class Session:
    """The steps of one session, as a person would do them."""

    def __init__(self, rnd, program, variant, cols):
        self.rnd, self.program, self.variant, self.cols = rnd, program, variant, cols
        self.steps, self.number = [], rnd.randint(0, 10)

    def add(self, **step):
        self.steps.append(step)
        return self

    def type(self, text):
        return self.add(type=text)

    def keys(self, *names, **more):
        return self.add(keys=list(names), **more)

    def pause(self, ms=None):
        return self.add(pause_ms=ms or self.rnd.choice([350, 500, 700, 900, 1300]))

    def enter(self, ms=None):
        return self.keys("enter").pause(ms)

    def sentence(self):
        self.number += 1
        return self.add(sentence=self.number % 14)

    def clear(self):
        both = [] if self.program in ("zsh", "cooked", "less") else ["ctrl+e"]
        return self.keys(*both, "ctrl+u").pause(300)

    # What people do, one block each.

    def simple(self):
        lines = {"python3": PYTHON, "node": NODE}.get(self.program, COMMANDS)
        for line in self.rnd.sample(lines, 5):
            self.type(line).enter()

    def prose(self):
        self.type("echo ").sentence().clear()

    def comment(self):
        self.sentence().keys("ctrl+a").type("# ").enter()

    def history(self):
        self.type("echo one two three").enter().keys("up").pause(400)
        self.keys("up").pause(300).keys("down").pause(500)
        self.keys(*["backspace"] * 5).type("four").enter()

    def edit(self):
        self.type("git commit -m wip --amend").pause(300).keys("ctrl+a").type("time ")
        self.keys("ctrl+e").type(" --no-edit").keys("alt+b", "alt+b").type("x")
        self.keys("alt+f", "alt+d", "ctrl+w", "ctrl+k").type("done").keys("ctrl+u").pause(300)

    def words(self):
        self.type("cp src/test_greet.py /tmp/some-dir/new_name.txt").pause(300)
        self.keys("alt+backspace", "alt+backspace").type("old.txt")
        self.keys("alt+b", "alt+b", "alt+b", "alt+f", "ctrl+w").type("y ")
        self.keys("ctrl+e", "ctrl+w").clear()

    def arrows(self):
        self.sentence().keys(*["left"] * self.rnd.randint(4, 9), every_ms=90).type("well ")
        self.keys("right", "right", "right", "backspace", "backspace", "end", "home").type("so ")
        self.keys("ctrl+e", *["backspace"] * 4).clear()

    def tab(self):
        self.type("cat sr").keys("tab").pause(300).type("gr").keys("tab").pause(400).enter()

    def search(self):
        self.type("echo needle in a haystack").enter().type("ls").enter()
        self.keys("ctrl+r").pause(300).type("need").pause(500).enter()

    def abandoned(self):
        self.type("rm -rf half a line").pause(200).keys("ctrl+c").pause(500)
        self.sentence().keys("ctrl+c").pause(400).type("ls").enter()

    def long(self):
        self.type("echo ").sentence().type(" and ").sentence().type(" then ").sentence().pause(300)
        self.keys(*["left"] * 12, every_ms=50).type("really ").keys("ctrl+a").pause(200)
        self.keys("ctrl+e").pause(200)
        self.keys(*["backspace"] * self.rnd.randint(20, 45), every_ms=45).type("the end").clear()

    def last_column(self):
        text = "echo " + "xxx " * 40
        self.type(text[: self.cols - self.rnd.randint(1, 14)]).sentence()
        self.keys(*["backspace"] * 35, every_ms=60).type("tail").clear()

    def jobs(self):
        self.type("sleep 1 &").enter(300).sentence().clear().type("ls").enter(1200)

    def output(self):
        self.type("(sleep 1; echo output from below) &").enter(400).sentence().pause(1200)
        self.type(" more words").pause(500).keys("ctrl+c").pause(500)

    def cleared(self):
        self.type("clear").enter().type("echo fresh").keys("ctrl+l").pause(300)
        self.type(" start").enter()

    def bottom(self):
        self.type("seq 1 60").enter().type("echo ").sentence().type(" and ").sentence()
        self.type(" plus ").sentence().keys(*["backspace"] * 30, every_ms=50).enter()

    def block(self):
        first, body, last = {
            "python3": ("for i in range(3):", "print(i)", ""),
            "node": ("function f(x) {", "return x + 1", "}"),
            "fish": ("for f in a b", "echo $f", "end"),
        }.get(self.program, ("for f in src/*; do", 'echo "$f"', "done"))
        indent = "    " if self.variant == "readline" else ""
        self.type(first).enter(300).type(indent + body).enter(300)
        (self.type(last) if last else self).enter()

    def japanese(self):
        self.type("echo ").add(commit=["今日は", "良い天気", "ですね。"])
        self.keys("backspace", "backspace").add(commit=["日本語の", "確定文字を"])
        self.keys("left", "left").add(commit=["正しく"]).keys("ctrl+e").enter()

    def pasted(self):
        self.type("echo ").add(paste="git log --oneline --graph").type(" | cat").enter()

    def ahead(self):
        self.type("sleep 0.3").keys("enter").type("echo typed ahead").enter()

    def lines(self):
        for _ in range(3):
            self.sentence().enter(250)

    def look_for(self):
        for word in self.rnd.sample(["fox", "lazy dog", "quick", "brown", "over the", "399"], 3):
            self.add(keys=["/"], input=False).type(word).enter()
            self.add(keys=["n", "n"], input=False).pause(300)


EDITOR = ["prose", "comment", "history", "edit", "words", "arrows", "abandoned", "long",
          "last_column", "japanese", "block"]
SHELL = EDITOR + ["tab", "search", "jobs", "output", "cleared", "bottom", "pasted", "ahead"]
WORK = [
    ("bash", "plain", SHELL, r"^\$\s*$"),
    ("bash", "color", SHELL, r"^lab@ipad:~/demo\$\s*$"),
    ("bash", "twoline", SHELL, r"^└─❯\s*$"),
    ("zsh", "plain", SHELL, r"^lab%\s*$"),
    ("zsh", "plugins", SHELL, r"^lab ~/demo ❯"),
    ("fish", "default", SHELL, r"^root@\S+ ~/demo# *$"),
    ("python3", "pyrepl", EDITOR, r"^>>>\s*$"),
    ("python3", "readline", EDITOR, r"^>>>\s*$"),
    ("node", "default", EDITOR, r"^>\s*$"),
    ("cooked", "default", ["lines"], r"^cat: type"),
    ("less", "default", ["look_for"], r"^long\.txt\s*$"),
]

# Commands that ask, and letters that are near them on the screen.
ASK = {
    "shell": [("read -s x", "read "), ('read -s -p "Password: " x', ": "),
              ("read -s -p '$ ' x", "$ "), ("read -s -p PIN x", "NPI"),
              ("python3 -c 'import getpass; getpass.getpass()'", "getpass: "),
              ("./mask '*'", "*mask"), ("./mask '●'", "●mask"), ("./slow", "slow: "),
              ("./form", "form> "), ("ssh -F ../ssh_config lab-host", "ssh lab-host: "),
              ("sleep 0.4; read -s x", "sleep")],
    "nobody": [("sudo -k; sudo true", "sudotrue: "), ("passwd", "passwd: "),
               ("sudo ls", "sudols: ")],
    "zsh": [("read -s x", "read "), ("read -s 'x?Password: '", ": "),
            ("read -s 'x?lab% '", "lab% "), ("ssh -F ../ssh_config lab-host", "ssh ")],
    "fish": [("read -s x", "read> "), ("read -s -P 'Password: ' x", ": "),
             ("../demo/mask '*'", "*"), ("../demo/slow", "slow")],
}
SECRETS = ["correct horse", "hunter2", "s3cr$t>", "p*ss●word", "tr0ub4dor&3", "sudo ls", "aaaaaaa"]
READY = {"shell": r"^\$\s*$", "nobody": r"^\$\s*$", "zsh": r"^lab%\s*$",
         "fish": r"^root@\S+ ~/demo# *$"}


def secret(rnd, near):
    if rnd.random() < 0.15:
        return [{"paste": "pasted-secret", "secret": True, "every_ms": 80}]
    text = rnd.choice(SECRETS)
    if rnd.random() < 0.5:
        text = "".join(rnd.choice(near) for _ in range(rnd.randint(4, 12))).strip() or "pw"
    step = {"type": text, "secret": True}
    if rnd.random() < 0.5:
        step["every_ms"] = rnd.choice([35, 60, 90, 140])
    steps = [step]
    if rnd.random() < 0.3:
        erase = ["backspace"] * rnd.randint(1, 3)
        steps.append({"keys": erase, "secret": True, "every_ms": 80})
        steps.append({"type": rnd.choice(near) + "x", "secret": True, "every_ms": 70})
    return steps


def secret_steps(rnd, variant):
    steps = [{"wait_quiet_ms": 700}]
    for command, near in rnd.sample(ASK[variant], min(len(ASK[variant]), 5)):
        if rnd.random() < 0.6:
            steps += [{"type": rnd.choice(["ls", "echo hello", "pwd"])}, {"keys": ["enter"]},
                      {"pause_ms": rnd.choice([1, 100, 400, 900])}]
        steps += [{"type": command}, {"keys": ["enter"]}]
        delay = rnd.choice([0, 0, 40, 120, 250, 500, 900, 1500, 2000])
        steps += [{"pause_ms": delay}] if delay else []
        if "form" in command:
            steps += [{"type": "lab", "every_ms": 120}, {"keys": ["enter"]}]
        again = "sudo" in command or "ssh" in command
        for _ in range(3 if again else 1):
            steps += secret(rnd, near)
            steps.append({"keys": ["enter"], "secret": True, "every_ms": 90})
            if rnd.random() < 0.5:
                steps.append({"pause_ms": rnd.choice([30, 200, 600, 2300])})
        slow = again or "passwd" in command
        steps += [{"pause_ms": 9000 if slow else 3200}, {"keys": ["ctrl+c"]}, {"pause_ms": 500}]
    return steps + [{"type": "echo done"}, {"keys": ["enter"]}]


def work_steps(rnd, deck, blocks, program, variant, cols, first):
    session = Session(rnd, program, variant, cols)
    session.add(wait_quiet_ms=700)
    if first and program not in ("cooked", "less"):
        session.simple()
    for _ in range(6):
        if not deck:
            deck.extend(rnd.sample(blocks, len(blocks)))
        getattr(session, deck.pop())()
    return session.steps


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("kind", choices=["work", "secrets"])
    parser.add_argument("--typists", type=pathlib.Path, required=True)
    parser.add_argument("--out", type=pathlib.Path, required=True)
    parser.add_argument("--seed", default="a")
    parser.add_argument("--people", type=int, default=5)
    parser.add_argument("--only", default="")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    people = sorted(file.name.split("_")[0] for file in args.typists.glob("*_keystrokes.txt"))
    random.Random(f"{args.kind}/{args.seed}").shuffle(people)

    def write(name, program, variant, ready, size, steps):
        who = people.pop()
        script = {"name": name, "program": program, "variant": variant, "cols": size[0],
                  "rows": size[1], "ready": ready, "timeout_ms": 40000, "typist": who,
                  "lang": "en", "steps": steps}
        text = json.dumps(script, ensure_ascii=False, indent=1)
        (args.out / f"{name}.json").write_text(text)

    if args.kind == "secrets":
        for variant in ASK:
            for number in range(args.people):
                name = f"password-{variant}-{args.seed}{number}"
                rnd = random.Random(name)
                size = rnd.choice([(100, 30), (80, 24), (60, 16)])
                write(name, "password", variant, READY[variant], size, secret_steps(rnd, variant))
        return
    for program, variant, blocks, ready in WORK:
        label = program if variant == "default" else f"{program}-{variant}"
        if args.only not in label:
            continue
        deck = []
        for number in range(args.people):
            name = f"{label}-{args.seed}{number}"
            rnd = random.Random(name)
            size = rnd.choice(WIDTHS)
            steps = work_steps(rnd, deck, blocks, program, variant, size[0], number % 2 == 0)
            write(name, program, variant, ready, size, steps)


if __name__ == "__main__":
    main()
