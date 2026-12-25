"""Make a git worktree and give it the ignored files it needs to run.

REQUEST is set above this line by yebisu: the space's folder, the branch and
the new folder's name, NUL-separated and hex-encoded, so no text from the
document or the person reaches the shell. The checkout goes where the
official app puts it: <directory>/<repository>/<name>, the directory being
`worktrees.directory` of its settings.json, else ~/.herdr/worktrees.

With these three alone nothing is made: the output is `plan`, the main
checkout, the folder it would make and `known` or `new` for the branch. The
sheet shows that, and its button sends the same three with that answer: the
worktree is made only while the answer is still the same.

Files that git ignores and that .worktreeinclude of the main checkout names
(gitignore syntax) are copied after `git worktree add`. A file the new
checkout already has is kept, and a copy that fails leaves the worktree in
place. The output is `ok`, the checkout and each file not copied, or
`error` and the reason, every field ending in NUL.
"""
import json
import os
import shutil
import subprocess
import sys

folder, branch, name, *shown = bytes.fromhex(REQUEST).split(b"\0")


def say(*fields):
    sys.stdout.buffer.write(b"".join(field + b"\0" for field in fields))
    sys.stdout.flush()
    sys.exit(0)


def git(at, *words, data=None):
    done = subprocess.run(
        ["git", "-C", at, *words],
        input=data if data is not None else b"",
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    return done.returncode, done.stdout, done.stderr.strip()


def directory():
    """Where the official app's settings put worktrees."""
    config = os.environb.get(b"HERDR_APP_HOME") or b"~/.config/herdr-app"
    chosen = None
    try:
        file = os.path.join(os.path.expanduser(config), b"settings.json")
        with open(file, encoding="utf-8") as text:
            chosen = json.load(text)["worktrees"]["directory"]
    except (OSError, ValueError, LookupError, TypeError):
        pass
    if isinstance(chosen, str) and chosen.strip():
        path = os.path.expanduser(os.fsencode(chosen.strip()))
        if os.path.isabs(path):
            return path
    return os.path.join(os.path.expanduser(b"~"), b".herdr", b"worktrees")


def included(main):
    """The ignored files of `main` that its .worktreeinclude names."""
    rules = os.path.join(main, b".worktreeinclude")
    if not os.path.isfile(rules):
        return []
    code, named, _ = git(
        main, "ls-files", "-z", "--others", "--ignored", b"--exclude-from=" + rules
    )
    if code != 0 or not named:
        return []
    # The rules above list files git would show too: only ignored ones go.
    _, ignored, _ = git(main, "check-ignore", "-z", "--stdin", data=named)
    return [path for path in ignored.split(b"\0") if path]


try:
    code, listed, why = git(folder, "worktree", "list", "--porcelain")
    if code != 0:
        say(b"error", why or b"This space's folder is no git repository")
    main = listed.split(b"\n", 1)[0].removeprefix(b"worktree ")
    if git(main, "check-ref-format", "--branch", branch)[0] != 0:
        say(b"error", b"That is no name for a branch")
    path = os.path.join(directory(), os.path.basename(main), name)
    known = git(main, "show-ref", "--verify", "--quiet", b"refs/heads/" + branch)[0] == 0
    plan = [main, path, b"known" if known else b"new"]
    if not shown:
        say(b"plan", *plan)
    if shown != plan:
        say(b"error", b"The repository changed; check again")
    os.makedirs(os.path.dirname(path), exist_ok=True)
    words = [path, branch] if known else ["-b", branch, path]
    code, _, why = git(main, "worktree", "add", *words)
    if code != 0:
        say(b"error", why or b"git could not make the worktree")
except OSError as error:
    say(b"error", str(error).encode())

failed = []
# The branch may hold a link where the main checkout has a folder: a copy
# through it would land outside the new checkout.
inside = os.path.join(os.path.realpath(path), b"")
for file in included(main):
    source, target = os.path.join(main, file), os.path.join(path, file)
    if os.path.lexists(target):
        continue
    parent = os.path.join(os.path.realpath(os.path.dirname(target)), b"")
    if not parent.startswith(inside):
        failed.append(file)
        continue
    try:
        os.makedirs(os.path.dirname(target), exist_ok=True)
        shutil.copy2(source, target, follow_symlinks=False)
    except OSError:
        failed.append(file)
say(b"ok", path, *failed)
