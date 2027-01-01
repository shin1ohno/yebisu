"""A terminal small enough to read, for the fake recorder. It knows what the
generated nights and simple real programs use, and ignores the rest."""

import re

from yebisu_seal.core import PAINT
from yebisu_seal.text import width

_SEQUENCE = re.compile(
    rb"\x1b\[([0-?]*)[ -/]*([@-~])|\x1b[\]P_^X][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[ -/]*[0-~]")


class Emulator:
    def __init__(self, cols, rows):
        self.cols, self.rows = cols, rows
        self.other = None
        self.reset()

    def reset(self):
        self.grid = [[" "] * self.cols for _ in range(self.rows)]
        self.soft = [False] * self.rows  # the row goes on in the next one
        self.x = self.y = 0
        self.rest = b""

    def resize(self, cols, rows):
        self.grid = [(row + [" "] * cols)[:cols] for row in self.grid[-rows:]]
        self.grid += [[" "] * cols for _ in range(rows - len(self.grid))]
        self.soft = [False] * rows
        self.cols, self.rows = cols, rows
        self.x, self.y = min(self.x, cols), min(self.y, rows - 1)

    def feed(self, data):
        data, at = self.rest + data, 0
        self.rest = b""
        while at < len(data):
            if data[at] == 0x1B:
                match = _SEQUENCE.match(data, at)
                if not match:
                    if len(data) - at < 8192:
                        self.rest = data[at:]
                        return
                    at += 1
                    continue
                if match[2]:
                    self.control(match[1].decode(), match[2])
                at = match.end()
                continue
            end = data.find(b"\x1b", at)
            piece = data[at:end if end >= 0 else len(data)]
            if end < 0:
                # A character may be cut in two by the end of the piece.
                for back in range(1, min(4, len(piece)) + 1):
                    if piece[-back] >= 0xC0:
                        if len(piece[-back:]) < (2 if piece[-back] < 0xE0 else 3 if piece[-back] < 0xF0 else 4):
                            self.rest, piece = piece[-back:], piece[:-back]
                        break
                    if piece[-back] < 0x80:
                        break
            for char in piece.decode("utf-8", "replace"):
                self.put(char)
            if end < 0:
                return
            at = end

    def down(self):
        if self.y == self.rows - 1:
            self.grid.pop(0)
            self.soft.pop(0)
            self.grid.append([" "] * self.cols)
            self.soft.append(False)
        else:
            self.y += 1

    def put(self, char):
        if char == "\r":
            self.x = 0
        elif char == "\n":
            self.down()
        elif char == "\b":
            self.x = max(0, self.x - 1)
        elif char == "\t":
            self.x = min(self.cols - 1, (self.x // 8 + 1) * 8)
        elif char >= " ":
            wide = width(char)
            if not wide:
                return
            if self.x + wide > self.cols:
                self.soft[self.y] = True
                self.down()
                self.x = 0
            row = self.grid[self.y]
            row[self.x] = char
            if wide == 2:
                row[self.x + 1] = ""
            self.x += wide

    def control(self, given, final):
        numbers = [int(part) if part.isdigit() else 0 for part in given.lstrip("?!<=>").split(";")]
        first = numbers[0] or 1
        if final in b"Hf" and not given.startswith("?"):
            self.y = min(first, self.rows) - 1
            self.x = min((numbers[1] if len(numbers) > 1 else 1) or 1, self.cols) - 1
        elif final == b"A":
            self.y = max(0, self.y - first)
        elif final == b"B":
            self.y = min(self.rows - 1, self.y + first)
        elif final == b"C":
            self.x = min(self.cols - 1, self.x + first)
        elif final == b"D":
            self.x = max(0, self.x - first)
        elif final == b"G":
            self.x = min(first, self.cols) - 1
        elif final == b"K":
            left, right = {0: (self.x, self.cols), 1: (0, self.x + 1), 2: (0, self.cols)}.get(numbers[0], (0, 0))
            self.blank(self.y, left, right)
        elif final == b"J":
            rows = {0: range(self.y + 1, self.rows), 1: range(self.y), 2: range(self.rows)}.get(numbers[0], ())
            for row in rows:
                self.blank(row, 0, self.cols)
            if numbers[0] < 2:
                self.control(str(numbers[0]), b"K")
        elif final in b"hl" and given in ("?1049", "?47", "?1047"):
            if (final == b"h") == (self.other is None):
                kept = (self.grid, self.soft, self.x, self.y)
                if final == b"h":
                    self.other = kept
                    self.grid = [[" "] * self.cols for _ in range(self.rows)]
                    self.soft = [False] * self.rows
                else:
                    (self.grid, self.soft, self.x, self.y), self.other = self.other, None

    def blank(self, row, left, right):
        self.grid[row][left:right] = [" "] * (right - left)
        self.soft[row] = False

    def drawing(self):
        """Bytes that draw this terminal from nothing, as the core frames them."""
        def draw(grid, soft):
            out = "\x1b[H\x1b[2J"
            for index, (row, on) in enumerate(zip(grid, soft)):
                text = "".join(row)
                out += text if on else text.rstrip() + ("\r\n" if index < self.rows - 1 else "")
            return out

        def place(x, y):
            return f"\x1b[{y + 1};{min(x, self.cols - 1) + 1}H"

        whole = draw(self.grid, self.soft) + place(self.x, self.y)
        if self.other is not None:
            grid, soft, x, y = self.other
            whole = draw(grid, soft) + place(x, y) + "\x1b[?1049h" + whole
        return PAINT + whole.encode() + b"\x1b[?9001l"

    def lines(self):
        """The rows, soft wraps joined, as `terminal.read lines: 0` gives them."""
        lines, line = [], ""
        for row, soft in zip(self.grid, self.soft):
            line += "".join(row)
            if not soft:
                lines.append(line.rstrip())
                line = ""
        return lines + ([line.rstrip()] if line else [])

    def text(self):
        return "\n".join(self.lines()).rstrip("\n")

    def screen(self):
        return "\n".join("".join(row).rstrip() for row in self.grid)
