"""The examiner's own program: whoever can change it can change every verdict."""

import hashlib
from pathlib import Path

HERE = Path(__file__).resolve().parent


def files():
    return [HERE.parent / "__main__.py", *sorted(HERE.glob("*.py"))]


def digest():
    """One number over all of the program's files, stored with every period."""
    whole = hashlib.sha256()
    for path in files():
        data = path.read_bytes()
        whole.update(f"{path.name}\0{len(data)}\0".encode() + data)
    return whole.hexdigest()


def short():
    """The digest as a number, because only numbers and known words are printed."""
    return int(digest()[:12], 16)


def in_a_checkout():
    """Whether this copy is the project's own, where the agents work."""
    project = HERE.parent.parent.parent
    return HERE.parent == project / "scripts" / "recall-seal" and (project / ".git").exists()
