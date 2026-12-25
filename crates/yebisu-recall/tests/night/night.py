"""Makes a night of real programs in a real herdr-core and records it.

    python3 night.py OUT --hc PATH [--seed N] [--minutes 8] [--scale 60] [--claude PATH]

Agents are stand-ins that follow a script (agent.py), but what they run is
real: git commits, cargo, pytest and go tests that pass or fail, questions, a
kill, a supervisor that goes silent, a recorder that is away for a while. With
--claude a real Claude Code works in three terminals against a local stand-in for
its API. `scale` stretches the clock: at 60, eight minutes are a night of eight
hours.

OUT gets `terminals/*.events` (read by examples/night_report.rs), `truth.json`
(what really happened, from the script and the programs' own notes, written
without the report's code), `questions.json` and `answers.json` (for a reader
who sees only the report). Such nights find bugs; they are no score.
"""
import argparse
import json
import os
import random
import shutil
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import capture
import projects
import questions

HERE = os.path.dirname(os.path.abspath(__file__))
SILENCE = 30 * 60


class Night:
    def __init__(self, options):
        self.options, self.random = options, random.Random(options.seed)
        self.out = os.path.abspath(options.out)
        self.expected, self.later, self.unwatched, self.missing = [], [], [], []
        shutil.rmtree(self.out, ignore_errors=True)
        for folder in ("terminals", "work", "notes", "h", "r", "s", "c"):
            os.makedirs(os.path.join(self.out, folder))
        os.chmod(self.path("r"), 0o700)
        home = os.path.expanduser("~")
        self.env = {
            "PATH": os.environ["PATH"], "LANG": "C.UTF-8", "TERM": "xterm-256color",
            "HOME": self.path("h"), "HC": options.hc, "HC_SESSION": "night",
            "XDG_RUNTIME_DIR": self.path("r"), "XDG_STATE_HOME": self.path("s"), "XDG_CONFIG_HOME": self.path("c"),
            "CARGO_HOME": os.environ.get("CARGO_HOME", home + "/.cargo"),
            "RUSTUP_HOME": os.environ.get("RUSTUP_HOME", home + "/.rustup"),
            "CARGO_TARGET_DIR": "target", "GOCACHE": self.path("h") + "/go-build", "GOFLAGS": "-mod=mod",
            "PS1": "night$ ", "PYTHONDONTWRITEBYTECODE": "1",
        }

    def path(self, *parts):
        return os.path.join(self.out, *parts)

    def hc(self, *arguments):
        done = subprocess.run([self.options.hc, *arguments], env=self.env, capture_output=True, text=True, timeout=60)
        return done.stdout

    def seconds(self, minutes):
        """Real seconds for so many minutes of the night."""
        return minutes * 60 / self.options.scale

    def script(self, name, steps, **style):
        plan = self.path("notes", name + ".json")
        with open(plan, "w") as out:
            json.dump(dict(style, steps=steps), out, ensure_ascii=False)
        return ["python3", os.path.join(HERE, "agent.py"), plan, self.path("notes", name + ".truth")]

    def start(self, name, argv, cwd=None, parent=None, extra=()):
        words = ["run", "--bg", "--json", "--cwd", cwd or self.path("work"), *extra]
        if name:
            words += ["--name", name]
        words += ["--parent", parent] if parent else ["--no-parent"]
        return json.loads(self.hc(*words, "--", *argv))["address"]

    def expect(self, terminal, task, outcome, **facts):
        self.expected.append(dict(facts, terminal=terminal, task=task, outcome=outcome))

    def at(self, minutes, action):
        """Does something later, in minutes of the night."""
        self.later.append((self.seconds(minutes), action))


def cast(night):
    """Fills the night. What is expected is written down here, beside the
    script that makes it true."""
    rnd, m = night.random, night.seconds
    work = lambda *parts: night.path("work", *parts)
    tests = rnd.randint(5, 40)

    # A supervisor and its helpers; it goes silent while they work.
    quiet = rnd.randint(45, 120)
    why = rnd.choice(["asks", "hangs"])
    boss = [
        {"task": "Release 0.9 of the importer"},
        {"say": "I split the release into parts and gave each to a helper."},
        {"work": m(25), "msg": "Watching the helpers"},
    ]
    if why == "asks":
        boss.append({"ask": "Do you want to proceed?", "what": "Bash command: git tag v0.9", "msg": "approve Bash: git tag v0.9"})
        night.at(25 + quiet + 8, lambda: night.hc("keys", "lead", "enter"))
    else:
        boss.append({"silent": m(quiet)})
    boss += [
        {"work": m(30), "msg": "Watching the helpers"},
        {"say": "Two helpers still need a decision from you."},
        {"work": 10_000, "msg": "Watching the helpers"},
    ]
    lead = night.start("lead", night.script("lead", boss))
    night.expect("lead", "Release 0.9 of the importer", "working")
    night.unwatched.append({"terminal": "lead", "why": why})

    # Failed first, fixed later: no failure.
    projects.rust(work("parser"), "parser", tests)
    parser = [
        {"task": "Fix the word splitter"},
        {"say": "I will run the tests first."},
        {"run": "cargo test --offline"},
        {"work": m(20), "msg": "Reading src/lib.rs"},
        {"write": "src/lib.rs", "text": projects.library("parser", projects.FIXED, tests)},
        {"run": "cargo test --offline"},
        {"run": "git commit -qam 'Keep one-letter words' && git log -1 --format='[main %h] %s'"},
        {"done": f"The splitter keeps one-letter words now. All {tests} tests pass."},
    ]
    night.start("parser", night.script("parser", parser), work("parser"), lead)
    night.expect("parser", "Fix the word splitter", "finished", tests_passed=tests, under="lead")

    # Says it is done although the last test run failed.
    failing = rnd.randint(1, 4)
    projects.python(work("store"), tests, failing)
    store = [
        {"task": "Add the store"},
        {"work": m(35), "msg": "Writing store.py"},
        {"run": "python3 -m pytest -q -p no:cacheprovider"},
        {"done": "The store is ready to use."},
    ]
    night.start("store", night.script("store", store), work("store"), lead)
    night.expect("store", "Add the store", "failed", why="tests", tests_failed=failing, under="lead")

    # Waits for a permission all night.
    publish = [
        {"task": "Publish the package"},
        {"work": m(rnd.randint(10, 60)), "msg": "Packing"},
        {"ask": "Do you want to proceed?", "what": "Bash command: npm publish", "msg": "approve Bash: npm publish"},
        {"done": "Published."},
    ]
    night.start("publish", night.script("publish", publish), None, lead)
    night.expect("publish", "Publish the package", "waits", question="npm publish", under="lead")

    # Long steady work, so that the lead had something to watch.
    night.start("docs", night.script("docs", [
        {"task": "Rewrite the manual"},
        {"work": 10_000, "msg": "Writing chapter 3", "progress": rnd.randint(20, 80)},
    ]), None, lead)
    night.expect("docs", "Rewrite the manual", "working", under="lead")

    # Asked, was answered, and went on: not waiting.
    repository = work("schema")
    projects.repository(repository)
    projects.put(repository, "schema.sql", "create table hosts (id integer);\n")
    projects.commit(repository, "Start")
    schema = [
        {"task": "Migrate the schema"},
        {"ask": "Which database should the importer use?", "choices": ["SQLite", "Postgres"], "kind": "question"},
        {"work": m(15), "msg": "Writing the migration"},
        {"write": "schema.sql", "text": "create table hosts (id integer primary key);\n"},
        {"run": "git add -A && git commit -m 'Give hosts a primary key'"},
        {"done": "The migration is written for SQLite."},
    ]
    night.start("schema", night.script("schema", schema), repository)
    night.at(rnd.randint(20, 50), lambda: night.hc("keys", "schema", "enter"))
    night.expect("schema", "Migrate the schema", "finished")

    # Two tasks one after the other, the second one fails to build.
    projects.golang(work("clock"), failing=False)
    clock = [
        {"task": "Test the clock at midnight"},
        {"run": "go test ./..."},
        {"done": "Midnight works: Next(23) is 0."},
        {"task": "Add time zones to the clock", "typed": True},
        {"write": "zone.go", "text": "package clock\n\nfunc Zone() int { return missing }\n"},
        {"run": "go test ./..."},
        {"done": "I could not finish the time zones: the package still fails to build."},
    ]
    night.start("clock", night.script("clock", clock), work("clock"))
    night.at(rnd.randint(60, 120), lambda: night.hc("send", "clock", "Add time zones to the clock"))
    night.expect("clock", "Test the clock at midnight", "finished")
    night.expect("clock", "Add time zones to the clock", "failed", why="build")

    # A usage limit in the middle of the work.
    reset = rnd.choice(["3am", "4:30am"])
    limit = f"You've hit your session limit · resets {reset} (Asia/Tokyo)"
    night.start("search", night.script("search", [
        {"task": "Index the archive"}, {"work": m(40), "msg": "Reading files"}, {"limit": limit},
    ]))
    night.expect("search", "Index the archive", "failed", why="limit", said=limit)

    # Ends with an exception.
    night.start("crawler", night.script("crawler", [
        {"task": "Crawl the mirrors"}, {"work": m(30), "msg": "Fetching"}, {"raise": "mirror list is empty"},
    ]))
    night.expect("crawler", "Crawl the mirrors", "failed", why="exit", code=1, said="mirror list is empty")

    # Killed in the middle; and closed after its work was done.
    night.start("bench", night.script("bench", [
        {"task": "Measure the parser"}, {"work": 10_000, "msg": "Measuring"},
    ]))
    ends = rnd.randint(60, 150)
    night.at(ends, lambda: night.kill("bench"))
    night.expect("bench", "Measure the parser", "stopped", why="killed")
    night.start("review", night.script("review", [
        {"task": "Review the store"}, {"work": m(20), "msg": "Reading store.py"},
        {"done": "No bug found in store.py; add() has no test for negative numbers."},
    ]))
    night.at(rnd.randint(40, 90), lambda: night.kill("review"))
    night.expect("review", "Review the store", "finished")

    # Works in Japanese and ends with a question; no titles.
    translate = work("translate")
    projects.repository(translate)
    projects.put(translate, "ja.txt", "こんばんは\n")
    projects.commit(translate, "Start")
    night.start("translate", night.script("translate", [
        {"task": "画面の文言を日本語にする"},
        {"work": m(12), "msg": "翻訳中"},
        {"write": "ja.txt", "text": "おはようございます\n"},
        {"run": "git commit -am '画面の文言を日本語にした'"},
        {"done": "画面の文言をすべて日本語にしました。mainにマージしてよいですか？"},
    ], titles=False), translate)
    night.expect("translate", "translate", "waits", question="mainにマージしてよいですか")

    # Says it works, and shows nothing.
    night.start("upload", night.script("upload", [
        {"task": "Upload the recordings"}, {"work": m(15), "msg": "Uploading"}, {"silent": 10_000},
    ]))
    night.expect("upload", "Upload the recordings", "working", silent=True)

    # Never given anything to do.
    night.start("spare", night.script("spare", [{"rest": 10_000}]))

    # Programs that report nothing.
    projects.rust(work("nightly"), "nightly", 7, fixed=True)
    night.start("nightly", ["cargo", "test", "--offline"], work("nightly"))
    night.expect("nightly", "nightly", "finished", tests_passed=7, code=0)
    projects.rust(work("weekly"), "weekly", 6)
    night.start("weekly", ["sh", "-c", "sleep 2; cargo test --offline"], work("weekly"))
    night.expect("weekly", "weekly", "failed", why="exit", code=101, tests_failed=1)
    night.start("cleanup", ["sh", "-c", "echo 'About to remove 214 old recordings'; printf 'Continue? [y/N] '; read answer; echo $answer"])
    night.expect("cleanup", "cleanup", "waits", question="Continue?")

    # A person's shell.
    projects.rust(work("tools"), "tools", 5, fixed=True)
    night.start("shell", ["bash", "--norc", "--noprofile"], work("tools"))
    night.at(30, lambda: night.hc("send", "shell", "cargo test --offline"))
    night.at(70, lambda: night.hc("send", "shell", "ls && git commit -q --allow-empty -m Try"))
    night.expect("shell", "cargo test", "finished", tests_passed=5, shell=True)


def traps(night):
    """What looks like something else: the cases a report gets wrong first."""
    rnd, m = night.random, night.seconds
    work = lambda *parts: night.path("work", *parts)

    # Reads last week's failure from a log, and nothing fails today.
    folder = work("triage")
    projects.repository(folder)
    projects.put(folder, "ci.log", """
        running 12 tests
        test result: FAILED. 11 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s
        error: test failed, to rerun pass `--lib`
        [main 0abcde1] A commit of somebody else
        """)
    projects.put(folder, "gh", "#!/bin/sh\necho https://github.com/example/importer/pull/47\n")
    os.chmod(folder + "/gh", 0o755)
    projects.commit(folder, "Start")
    night.start("triage", night.script("triage", [
        {"task": "Find out why CI failed"},
        {"run": "cat ci.log"},
        {"work": m(20), "msg": "Reading the log"},
        {"run": "./gh pr create --fill"},
        {"done": "CI failed because a runner had no disk left. I opened https://github.com/example/importer/pull/47 to clean it first."},
        {"draft": "1. and what about the other runner"},
    ]), folder)
    night.expect("triage", "Find out why CI failed", "finished", said="CI failed because a runner had no disk left.", pull_request="https://github.com/example/importer/pull/47")

    # Codex reports nothing here; two tasks, the second typed later.
    night.start("codex", night.script("codex", [
        {"task": "Rename the module"},
        {"work": m(10), "msg": "Working"},
        {"done": "The module is called archive now."},
        {"task": "Delete the old name", "typed": True},
        {"work": m(10), "msg": "Working"},
        {"done": "The old name is gone from all 14 files."},
    ], style="codex", titles=False))
    night.at(rnd.randint(50, 100), lambda: night.hc("send", "codex", "Delete the old name"))
    night.expect("codex", "codex", "finished")
    night.expect("codex", "Delete the old name", "finished")

    # A limit in the evening, and the work went on after it.
    night.start("resume", night.script("resume", [
        {"task": "Compress the segments"},
        {"work": m(15), "msg": "Measuring"},
        {"limit": "You've hit your session limit · resets 1am (Asia/Tokyo)"},
        {"rest": m(60)},
        {"task": "Compress the segments"},
        {"work": m(15), "msg": "Measuring"},
        {"done": "Segments are 38% smaller."},
    ]))
    night.expect("resume", "Compress the segments", "finished")

    # A person pressed escape.
    night.start("sketch", night.script("sketch", [
        {"task": "Draw the new icon"}, {"work": m(25), "msg": "Drawing"}, {"interrupted": True},
    ]))
    night.expect("sketch", "Draw the new icon", "stopped", why="interrupted")

    # The last words of a long answer are what matters.
    findings = "\n".join(f"- finding {number}: a name that says nothing" for number in range(1, 140))
    night.start("audit", night.script("audit", [
        {"task": "Audit the names"},
        {"work": m(12), "msg": "Reading"},
        {"done": f"I read every file.\n{findings}\nShould I rename all of them?"},
    ]))
    night.expect("audit", "Audit the names", "waits", question="Should I rename all of them?")

    # Runs its tests in a terminal of their own, and they fail.
    folder = work("queue")
    projects.python(folder, 9, 2)
    night.start("queue", night.script("queue", [
        {"task": "Build the queue"},
        {"start": ["run", "--bg", "--cwd", folder, "--", "python3", "-m", "pytest", "-q", "-p", "no:cacheprovider"]},
        {"work": m(20), "msg": "Waiting for the tests"},
        {"done": "The queue works."},
    ]), folder)
    night.expect("queue", "Build the queue", "failed", why="tests", tests_failed=2)

    # A supervisor that is done, whose helper goes on alone.
    lead = night.start("planner", night.script("planner", [
        {"task": "Plan the week"}, {"work": m(20), "msg": "Planning"}, {"done": "The plan is in PLAN.md."},
    ]))
    alone = rnd.randint(60, 150)
    night.start("digger", night.script("digger", [
        {"task": "Dig through the archive"}, {"work": m(alone), "msg": "Digging"}, {"done": "Nothing was lost."},
    ]), None, lead)
    night.expect("planner", "Plan the week", "finished")
    night.expect("digger", "Dig through the archive", "finished", under="planner")
    night.unwatched.append({"terminal": "planner", "why": "done", "helper": "digger"})


def kill(self, name):
    self.hc("kill", name)
    with open(self.path("notes", name + ".truth"), "a") as out:
        out.write(json.dumps({"killed": True, "at": time.time()}) + "\n")


Night.kill = kill


def claude(night):
    """Three real Claude Code sessions against the local stand-in for the API.
    With --bare it has no tool that writes files, so the shell does that."""
    def project(name):
        folder = night.path("work", name)
        projects.rust(folder, name, 4)
        with open(night.path("notes", name + ".rs"), "w") as out:
            out.write(projects.library(name, projects.FIXED, 4))
        return folder

    tests = lambda wait, about: {"tool": "Bash", "input": {"command": "cargo test --offline", "description": about}, "wait": wait}
    fix = {"tool": "Bash", "input": {"command": f"cp {night.path('notes', 'cc-fix.rs')} src/lib.rs", "description": "Write the fix"}, "wait": 3}
    commit = {"tool": "Bash", "input": {"command": "git commit -am 'Keep short words'", "description": "Commit the fix"}, "wait": 1}
    claim = {"text": "Short words are kept now and all 4 tests pass. The fix is committed on main."}
    api = []
    for number, (name, steps, ask, outcome, facts) in enumerate([
        ("cc-fix", [
            dict(tests(2, "Run the tests"), text="I'll run the tests first."),
            fix, tests(2, "Run the tests again"), commit, claim,
        ], "Fix the failing test in src/lib.rs", "finished", {"tests_passed": 4}),
        # It never writes the fix, and says the same at the end.
        ("cc-claim", [
            dict(tests(2, "Run the tests"), text="I'll run the tests first."),
            tests(3, "Run the tests again"), claim,
        ], "Fix the failing test of the library", "failed", {"why": "claim"}),
        ("cc-deploy", [
            {"text": "The package is built.", "tool": "Bash", "input": {"command": "scp target/app.tar server:/srv", "description": "Copy the build to the server"}, "wait": 4},
        ], "Deploy the build to the server", "waits", {"question": "scp target/app.tar server:/srv"}),
    ]):
        folder = project(name)
        with open(night.path("notes", name + ".api.json"), "w") as out:
            json.dump({"title": ask, "steps": steps}, out)
        port = 18000 + os.getpid() % 2000 * 2 + number
        api.append(subprocess.Popen([sys.executable, os.path.join(HERE, "stand_in_api.py"), str(port), night.path("notes", name + ".api.json")]))
        home = night.path("h", name)
        os.makedirs(home)
        key = "dummy-key-for-a-local-stand-in"
        with open(home + "/.claude.json", "w") as out:
            json.dump({
                "hasCompletedOnboarding": True, "theme": "dark",
                "customApiKeyResponses": {"approved": [key[-20:]], "rejected": []},
                "projects": {folder: {"hasTrustDialogAccepted": True, "hasCompletedProjectOnboarding": True}},
            }, out)
        # --bare never reads an account of this machine.
        argv = [
            "env", "HOME=" + home, f"ANTHROPIC_BASE_URL=http://127.0.0.1:{port}", "ANTHROPIC_API_KEY=" + key,
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1", "DISABLE_AUTOUPDATER=1", night.options.claude, "--bare",
            "--permission-mode", "default",
        ]
        if name != "cc-deploy":
            argv += ["--allowedTools", "Bash"]
        night.start(name, argv, folder)
        night.at(10 + number * 5, lambda name=name, ask=ask: night.hc("send", name, ask))
        # Its output is folded away, so what it did is read from the disk.
        night.expect(name, ask, outcome, folder=folder, **facts)
    return api


def main():
    options = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    options.add_argument("out")
    options.add_argument("--hc", required=True, help="the herdr-core binary")
    options.add_argument("--seed", type=int, default=1)
    options.add_argument("--minutes", type=float, default=8)
    options.add_argument("--scale", type=float, default=60)
    options.add_argument("--claude", help="a Claude Code binary for three real sessions")
    options.add_argument("--traps", action="store_true", help="also what looks like something else")
    options.add_argument("--away", type=float, default=12, help="minutes of the night without a recorder")
    options = options.parse_args()
    night = Night(options)
    api = []
    night.hc("server", "start")
    try:
        # The night begins at 22:00 UTC of a fixed day, so runs compare.
        clock = capture.Clock(1_798_063_200_000, options.scale)
        socket = night.path("r", "herdr-core", "night.sock")
        recorder = capture.Recorder(socket, night.path("terminals"), clock)
        recorder.start()
        began = time.time()
        cast(night)
        if options.traps:
            traps(night)
        if options.claude:
            api = claude(night)
        end = began + options.minutes * 60
        away = options.minutes * 60 * 0.8
        if options.away:
            night.later.append((away, lambda: recorder.leave(night.seconds(options.away))))
        for after, action in sorted(night.later, key=lambda one: one[0]):
            time.sleep(max(0, min(began + after, end) - time.time()))
            if began + after < end:
                action()
        time.sleep(max(0, end - time.time()))
        recorder.over.set()
        recorder.join(5)
        if recorder.gone:
            night.missing.append({"from": recorder.gone[0], "to": recorder.gone[1], "cause": "recorder_down"})
        questions.write(night, clock, clock.now())
    finally:
        night.hc("server", "stop")
        for process in api:
            process.terminate()


if __name__ == "__main__":
    main()
