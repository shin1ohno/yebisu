"""List the folders in a folder, for New space.

REQUEST is set above this line by yebisu: the folder asked for, hex-encoded,
empty for the home folder. The output is `ok`, the folder's whole path, the
home folder and each folder in it by name, or `error` and the reason, every
field ending in NUL. Hidden folders are left out; a typed path reaches them.
"""
import os
import sys

MOST = 500
MOST_BYTES = 48 * 1024


def say(*fields):
    sys.stdout.buffer.write(b"".join(field + b"\0" for field in fields))
    sys.stdout.flush()
    sys.exit(0)


def folder(entry):
    try:
        return entry.is_dir()
    except OSError:
        return False


asked = bytes.fromhex(REQUEST) or b"~"
home = os.path.expanduser(b"~")
path = os.path.normpath(os.path.join(home, os.path.expanduser(asked)))
try:
    with os.scandir(path) as entries:
        names = [e.name for e in entries if not e.name.startswith(b".") and folder(e)]
except OSError as error:
    say(b"error", (error.strerror or str(error)).encode())
names.sort(key=lambda name: (name.lower(), name))
size = 0
kept = []
for name in names[:MOST]:
    size += len(name) + 1
    if size > MOST_BYTES:
        break
    kept.append(name)
say(b"ok", path, home, *kept)
