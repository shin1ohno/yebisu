"""The examiner's own idea of what a secret looks like. A mask on anything else
hides what somebody may search for, whatever rule put it there."""

import re
import unicodedata

_TOKEN = (r"(?:gh[a-z]_|github_pat_|sk-|sk_|rk_|pk_|xox[a-z]+[-.]|xapp-|gl[a-z]+-|npm_|pypi-|hf_|AIza|ya29\.|A[KS]IA"
          r"|dop_v1_|glsa_|SG\.|tskey-|lin_|ntn_|hvs\.|gsk_|xai-|r8_|sbp_|eyJ|AGE-SECRET-KEY-|GOCSPX-|dckr_pat_|whsec_"
          r"|ATATT3|1//0|ops_)")
_LABEL = (r"(?:secret|token|passw(?:or)?d|passphrase|pwd|api[_-]?key|access[_-]?key|credential|private|authorization|bearer"
          r"|cookie|パスワード|トークン|合言葉|暗証番号|秘密鍵|秘密の値|鍵)")
# Each with the secret itself in group 1.
RULES = [re.compile(rule, re.I) for rule in (
    rf"({_TOKEN}[A-Za-z0-9_\-./+=]{{6,}})",
    rf"{_LABEL}[A-Za-z0-9_.\-]{{0,40}}[\"'`]?\s{{0,4}}(?:[:=：＝は]|\s)\s{{0,4}}[\"'`]?(?:bearer\s|basic\s)?([^\s\"'`,;]{{4,}})",
    r"://[^\s/:@]{0,80}:([^\s/@]{3,})@",
    r"-----BEGIN[^-]{0,40}PRIVATE KEY-----([^-]{16,})",
)]
ESCAPE = re.compile(r"\x1b(?:\[[0-?]*[ -/]*[@-~]|[\]P_^X][^\x07\x1b]*(?:\x07|\x1b\\)|[ -/]*[0-~])")
REACH = 2048  # how far around a mask its label and the rest of the value are looked for
PIECE = 4  # a shorter piece of a known secret could be anything
KNOWN = 10_000


def _frame(char):
    return "─" <= char <= "▟"


def flat(text):
    """`(characters, their places)` without escapes, and the rows a program
    broke itself joined: a secret goes on in the next row."""
    out, places, at, fresh = [], [], 0, False
    while at < len(text):
        char = text[at]
        if char == "\x1b" and (escape := ESCAPE.match(text, at)):
            at = escape.end()
            continue
        if char in "\r\n":
            fresh = True
            while out and (out[-1] == " " or _frame(out[-1])):
                out.pop()
                places.pop()
        elif not (fresh and (char == " " or _frame(char))):
            fresh = False
            out.append(char)
            places.append(at)
        at += 1
    return "".join(out), places


def squeezed(text):
    """`(characters, their places)` as `text.squeeze` leaves them."""
    out, places = [], []
    for at, char in enumerate(text):
        for one in unicodedata.normalize("NFKC", char).casefold():
            if not one.isspace() and not _frame(one) and one >= " " and not "\x7f" <= one <= "\x9f":
                out.append(one)
                places.append(at)
    return "".join(out), places


class Secrets:
    """Finds secrets in true text, and knows them again in pieces."""

    def __init__(self):
        self.known = {}

    def spans(self, text):
        """The places of `text` that belong to a secret."""
        found = set()
        lines, first = [], 0
        for line in text.split("\n"):
            lines.append((range(first, first + len(line)), line))
            first += len(line) + 1
        joined, places = flat(text)
        lines.append((places, joined))
        for places, line in lines:
            for rule in RULES:
                for match in rule.finditer(line):
                    value = match[1]
                    if len(value) >= 8 and len(self.known) < KNOWN:
                        self.known[value] = True
                    found.update(places[match.start(1):match.end(1)])
        return found

    def hide(self, text, places):
        """How many of the hidden `places` are no part of a secret."""
        if not places:
            return 0
        allowed = self.spans(text)
        left = sorted(set(places) - allowed)
        # A piece of a value that was seen whole elsewhere is hidden by right.
        bad, begin = 0, 0
        for at in range(1, len(left) + 1):
            if at == len(left) or left[at] != left[at - 1] + 1:
                piece = text[left[begin]:left[at - 1] + 1].strip()
                if len(piece) < PIECE or not any(piece in value for value in self.known):
                    bad += at - begin
                begin = at
        return bad

    def hides(self, data, start, stop):
        """The same for bytes of output: whether a mask on them is right."""
        low, high = max(0, start - REACH), min(len(data), stop + REACH)
        before, inside = bytes(data[low:start]).decode("utf-8", "replace"), bytes(data[start:stop]).decode("utf-8", "replace")
        text = before + inside + bytes(data[stop:high]).decode("utf-8", "replace")
        places = [at for at in range(len(before), len(before) + len(inside)) if not text[at].isspace()]
        return self.hide(text, places) == 0
