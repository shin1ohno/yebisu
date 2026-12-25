"""The rows of a screen, from the drawing that the core gives a new viewer.

`terminal.read` joins wrapped rows, drops blank ones and reaches above the
screen, so it cannot say what stood on which row. The drawing can: it is the
screen from its first row to its last.
"""

import re

from .core import PAINT, PAINT_END

_PART = re.compile(
    r"\x1b\[(?P<given>[0-?]*)[ -/]*(?P<final>[@-~])|\x1b[\]P_^X][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[ -/]*[0-~]"
    r"|(?P<text>[^\x00-\x1f\x7f]+)|(?P<break>\r\n|\n)|[\x00-\x1f\x7f]")


def rows(painted, count):
    """Exactly `count` rows of text, or None when this is no whole drawing."""
    start = painted.find(PAINT)
    end = PAINT_END.search(painted, max(0, start))
    if start not in (0, 1) or not end:
        return None  # a newer core puts one byte before it
    found, row = [""] * count, 0
    for part in _PART.finditer(painted[start + len(PAINT):end.start()].decode("utf-8", "replace")):
        if part["text"]:
            found[row] += part["text"]
        elif part["break"]:
            row = min(row + 1, count - 1)
        elif part["final"] == "C":
            found[row] += " " * int(part["given"] or 1)
        elif part["final"] == "H":
            # To the first row before the text, and to the cursor after it.
            row = min(max(int((part["given"].split(";")[0]) or 1), 1), count) - 1
    return [line.rstrip() for line in found]
