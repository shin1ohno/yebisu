"""Herdr 1 as its remote bridge speaks it: length-prefixed bincode (the standard configuration), generation 1.

Only what the app sends and what a host has to send is here. Variants and fields go by position, in the order of
herdr-gpui's crates/sheprd-protocol/src/wire.rs.
"""
import json
import struct
import unicodedata

MAX_MESSAGE = 64 << 20
CLIENT = ("TerminalHello", "Input", "ClipboardImage", "Resize", "Detach", "AttachTerminal", "AttachScroll",
          "ObserveTerminal", "ControlTerminal", "GraphicsTransmissionResult", "GraphicsTransmissionStarted",
          "ClientShellHello", "ClientShellResize", "PaneInput", "PopupInput", "Request", "AttachMouse", "HostTheme",
          "Focus", "MouseCapture", "Control")
PANE_SURFACE, RESPONSE, CONTROL = 13, 18, 20
KEYS = ("delete", "return", "left", "right", "up", "down", "home", "end", "page-up", "page-down", "tab", "shift-tab",
        "forward-delete", "insert", "escape", "char", "f", "null")
KINDS = ("press", "repeat", "lift")
SHIFT, CONTROL_KEY, ALT = 1, 2, 4


class WireError(Exception):
    """The other side sent something this does not read."""


class Reader:
    def __init__(self, data):
        self.data, self.at = data, 0

    def take(self, size):
        part = self.data[self.at:self.at + size]
        if len(part) != size:
            raise WireError("a message ends too early")
        self.at += size
        return part

    def number(self):
        first = self.take(1)[0]
        if first < 251:
            return first
        if first > 253:
            raise WireError(f"no number starts with {first}")
        return int.from_bytes(self.take(2 << (first - 251)), "little")

    def flag(self):
        return self.take(1)[0] != 0

    def byte(self):
        return self.take(1)[0]

    def text(self):
        return self.take(self.number()).decode()

    def character(self):
        first = self.take(1)
        size = 1 if first[0] < 0x80 else 2 if first[0] < 0xE0 else 3 if first[0] < 0xF0 else 4
        return (first + self.take(size - 1)).decode()

    def maybe(self, read):
        return read() if self.flag() else None


def pane_event(reader):
    """One piece of input, as the bytes a program would read from its PTY, or None for what is not typing."""
    kind = reader.number()
    if kind == 0:
        return key_bytes(*key_event(reader))
    if kind == 1:
        return reader.text().encode()
    if kind == 2:
        skip_mouse(reader)
        return None
    if kind == 3:
        return b"\x1b[200~" + reader.text().encode() + b"\x1b[201~"
    raise WireError(f"no input event {kind}")


def key_event(reader):
    name = KEYS[reader.number()]
    character = reader.character() if name == "char" else f"f{reader.byte()}" if name == "f" else name
    modifiers, state = reader.byte(), KINDS[reader.number()]
    count = reader.number()
    reader.maybe(reader.number)
    generated = reader.maybe(reader.text)
    reader.flag()
    reader.maybe(reader.number)
    reader.maybe(lambda: (reader.flag(), [reader.number() for _ in range(5)]))
    return name, character, modifiers, state, count, generated


def key_bytes(name, character, modifiers, state, count, generated):
    """What Herdr writes to the PTY of a program that asked for no keyboard protocol: a release is nothing."""
    if state == "lift":
        return None
    if name == "char":
        if modifiers & CONTROL_KEY:
            code = ord(character.upper()[0])
            one = bytes([code & 0x1F]) if 64 <= code < 96 else b"\0" if character == " " else character.encode()
        else:
            one = (generated or character).encode()
        one = b"\x1b" + one if modifiers & ALT else one
    else:
        plain = {"delete": b"\x7f", "return": b"\r", "tab": b"\t", "escape": b"\x1b", "shift-tab": b"\x1b[Z",
                 "null": b"\0"}
        letters = {"up": "A", "down": "B", "right": "C", "left": "D", "end": "F", "home": "H"}
        codes = (11, 12, 13, 14, 15, 17, 18, 19, 20, 21, 23, 24)
        numbers = {"insert": 2, "forward-delete": 3, "page-up": 5, "page-down": 6,
                   **{f"f{key}": code for key, code in enumerate(codes, 1)}}
        # xterm counts Shift 1, Alt 2, Control 4.
        xterm = (modifiers & SHIFT) + (2 if modifiers & ALT else 0) + (4 if modifiers & CONTROL_KEY else 0)
        held = f";{1 + xterm}" if xterm else ""
        if name in plain:
            one = (b"\x1b" if modifiers & ALT else b"") + plain[name]
        elif name in letters:
            one = f"\x1b[{'1' + held if held else ''}{letters[name]}".encode()
        else:
            one = f"\x1b[{numbers.get(character, 0)}{held}~".encode()
    return one * max(1, count)


def skip_mouse(reader):
    if reader.number() < 3:
        reader.number()
    sizes = 2 if reader.number() == 0 else 4
    for _ in range(sizes):
        reader.number()
    reader.maybe(lambda: [reader.number() for _ in range(4)])
    reader.byte()
    reader.number()


def client_message(data):
    """(name, content) of one message of the app. What no host needs has no content."""
    reader = Reader(data)
    index = reader.number()
    if index >= len(CLIENT):
        raise WireError(f"no client message {index}")
    name = CLIENT[index]
    if name == "ClientShellResize":
        reader.number(), reader.number()
        return name, (reader.number(), reader.number())
    if name in ("PaneInput", "PopupInput"):
        target = reader.text()
        return name, (target, [pane_event(reader) for _ in range(reader.number())])
    if name == "Request":
        return name, (reader.text(), json.loads(reader.text()))
    if name == "Control":
        return name, (reader.text(), reader.text())
    return name, None


# The host's side


def number(value):
    if value < 251:
        return bytes([value])
    if value < 1 << 16:
        return b"\xfb" + struct.pack("<H", value)
    if value < 1 << 32:
        return b"\xfc" + struct.pack("<I", value)
    return b"\xfd" + struct.pack("<Q", value)


def text(value):
    data = value.encode()
    return number(len(data)) + data


def message(body):
    return struct.pack("<I", len(body)) + body


def control(kind, data):
    return message(number(CONTROL) + text(kind) + text(json.dumps(data, ensure_ascii=False)))


def response(boot, request, result):
    data = json.dumps({"id": request, "result": result}, ensure_ascii=False).encode()
    return message(number(RESPONSE) + text(boot) + text(request) + b"\x01" + number(len(data)) + data)


def cell(symbol):
    # fg and bg 0 are the terminal's own colours; then modifier, skip and hyperlink.
    return text(symbol) + b"\0\0\0\0\0"


BLANK = cell(" ")


def width_of(letter):
    if unicodedata.combining(letter):
        return 0
    return 2 if unicodedata.east_asian_width(letter) in "WF" else 1


def frame_data(lines, columns, rows):
    """A whole picture of `lines`, the cursor behind the last one."""
    cells, x, y = [], 0, 0
    shown = lines[-rows:]
    for y, line in enumerate(shown):
        x = 0
        for letter in line:
            width = width_of(letter)
            if width == 0 or x + width >= columns:
                continue
            cells.append(cell(letter))
            cells += [BLANK] * (width - 1)
            x += width
        cells.append(BLANK * (columns - x))
    cells.append(BLANK * (columns * (rows - len(shown))))
    cursor = b"\x01" + number(min(x, columns - 1)) + number(y) + b"\x01\x02"
    return number(columns * rows) + b"".join(cells) + number(columns) + number(rows) + cursor + b"\0\0"


def pane_entry(pane, revision, columns, rows):
    area = number(0) + number(0) + number(columns) + number(rows)
    scroll = b"\x01" + number(0) + number(0) + number(rows)
    return (text(pane) + number(revision) + area + area + b"\0" + scroll + b"\x01\0\0\0" + number(columns * 9)
            + number(rows * 20))


def pane_surface(boot, projection, serial, pane, lines, size, popup=None):
    """A whole surface with one pane, and the program's popup over it: (terminal, title, lines)."""
    columns, rows = size
    body = text(boot) + number(projection) + number(serial) + frame_data(lines, columns, rows)
    body += number(1) + pane_entry(pane, serial, columns, rows) + b"\0"
    if popup:
        terminal, title, inside = popup
        wide, high = max(20, columns // 2), max(5, rows // 2)
        body += (b"\x01" + text(terminal) + text(title) + b"\0\0" + frame_data(inside, wide, high) + b"\0\0"
                 + number(wide * 9) + number(high * 20))
    else:
        body += b"\0"
    return message(number(PANE_SURFACE) + body + b"\0\0\0")
