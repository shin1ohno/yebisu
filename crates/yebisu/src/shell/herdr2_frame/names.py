"""Name each folder the official app's way, by its git checkout's top, and
say which repository it is of.

FOLDERS is set above this line by yebisu: the folders, NUL-separated and
hex-encoded, so document text never reaches the shell. The output is the
home folder, then each folder and its checkout top (the folder itself
outside git), every field ending in NUL. Before a folder comes a pair with an
empty first field when there is more to say of it: "m" (main checkout) or "l"
(linked worktree) with a digest of the repository, or "?" when git did not
answer. Folders the time or the output has no room for are left out.
"""
import errno
import hashlib
import os
import subprocess
import sys
import time

BUDGET = 2.0
ROOM = 60000
# Too many open files or programs: another try may do.
BUSY = (errno.EAGAIN, errno.EMFILE, errno.ENFILE, errno.ENOMEM)

# The SSH shell's PATH lacks what the login shell adds, so look for git where
# it is usually installed too.
gits = ["git", "/opt/homebrew/bin/git", "/home/linuxbrew/.linuxbrew/bin/git"]
gits += [os.path.expanduser("~/.local/bin/git"), "/usr/local/bin/git"]

out = sys.stdout.buffer
until = time.monotonic() + BUDGET
home = os.fsencode(os.path.realpath(os.path.expanduser("~")))
out.write(home + b"\0")
room = ROOM - len(home)


def ask(folder):
    """The checkout top and the note of a folder. A git that cannot run (128
    means "not a repository") is not tried for the next folder."""
    while gits:
        try:
            git = subprocess.Popen(
                [gits[0], "-C", folder, "rev-parse", "--show-toplevel", "--git-dir", "--git-common-dir"],
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                stderr=subprocess.DEVNULL,
            )
        except OSError as error:
            if error.errno in BUSY:
                return folder, b"?"
            del gits[0]
            continue
        try:
            found, _ = git.communicate(timeout=0.5)
        except subprocess.TimeoutExpired:
            # Not waited for: git on a dead disk does not even die.
            git.kill()
            return folder, b"?"
        lines = found.rstrip(b"\n").split(b"\n")
        if git.returncode == 128:
            return folder, b""
        if git.returncode != 0:
            del gits[0]
            continue
        if not lines[0]:
            return folder, b""
        # A git older than worktrees prints the words it does not know.
        if len(lines) != 3 or lines[2].startswith(b"--"):
            return lines[0], b""
        own, common = (os.path.realpath(os.path.join(folder, path)) for path in lines[1:])
        kind = b"m" if own == common else b"l"
        return lines[0], kind + hashlib.sha256(common).hexdigest()[:32].encode("ascii")
    return folder, b""


for folder in bytes.fromhex(FOLDERS).split(b"\0"):
    if not folder:
        continue
    if time.monotonic() >= until:
        break
    top, note = ask(folder)
    row = (b"\0" + note + b"\0" if note else b"") + folder + b"\0" + top + b"\0"
    room -= len(row)
    if room < 0:
        break
    out.write(row)
    out.flush()
out.flush()
os._exit(0)
