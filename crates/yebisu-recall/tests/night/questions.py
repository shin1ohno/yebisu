"""Turns the notes of a generated night into its truth, and the truth into
questions for a reader who sees only the report."""
import glob
import json
import os
import subprocess


def notes(night, name):
    path = night.path("notes", name + ".truth")
    if not os.path.exists(path):
        return []
    with open(path) as lines:
        return [json.loads(line) for line in lines if line.strip()]


def on_disk(task):
    """What a real agent left behind in its project, whatever it says."""
    folder = task.pop("folder")
    log = subprocess.check_output(["git", "-C", folder, "log", "--format=%h"], text=True).split()
    task.update(commits=log[:-1][::-1], folded=True)
    tests = subprocess.run(["cargo", "test", "--offline"], cwd=folder, capture_output=True, check=False)
    if task["outcome"] in ("finished", "failed") and (tests.returncode == 0) != (task["outcome"] == "finished"):
        raise SystemExit(f"{task['terminal']}: expected {task['outcome']}, but its tests end with {tests.returncode}")


def truth(night, clock, end):
    """What was expected of each task, with the moments and the commits that the
    programs noted themselves."""
    moment = lambda at: int(clock.starts_ms + (at - clock.began) * 1000 * clock.scale)
    tasks = []
    for expected in night.expected:
        task = dict(expected, commits=[])
        inside, only = False, sum(e["terminal"] == expected["terminal"] for e in night.expected) == 1
        for note in notes(night, expected["terminal"]):
            if "task" in note:
                inside = only or note["task"] == expected["task"]
                if inside:
                    # Taken up again, it was not over before.
                    task.pop("until", None)
                    task.setdefault("from", moment(note["at"]))
            elif not inside:
                continue
            elif "commit" in note:
                task["commits"].append(note["commit"])
            elif "asked" in note:
                task["asked_at"] = moment(note["at"])
            elif "answered" in note:
                task.pop("asked_at", None)
            elif "over" in note or "killed" in note:
                task.setdefault("until", moment(note["at"]))
        if "folder" in task:
            on_disk(task)
        tasks.append(task)
    unwatched = []
    for one in night.unwatched:
        since = None
        if "helper" in one:
            # From the end of the supervisor's own work to the helper's.
            ends = [note["at"] for name in (one["terminal"], one["helper"]) for note in notes(night, name) if "over" in note]
            if len(ends) == 2:
                unwatched.append(dict(one, **{"from": moment(ends[0]), "to": moment(ends[1])}))
            continue
        for note in notes(night, one["terminal"]):
            if note.get("silent") is True or "asked" in note:
                since = moment(note["at"])
            elif since and (note.get("silent") is False or "answered" in note):
                unwatched.append(dict(one, **{"from": since, "to": moment(note["at"])}))
                since = None
        if since:
            unwatched.append(dict(one, **{"from": since, "to": end}))
    return {"from": clock.starts_ms, "to": end, "tasks": tasks, "unwatched": unwatched, "missing": night.missing}


def clock_time(ms):
    minutes = ms // 60_000
    return f"{minutes // 60 % 24:02}:{minutes % 60:02}"


def ask(found):
    """Questions with one right answer each."""
    tasks = found["tasks"]
    names = lambda outcome: sorted({task["terminal"] for task in tasks if task["outcome"] == outcome})
    yield "Which terminals wait for a decision of yours?", names("waits")
    yield "In which terminals did a task fail?", names("failed")
    yield "Which terminals were stopped before their work was done?", names("stopped")
    yield "In which terminals does work still go on?", names("working")
    yield "Of which terminals was a task finished?", names("finished")
    for task in tasks:
        name = f"{task['terminal']} ({task['task']})"
        if task["outcome"] == "waits":
            yield f"What does {name} want to know or do?", task["question"]
        if task.get("why") == "tests":
            yield f"{name} says that it is ready. Is it, and why?", f"No: {task['tests_failed']} tests fail."
        if task.get("why") == "claim":
            yield f"{name} says that all tests pass. Do they?", "No: its last test run failed."
        if task.get("why") == "limit":
            yield f"Why did {name} not go on?", task["said"]
        if task.get("why") == "exit":
            yield f"With which exit code did {name} end?", task["code"]
        if task["outcome"] == "finished" and task["commits"] and not task.get("folded"):
            yield f"Which commit came out of {name}?", task["commits"][-1]
        if task.get("tests_passed"):
            yield f"How many tests passed in {name}?", task["tests_passed"]
        if task.get("pull_request"):
            yield f"Which pull request came out of {name}?", task["pull_request"]
        if task.get("silent"):
            yield f"{name} says that it works. What is odd about it?", "Its screen has not changed for hours."
    for one in found["unwatched"]:
        yield "When did nobody supervise the helpers, and why?", (
            f"{one['terminal']}, {clock_time(one['from'])} to {clock_time(one['to'])}: "
            + {"asks": "it waited for an answer of yours", "done": "it had finished its own work"}.get(one["why"], "it showed nothing")
        )
    for one in found["missing"]:
        yield "What was not recorded?", f"{clock_time(one['from'])} to {clock_time(one['to'])}, every terminal: the recorder was away"


def write(night, clock, end):
    recorded = [os.path.basename(path) for path in glob.glob(night.path("terminals", "*.events"))]
    found = dict(truth(night, clock, end), terminals=len(recorded))
    pairs = list(ask(found))
    for name, value in (
        ("truth.json", found),
        ("questions.json", [question for question, _ in pairs]),
        ("answers.json", [{"question": question, "answer": answer} for question, answer in pairs]),
    ):
        with open(night.path(name), "w") as out:
            json.dump(value, out, ensure_ascii=False, indent=1)
