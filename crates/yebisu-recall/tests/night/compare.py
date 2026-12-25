"""Lists where a report and the truth of a generated night disagree.

    night_report NIGHT/terminals --json > report.json
    python3 compare.py NIGHT/truth.json report.json

It prints differences and never a score: these nights were written by the same
hands as the report.
"""
import json
import sys

MINUTE = 60_000


def facts(row, kind):
    return [one["fact"] for one in row["facts"] if one["fact"]["is"] == kind]


def differences(truth, report):
    rows = [row for row in report["rows"] if row["outcome"] != "unwatched"]
    for task in truth["tasks"]:
        name = f"{task['terminal']}: {task['task']}"
        mine = [row for row in rows if row["terminal"] == task["terminal"]]
        exact = [row for row in mine if task["task"] in row["task"]]
        found = (exact or mine)[:1]
        if not found:
            yield f"{name}: no row"
            continue
        row = found[0]
        rows.remove(row)
        text = json.dumps(row["facts"], ensure_ascii=False)
        if row["outcome"] != task["outcome"]:
            yield f"{name}: {task['outcome']}, reported as {row['outcome']}"
        if row.get("commits", 0) != len(task["commits"]):
            yield f"{name}: {len(task['commits'])} commits, reported {row.get('commits', 0)}"
        for commit in task["commits"]:
            # Claude Code shows no commit id; then only the number counts.
            if commit not in text and not task.get("folded"):
                yield f"{name}: commit {commit} is not named"
        for key, field in (("tests_passed", "passed"), ("tests_failed", "failed")):
            if key in task and all(one[field] != task[key] for one in facts(row, "tests")):
                # Claude Code folds a run's output away; then its words count.
                if str(task[key]) not in text:
                    yield f"{name}: {task[key]} tests {field}, not reported"
        for key in ("question", "said", "pull_request"):
            if key in task and task[key] not in text:
                yield f"{name}: {task[key]!r} is not quoted"
        if "code" in task and all(one["code"] != task["code"] for one in facts(row, "exited")):
            yield f"{name}: exit code {task['code']} is not reported"
        if task.get("under") and task["under"] not in [lane["terminal"] for lane in report["lanes"] if lane["uid"] == row.get("under")]:
            yield f"{name}: not grouped under {task['under']}"
        since = task.get("asked_at") if task["outcome"] == "waits" else task.get("until")
        if since and task["outcome"] != "working" and abs(row["until"] - since) > 3 * MINUTE:
            yield f"{name}: {(row['until'] - since) / MINUTE:+.1f} minutes off"
    for row in rows:
        yield f"{row['terminal']}: a row that nothing explains: {row['outcome']} {row['task']}"
    stretches = [one["facts"][0]["fact"] for one in report["rows"] if one["outcome"] == "unwatched"]
    if len(stretches) != len(truth["unwatched"]):
        yield f"{len(truth['unwatched'])} stretches without supervision, reported {len(stretches)}"
    for one, other in zip(sorted(truth["unwatched"], key=lambda one: one["from"]), sorted(stretches, key=lambda one: one["from"])):
        if max(abs(one["from"] - other["from"]), abs(one["to"] - other["to"])) > 5 * MINUTE:
            yield f"supervision: {one}, reported {other}"
    if len(truth["missing"]) != len(report["missing"]):
        yield f"gaps: {truth['missing']}, reported {report['missing']}"
    if report["dropped"]:
        yield f"{report['dropped']} rows had no evidence"


def main():
    truth, report = (json.load(open(path)) for path in sys.argv[1:3])
    found = list(differences(truth, report))
    print("\n".join(found) or "no difference")
    sys.exit(bool(found))


main()
