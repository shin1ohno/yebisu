"""Give every template repository a short git history and a local bare remote.

Usage: make_repos.py REPOS_DIR OUT_DIR
"""

import os
import shutil
import subprocess
import sys

source, out = sys.argv[1], sys.argv[2]
ENV = {
    "PATH": os.environ["PATH"],
    "HOME": "/nonexistent",
    "GIT_CONFIG_NOSYSTEM": "1",
    "GIT_AUTHOR_NAME": "dev",
    "GIT_AUTHOR_EMAIL": "dev@example.com",
    "GIT_COMMITTER_NAME": "dev",
    "GIT_COMMITTER_EMAIL": "dev@example.com",
}


def git(path, *args, day=1):
    stamp = f"2026-12-{day:02d}T10:00:00+0900"
    subprocess.run(
        ["git", "-C", path, *args],
        check=True,
        capture_output=True,
        env={**ENV, "GIT_AUTHOR_DATE": stamp, "GIT_COMMITTER_DATE": stamp},
    )


# Files the repositories themselves ignore, so they are made here.
IGNORED = {
    "churn-notebooks": {
        "data/raw/2026-10.parquet": "sample\n",
        "data/raw/2026-11.parquet": "sample\n",
        "data/usage_2026.parquet": "x\n",
    }
}

shutil.rmtree(out, ignore_errors=True)
for name in sorted(os.listdir(source)):
    work = f"{out}/{name}"
    shutil.copytree(f"{source}/{name}", work)
    for path, body in IGNORED.get(name, {}).items():
        os.makedirs(os.path.dirname(f"{work}/{path}"), exist_ok=True)
        with open(f"{work}/{path}", "w") as f:
            f.write(body)
    git(work, "init", "-q", "-b", "main")
    files = sorted(os.listdir(work))
    git(work, "add", "README.md")
    git(work, "commit", "-qm", "Start", day=1)
    git(work, "add", "-A")
    git(work, "commit", "-qm", "Import current code", day=3)
    for branch in ("release/1.8", "feature/refund-limit"):
        git(work, "branch", branch)
    subprocess.run(["git", "clone", "-q", "--bare", work, work + ".git"], check=True, env=ENV)
    git(work, "remote", "add", "origin", "/home/dev/work/.remote.git")
    git(work + ".git", "remote", "remove", "origin")
    git(work, "config", "branch.main.remote", "origin")
    git(work, "config", "branch.main.merge", "refs/heads/main")
    print(name, len(files))
