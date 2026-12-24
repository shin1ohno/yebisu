"""Name each folder the official app's way: by its git checkout's top.

FOLDERS is set above this line by yebisu: the folders, NUL-separated and
hex-encoded, so document text never reaches the shell. The output is the
home folder, then each folder and its checkout top (the folder itself
outside git), every field ending in NUL.
"""
import os
import subprocess
import sys

# The SSH shell's PATH lacks what the login shell adds, so look for git where
# it is usually installed too.
gits = ["git", "/opt/homebrew/bin/git", "/home/linuxbrew/.linuxbrew/bin/git"]
gits += [os.path.expanduser("~/.local/bin/git"), "/usr/local/bin/git"]


def checkout_top(folder):
    """The folder's checkout top, or the folder. A git that cannot run (128
    means "not a repository") is not tried for the next folder."""
    while gits:
        try:
            found = subprocess.run(
                [gits[0], "-C", folder, "rev-parse", "--show-toplevel"],
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                stderr=subprocess.DEVNULL,
                timeout=0.5,
                check=False,
            )
        except subprocess.TimeoutExpired:
            return folder
        except (OSError, subprocess.SubprocessError):
            del gits[0]
            continue
        if found.returncode == 0:
            return found.stdout.rstrip(b"\n") or folder
        if found.returncode == 128:
            return folder
        del gits[0]
    return folder


out = sys.stdout.buffer
home = os.fsencode(os.path.realpath(os.path.expanduser("~")))
out.write(home + b"\0")
for folder in bytes.fromhex(FOLDERS).split(b"\0"):
    if not folder:
        continue
    top = checkout_top(folder)
    # The home folder under any name, as through a link (herdr-app #208).
    if top == folder and os.path.realpath(folder) == home:
        top = home
    out.write(folder + b"\0" + top + b"\0")
out.flush()
