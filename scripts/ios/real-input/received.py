"""Turns the bytes a terminal received into what a person would say was typed: runs of text, keys and pastes.

    b"\xe3\x81\xab\r"   ->  ["に", {"key": "return"}]
    b"\x1b[200~ab\x1b[201~"  ->  [{"paste": "ab"}]

Text next to text is one item. Key names are those of a scenario's `press:` step.
"""
import re

PASTE = re.compile(rb"\x1b\[200~(.*?)\x1b\[201~", re.S)
CSI_U = re.compile(rb"\x1b\[(\d+)(?::\d*)*(?:;(\d*)(?::(\d))?)?(?:;[\d:]*)?u")
CSI = re.compile(rb"\x1b\[(?:(\d+)(?:;(\d+))?)?([A-DFHP-SZ~])")
SS3 = re.compile(rb"\x1bO([A-DFHP-S])")
LETTERS = {"A": "up", "B": "down", "C": "right", "D": "left", "F": "end", "H": "home", "P": "f1", "Q": "f2",
           "R": "f3", "S": "f4", "Z": "shift-tab"}
NUMBERS = {"1": "home", "2": "insert", "3": "forward-delete", "4": "end", "5": "page-up", "6": "page-down",
           "7": "home", "8": "end"}
CONTROL = {0: "control-space", 9: "tab", 13: "return", 27: "escape", 28: "control-\\", 29: "control-]",
           30: "control-^", 31: "control-_", 127: "delete", 8: "control-h", 10: "control-j"}
CODES = {13: "return", 27: "escape", 9: "tab", 127: "delete", 32: "space"}
MODIFIERS = ((4, "control"), (2, "option"), (1, "shift"), (8, "command"))


def modified(name, number):
    """`name` with the modifiers of an xterm parameter (1 is none)."""
    held = int(number or 1) - 1
    return "".join(f"{word}-" for bit, word in MODIFIERS if held & bit) + name


def key(data):
    """The key an escape sequence at the start of `data` stands for, and its length."""
    if found := CSI_U.match(data):
        code = int(found[1])
        name = CODES.get(code) or chr(code)
        state = {b"2": "repeat", b"3": "lift"}.get(found[3])
        entry = {"key": modified(name, found[2])}
        return ({**entry, "state": state} if state else entry), found.end()
    if found := CSI.match(data):
        letter = found[3].decode()
        name = NUMBERS.get((found[1] or b"").decode(), "?") if letter == "~" else LETTERS[letter]
        return {"key": modified(name, found[2])}, found.end()
    if found := SS3.match(data):
        return {"key": LETTERS[found[1].decode()]}, found.end()
    return None, 0


def items(data):
    """The list of what was typed."""
    found, text = [], bytearray()

    def flush():
        if text:
            found.append(text.decode(errors="backslashreplace"))
            text.clear()

    while data:
        if pasted := PASTE.match(data):
            flush()
            found.append({"paste": pasted[1].decode(errors="backslashreplace")})
            data = data[pasted.end():]
            continue
        first = data[0]
        if first >= 32 and first != 127:
            text.append(first)
            data = data[1:]
            continue
        flush()
        if first == 27:
            entry, length = key(data)
            if entry is None and len(data) > 1 and data[1] >= 32 and data[1] != 127:
                # Option as Meta: Escape in front of one character.
                size = 1 + len(first_character(data[1:]))
                entry, length = {"key": "option-" + data[1:size].decode(errors="backslashreplace")}, size
            elif entry is None and data[1:2] in (b"\r", b"\x7f"):
                entry, length = {"key": "option-" + CONTROL[data[1]]}, 2
            if entry:
                found.append(entry)
                data = data[length:]
                continue
        found.append({"key": CONTROL.get(first) or "control-" + chr(first + 96)})
        data = data[1:]
    flush()
    return found


def items_of(payloads):
    """As `items`, for the pieces in which the bytes came. A key is one piece, so Escape and then x is not Option-x;
    only a paste can be longer than a piece."""
    found, held = [], b""
    for payload in payloads:
        held += payload
        if held.rfind(b"\x1b[200~") > held.rfind(b"\x1b[201~"):
            continue
        found += items(held)
        held = b""
    return joined(found + items(held))


def first_character(data):
    size = 1 if data[0] < 0x80 else 2 if data[0] < 0xE0 else 3 if data[0] < 0xF0 else 4
    return data[:size]


def settled(found):
    """What a program that edits a line would show: every Delete takes the character before it."""
    shown_items = []
    for item in found:
        last = shown_items[-1] if shown_items else None
        if item == {"key": "delete"} and isinstance(last, str):
            shown_items[-1] = last[:-1]
            if not shown_items[-1]:
                shown_items.pop()
        else:
            shown_items = joined([*shown_items, item])
    return shown_items


def joined(expected):
    """An expected list in the same form: text next to text is one item, empty text is none."""
    found = []
    for item in expected:
        if isinstance(item, str):
            if item and found and isinstance(found[-1], str):
                found[-1] += item
                continue
            if not item:
                continue
        found.append(item)
    return found


def choices(expected):
    """Every list an expected list allows: {"one-of": ["にほん", "日本"]} stands for either text."""
    found = [[]]
    for item in expected:
        options = item["one-of"] if isinstance(item, dict) and "one-of" in item else [item]
        found = [[*start, option] for start in found for option in options]
    return [joined(option) for option in found]


def allows(expected, found):
    """Whether `found` is one of the lists `expected` allows. {"key": "left", "at-least": 3} stands for that key three
    times or more in a row, as a key that is held gives."""
    return any(_follows(option, found) for option in choices(expected))


def _follows(expected, found):
    at = 0
    for item in expected:
        if isinstance(item, dict) and "at-least" in item:
            start = at
            while at < len(found) and isinstance(found[at], dict) and found[at].get("key") == item["key"]:
                at += 1
            if at - start < item["at-least"]:
                return False
        elif at < len(found) and found[at] == item:
            at += 1
        else:
            return False
    return at == len(found)


def shown(found):
    """One line for a table: に⟨return⟩."""
    words = []
    for item in found:
        if isinstance(item, str):
            words.append(item)
        elif "one-of" in item:
            words.append(" or ".join(item["one-of"]))
        elif "paste" in item:
            words.append(f"⟨paste {item['paste']}⟩")
        else:
            times = f" ×{item['at-least']}+" if "at-least" in item else ""
            words.append(f"⟨{item['key']}{times}{' ' + item['state'] if 'state' in item else ''}⟩")
    return "".join(words) or "nothing"
