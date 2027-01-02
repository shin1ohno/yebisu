#!/usr/bin/env python3
"""What one run of the workflow does: checks the suite and names the builds, as GitHub job outputs.

    plan.py --request run.json --out DIR [--suite PATH] [--builds "old=2c5fd08 new=HEAD"] [--only PARTS]

The request file says what a push runs; the options, from a manual run, go before it. REAL_INPUT_SUITE_TEXT holds a
whole suite as text, for a file that is not in the repository. The checked suite is copied to DIR/suite.json, so that
every job plays the same one. A build is any commit of this repository, or HEAD for the commit of the run.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(HERE))
import suite as suites  # noqa: E402

NAME = re.compile(r"[a-z][a-z0-9-]{0,19}\Z")
PARTS = re.compile(r"[a-z0-9.,-]*\Z")
REVISION = re.compile(r"[A-Za-z0-9][A-Za-z0-9._/-]{0,199}\Z")


class PlanError(Exception):
    """The run cannot be planned."""


def builds_of(words):
    """`old=2c5fd08 new=HEAD` as a dictionary."""
    found = {}
    for word in words.split():
        name, equals, revision = word.partition("=")
        if not equals or not NAME.match(name) or not REVISION.match(revision) or ".." in revision:
            raise PlanError(f"{word!r} is no build; write name=commit")
        found[name] = revision
    return found


def commit_of(revision):
    """The full commit ID; a branch or tag is looked up at the origin."""
    for command in (["git", "rev-parse", "--verify", "--quiet", f"{revision}^{{commit}}"],
                    ["git", "rev-parse", "--verify", "--quiet", f"refs/remotes/origin/{revision}^{{commit}}"]):
        done = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, check=False)
        if done.returncode == 0:
            return done.stdout.strip()
    raise PlanError(f"no commit {revision!r} in this repository")


def preparation():
    """A new way to prepare or bundle a test build is a new build, also of the same commit."""
    digest = hashlib.sha256((HERE / "test_build.py").read_bytes() + (HERE / "real_input.rs").read_bytes())
    return digest.hexdigest()[:12]


def plan(request, args, text):
    out = args.out / "suite.json"
    args.out.mkdir(parents=True, exist_ok=True)
    if text.strip():
        out.write_text(text, encoding="utf-8")
    else:
        source = (ROOT / (args.suite or request["suite"])).resolve()
        if not source.is_relative_to(ROOT) or not source.is_file():
            raise PlanError(f"no file {args.suite or request['suite']} in this repository")
        out.write_bytes(source.read_bytes())
    suite = suites.load(out)
    named = builds_of(args.builds or " ".join(f"{name}={revision}" for name, revision in request["builds"].items()))
    if not named:
        raise PlanError("no build is named")
    only = args.only or request.get("only", "")
    if not PARTS.match(only):
        raise PlanError(f"{only!r} is no list of scenario names")
    builds = [{"name": name, "commit": commit_of(revision)} for name, revision in named.items()]
    return {"suite": suite["name"], "scenarios": len(suite["scenarios"]), "builds": json.dumps(builds),
            "only": only, "preparation": preparation()}


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--request", type=Path, default=HERE / "run.json")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--suite", default="")
    parser.add_argument("--builds", default="")
    parser.add_argument("--only", default="")
    args = parser.parse_args()
    try:
        found = plan(json.loads(args.request.read_text(encoding="utf-8")), args,
                     os.environ.get("REAL_INPUT_SUITE_TEXT", ""))
    except (PlanError, suites.SuiteError, ValueError, KeyError) as error:
        print(f"::error::{error}" if os.environ.get("GITHUB_ACTIONS") else error, file=sys.stderr)
        return 1
    lines = "".join(f"{key}={value}\n" for key, value in found.items())
    print(lines, end="")
    if target := os.environ.get("GITHUB_OUTPUT"):
        with open(target, "a", encoding="utf-8") as stream:
            stream.write(lines)
    return 0


if __name__ == "__main__":
    sys.exit(main())
