"""A small stand-in for a coding agent: it follows a script, runs real programs
in its terminal, reports its status as OSC 7501, and writes down what really
happened (exit codes, commit ids, moments) in a file the report never sees.

    python3 agent.py SCRIPT.json TRUTH.jsonl
"""
import base64
import json
import os
import select
import subprocess
import sys
import termios
import textwrap
import time

SCRIPT, TRUTH = sys.argv[1], sys.argv[2]
PLAN = json.load(open(SCRIPT))
CODEX = PLAN.get("style") == "codex"
SAYS, ANSWERS = ("•", "└") if CODEX else ("●", "⎿")
REPORTS = PLAN.get("reports", True)
TITLES = PLAN.get("titles", True)
task = {}


def log(**facts):
    with open(TRUTH, "a") as out:
        out.write(json.dumps(dict(facts, at=time.time()), ensure_ascii=False) + "\n")


def write(text):
    sys.stdout.write(text)
    sys.stdout.flush()


def report(state, **fields):
    if not REPORTS:
        return
    parts = ["state=" + state, "app=" + PLAN.get("app", "stand-in")]
    if TITLES and task.get("name"):
        fields.setdefault("title", task["name"])
    for key, value in fields.items():
        coded = value if key in ("kind", "progress") else base64.b64encode(str(value).encode()).decode()
        parts.append(f"{key}={coded}")
    write("\033]7501;" + ":".join(parts) + "\033\\")


def say(text):
    width = os.get_terminal_size().columns - 6
    for number, paragraph in enumerate(text.split("\n")):
        rows = textwrap.wrap(paragraph, width) or [""]
        for row_number, row in enumerate(rows):
            write((SAYS + " " if number == row_number == 0 else "  ") + row + "\r\n")
    write("\r\n")


def answer(text, first):
    write(("  " + ANSWERS + "  " if first else "     ") + text + "\r\n")


def run(step):
    command = step["run"]
    write(f"{SAYS} Ran {command}\r\n" if CODEX else f"{SAYS} Bash({command})\r\n")
    report("working", msg="Running " + command)
    program = subprocess.Popen(command, shell=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    first = True
    for line in program.stdout:
        answer(line.rstrip("\n"), first)
        first = False
    code = program.wait()
    if first:
        answer("(No output)", True)
    write("\r\n")
    facts = {"ran": command, "code": code}
    if "git commit" in command and code == 0:
        facts["commit"] = subprocess.check_output(["git", "rev-parse", "--short=7", "HEAD"], text=True).strip()
    log(**facts)


def ask(step):
    question, choices = step["ask"], step.get("choices", ["Yes", "No"])
    rule = "─" * (os.get_terminal_size().columns - 1)
    write(f"{rule}\r\n {step.get('what', '')}\r\n\r\n {question}\r\n")
    for number, choice in enumerate(choices, 1):
        write(f" {'❯' if number == 1 else ' '} {number}. {choice}\r\n")
    write("\r\n tab to amend · esc to cancel\r\n")
    report("blocked", kind=step.get("kind", "permission"), msg=step.get("msg", question))
    log(asked=question)
    termios.tcflush(0, termios.TCIFLUSH)
    os.read(0, 4096)
    log(answered=question)
    write(f"\033[{len(choices) + 7}A\033[J")
    report("working")


def work(seconds, message):
    """A spinner, as agents draw it: one row, again and again."""
    end = time.time() + seconds
    began = time.time()
    while time.time() < end:
        write(f"\r\033[K✻ {message}… ({int(time.time() - began)}s · esc to interrupt)")
        time.sleep(0.25)
    write("\r\033[K")


def next_task():
    """Waits until somebody types the next task."""
    write("─" * 60 + "\r\n❯ ")
    text = b""
    while not text.rstrip(b" ").endswith((b"\r", b"\n")):
        if select.select([0], [], [], 0.5)[0]:
            text += os.read(0, 4096)
    typed = text.decode("utf-8", "replace").replace("\033[200~", "").replace("\033[201~", "").strip()
    write("\r\033[1A\033[J" + "❯ " + typed.split("\n")[0] + "\r\n\r\n")


def main():
    mode = termios.tcgetattr(0)
    mode[3] &= ~(termios.ECHO | termios.ICANON)
    termios.tcsetattr(0, termios.TCSANOW, mode)
    report("idle")
    for step in PLAN["steps"]:
        if "task" in step:
            if step.get("typed"):
                next_task()
            task.clear()
            task.update(name=step["task"])
            log(task=step["task"])
            report("working")
        elif "say" in step:
            say(step["say"])
        elif "run" in step:
            run(step)
        elif "write" in step:
            with open(step["write"], "w") as out:
                out.write(step["text"])
            write(f"{SAYS} Update({step['write']})\r\n")
            answer(f"Wrote {step['text'].count(chr(10))} lines", True)
            write("\r\n")
        elif "ask" in step:
            ask(step)
        elif "work" in step:
            report("working", msg=step.get("msg", "Thinking"), **({"progress": step["progress"]} if "progress" in step else {}))
            work(step["work"], step.get("msg", "Thinking"))
        elif "silent" in step:
            log(silent=True)
            time.sleep(step["silent"])
            log(silent=False)
        elif "start" in step:
            subprocess.run([os.environ["HC"], *step["start"]], stdout=subprocess.DEVNULL, check=False)
        elif "prompt" in step:
            # A program that stops at a plain question and reports nothing.
            write(step["prompt"])
            log(asked=step["prompt"].strip())
            os.read(0, 4096)
        elif "limit" in step:
            answer(step["limit"], True)
            write("\r\n")
            report("error", msg=step["limit"])
            log(over="error", said=step["limit"])
        elif "done" in step:
            say(step["done"])
            write(f"✻ Worked for {step.get('minutes', 3)}m 12s\r\n\r\n")
            report(step.get("state", "done"))
            log(over=step.get("state", "done"), said=step["done"])
        elif "raise" in step:
            log(over="crash", said=step["raise"])
            raise RuntimeError(step["raise"])
        elif "draft" in step:
            # Somebody began to type into the input line and left it.
            write("─" * 60 + "\r\n❯ " + step["draft"] + "\r\n" + "─" * 60 + "\r\n  ? for shortcuts\r\n")
        elif "interrupted" in step:
            answer("Interrupted · What should Claude do instead?", True)
            write("\r\n")
            report("idle")
            log(over="interrupted")
        elif "exit" in step:
            log(over="exit", code=step["exit"])
            sys.exit(step["exit"])
        elif "rest" in step:
            time.sleep(step["rest"])
    while True:
        time.sleep(1)


main()
