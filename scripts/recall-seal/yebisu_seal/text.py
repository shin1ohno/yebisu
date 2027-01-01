"""Text as it stands on a screen: widths, wrapping, comparing, and choosing
the phrases a person might search for."""

import re
import unicodedata

from .hidden import squeezed

SGR = re.compile(rb"\x1b\[[0-9;:]*m")
_STRING = rb"\x1b[\]P_^X][^\x07\x1b]*(?:\x07|\x1b\\)"
QUIET = re.compile(rb"\x1b\[[0-9;:]*m|\x1b\[\?[0-9;]*[hl]|\x1b\[0?K|" + _STRING)
ANY = re.compile(rb"\x1b\[[0-?]*[ -/]*[@-~]|" + _STRING + rb"|\x1b[ -/]*[0-~]")
_CONTROL = re.compile(r"[\x00-\x1f\x7f-\x9f]")
_MASKS = "*＊"


def width(char):
    if char < "\x7f":
        return 1
    if unicodedata.category(char) in ("Mn", "Me", "Cf"):
        return 0
    return 2 if unicodedata.east_asian_width(char) in "WF" else 1


def line_width(line):
    return sum(map(width, line))


def wrap(line, cols):
    """The rows a terminal of `cols` columns gives a line."""
    if len(line) * 2 <= cols:
        return [line]
    rows, row, used = [], [], 0
    for char in line:
        wide = width(char)
        if used + wide > cols:
            rows.append("".join(row))
            row, used = [], 0
        row.append(char)
        used += wide
    rows.append("".join(row))
    return rows


def _frame(char):
    return "─" <= char <= "▟"


# Signs that the search leaves out on both sides, by the contract: a bullet that
# blinks, an arrow before a prompt and a turning asterisk are no words.
_SIGN = re.compile("[•‣⁃■-◿✢-❋⠀-⣿❮❯‹›>|∗⏵⏸⏺\ue000-\uf8ff]")


def squeeze(text):
    """Text without what a line break or a frame puts into it, and without signs."""
    text = _SIGN.sub("", unicodedata.normalize("NFKC", text).casefold())
    return "".join(char for char in text if not char.isspace() and not _frame(char) and not _CONTROL.match(char))


def shows(screen, phrase):
    wanted = squeeze(phrase)
    return bool(wanted) and wanted in squeeze(screen)


def hidden_at(shown, true, phrase):
    """The places in `true` that `shown` hides behind a mask inside `phrase`;
    None when the phrase is not there with a mask on it.

    The text around the phrase must be there too: a row of asterisks somewhere
    on the screen is not a masked phrase.
    """
    whole, places = squeezed(true)
    wanted, have = squeezed(phrase)[0], squeezed(shown)[0]
    at = whole.find(wanted) if wanted else -1
    if at < 0:
        return None
    first = max(0, at - 24)
    around = whole[first:at + len(wanted) + 24]
    inside = range(at - first, at - first + len(wanted))
    for start in range(len(have) - len(around) + 1):
        kept = 0
        for a, b in zip(have[start:start + len(around)], around):
            if a == b:
                kept += 1
            elif a != "*":
                break
        else:
            hidden = [places[first + n] for n in inside if have[start + n] == "*" != around[n]]
            if kept >= 8 and hidden:
                return hidden
    return None


def _solid(rows):
    return "".join("".join(row.split()) for row in rows)


def _without_blank_end(rows):
    while rows and not rows[-1].strip():
        rows.pop()
    return rows


def _shape(rows, cols):
    """Which lines have text and which are blank. A full row belongs to the
    next one: a replay may give both as one line, and how wide some characters
    are is a matter of opinion."""
    lines, full = [], False
    for row in rows:
        text = bool(row.strip())
        if full:
            lines[-1] = lines[-1] or text
        else:
            lines.append(text)
        full = line_width(row) >= cols - 1
    return lines


UNPROVEN = 40  # characters of one screen that may be hidden without our seeing why


def same_screen(shown, true, cols, secrets):
    """Compares a replayed screen with the rows that the core drew:
    `(verdict, characters hidden without a reason, characters)`.

    Every row has to be there, on its place. The verdict is `"equal"`,
    `"masked"`, `"blank"` for an empty replay of a screen with text, or
    `"different"`.
    """
    rows = _without_blank_end([part for line in shown.split("\n") for part in wrap(line.rstrip(), cols)])
    real = _without_blank_end([line.rstrip() for line in true.split("\n")])
    theirs, ours = _solid(rows), _solid(real)
    if not rows or not real:
        return "equal" if rows == real else "blank" if real else "different", 0, len(ours)
    if _shape(rows, cols) != _shape(real, cols):
        return "different", 0, len(ours)
    if theirs == ours:
        return "equal", 0, len(ours)
    if len(theirs) != len(ours) or any(a != b and a not in _MASKS for a, b in zip(theirs, ours)):
        return "different", 0, len(ours)
    places = [at for at, char in enumerate(true) if not char.isspace()]
    unproven = secrets.hide(true, [place for a, b, place in zip(theirs, ours, places) if a != b])
    if unproven > UNPROVEN or unproven * 10 > len(ours):
        return "different", unproven, len(ours)
    return "masked", unproven, len(ours)


# Phrases.

def _is_japanese(char):
    return "぀" <= char <= "ヿ" or "㐀" <= char <= "鿿" or "々" <= char <= "〇"


def _letter(char):
    return char.isalpha()


def language(phrase):
    letters = [char for char in phrase if _letter(char)]
    japanese = sum(map(_is_japanese, letters))
    return "japanese" if japanese >= 4 and japanese * 2 >= len(letters) else "other"


def is_phrase(text):
    """Long and particular enough that somebody would search for it."""
    solid = "".join(text.split())
    letters = [char for char in solid if _letter(char)]
    if len(letters) * 10 < len(solid) * 6 or any(_frame(char) for char in solid):
        return False
    if language(text) == "japanese":
        return len(solid) >= 6 and len(set(letters)) >= 5
    return len(solid) >= 10 and len(set(letters)) >= 6


def _cut(line, at, random):
    """A phrase of `line` that covers the character `at`, or None."""
    if language(line[max(0, at - 12):at + 12]) == "japanese":
        size = random.randint(6, 18)
        start = max(0, at - random.randint(1, size - 1))
        piece = line[start:start + size]
    else:
        start = at
        for _ in range(random.randint(1, 3)):
            start = max(line.rfind(" ", 0, max(0, start - 1)) + 1, 0)
        end = at
        for _ in range(random.randint(1, 3)):
            found = line.find(" ", end + 1)
            end = len(line) if found < 0 else found
        piece = line[start:end][:60]
    piece = piece.strip()
    return piece if is_phrase(piece) and not _CONTROL.search(piece) else None


def _tries(line, places, random, count=4):
    places = list(places)
    for at in random.sample(places, min(count, len(places))):
        phrase = _cut(line, at, random)
        if phrase:
            yield at, phrase


def _continues(upper, lower, cols):
    """Whether `lower` goes on with the sentence of `upper`: a guess on the
    safe side, for rows a program broke itself."""
    last, first = upper.rstrip(), lower.strip()
    if not last or not first or not (_letter(last[-1]) and _letter(first[0])):
        return False
    room = cols - line_width(last)
    depth = len(lower) - len(lower.lstrip())
    above = len(upper) - len(upper.lstrip())
    # The next word would not have fitted, and the block keeps its left edge.
    word = first[:1] if _is_japanese(first[0]) else first.split(" ")[0]
    return 0 <= room <= 12 and (room < line_width(word) + 5) and depth in (above, above + 2)


def phrases_of(lines, cols, redrawn, random):
    """`(kind, phrase)` for the lines of one screen, at most one of each kind
    and language, so that no screen weighs more than another."""
    found = {}

    def keep(kind, phrase):
        found.setdefault((kind, language(phrase)), phrase)

    order = random.sample(range(len(lines)), len(lines))
    for index in order:
        line = lines[index].rstrip()
        if not line.strip():
            continue
        rows = wrap(line, cols)
        if len(rows) > 1:
            edges, at = [], 0
            for row in rows[:-1]:
                at += len(row)
                edges.append(at)
            for edge, phrase in _tries(line, edges, random):
                start = line.find(phrase, max(0, edge - len(phrase)))
                if start < edge < start + len(phrase):
                    keep("wrapped", phrase)
            continue
        if index + 1 < len(lines) and _continues(line, lines[index + 1], cols):
            upper, lower = line.rstrip(), lines[index + 1].strip()
            joint = "" if _is_japanese(upper[-1]) or _is_japanese(lower[0]) else " "
            whole, edge = upper + joint + lower, len(upper)
            for _, phrase in _tries(whole, [edge], random):
                start = whole.find(phrase, max(0, edge - len(phrase)))
                if start < edge < start + len(phrase):
                    keep("broken", phrase)
        letters = [at for at, char in enumerate(line) if _letter(char)]
        for _, phrase in _tries(line, letters, random, 2):
            keep("redrawn" if redrawn else "plain", phrase)
    return [(kind, phrase) for (kind, _), phrase in found.items()]


def plain_line(raw):
    """The text of an output line that only prints: colours aside it has no
    control sequence, so it looked on the screen as it reads here."""
    raw = SGR.sub(b"", raw.rstrip(b"\r"))
    if b"\x1b" in raw or b"\r" in raw or b"\b" in raw or b"\t" in raw:
        return None
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError:
        return None
    return None if _CONTROL.search(text) else text


def visible_line(raw):
    """The characters an output line left on the screen, without blanks; None
    when it moved the cursor, so that nobody can tell from the line alone.

    Modes, titles and erasing to the end of a line leave what was printed.
    """
    text = QUIET.sub(b"", raw).strip(b"\r")
    if b"\x1b" in text or b"\r" in text or b"\b" in text:
        return None
    # A lost stretch can begin or end inside a character.
    return "".join(_CONTROL.sub("", text.decode("utf-8", "ignore")).split())


def unseen_removed(painted):
    """The characters of a drawing in their order, without blanks."""
    return "".join(_CONTROL.sub("", ANY.sub(b"", painted).decode("utf-8", "replace")).split())
