"""The choices of a card, and the hook decision each one stands for."""

import collections
import json
import os
import re
import unicodedata
from urllib.parse import quote, urlsplit

TEXT_LIMIT = 64 * 1024
STOP = "The owner said no. Stop here and wait for them."
DECLINE = "The owner said no to this. Carry on without it."
TELL = "The owner said no to this and wrote:\n"
PLACES = {"localSettings": "this project's own settings on this host (.claude/settings.local.json)",
          "projectSettings": "this project's shared settings (.claude/settings.json)",
          "userSettings": "your settings for every project (~/.claude/settings.json)",
          "session": "this session only"}


HINT = "(shift+tab)"  # Some versions draw a shorter `No` over it and leave its end standing.


class Refused(Exception):
    """An answer that does not fit the question it names."""


def squeeze(text):
    return re.sub(r"[\s│▏▎⎿]+", "", text)


def visible(text):
    """Without spaces and without characters that Claude Code draws in ways of its own: as nothing, � or <U+200B>."""
    text = re.sub(r"<U\+[0-9A-F]{4,6}>|\ufffd", "", text)
    return squeeze("".join(c for c in text if unicodedata.category(c) not in ("Cf", "Cc", "Cn", "Co") or c == "\n"))


def columns(line):
    """[(character, its column)]: a wide one takes two, a combining one none."""
    found, at = [], 0
    for char in line:
        found.append((char, at))
        at += 0 if unicodedata.combining(char) else 2 if unicodedata.east_asian_width(char) in "WF" else 1
    return found


def first_pane(lines):
    """The lines up to a frame that runs down the whole screen. From 160 columns on a second pane stands beside the dialog."""
    drawn = [columns(line) for line in lines]
    last = [cells for cells in drawn[-20:] if cells]
    bars = collections.Counter(at for cells in last for char, at in cells if char == "│" and at >= 40)
    edges = [at for at, count in bars.items() if count >= len(last) * 0.9]
    if not edges:
        return lines
    return ["".join(char for char, at in cells if at < min(edges)) for cells in drawn]


def dialog(screen, tool, data, cwd="/", change=None):
    """The dialog on screen when it is the one for this call, else None:
    (its text, [(number or None, label)]). `change`: the card's entry for the file that the call edits."""
    lines = [re.sub(r"\s*│\s*$", "", re.sub(r"^(\s*)│", r"\1 ", line)) for line in first_pane(screen.rstrip().split("\n"))]
    joined = [f"{line} {after.strip()}" for line, after in zip(lines, lines[1:] + [""])]  # The words may wrap in between.
    starts = [n for n, text in enumerate(joined) for found in [re.search(r"(^|\s)(Do you want|Would you like) ", text)]
              if found and found.start(2) < len(lines[n])]
    if not starts:
        return None
    start = starts[-1]
    ends = [n for n in range(start, len(lines)) if re.search(r"\besc to (cancel|reject|exit)|enter to confirm|ctrl\+g to edit", lines[n], re.I)]
    end = ends[-1] if ends else len(lines)
    rules = [n for n in range(start) if re.match(r"\s*[─▔━]{20,}", lines[n])]
    if rules and tool != "ExitPlanMode":  # As wide as the dialog. A second pane beside it may have no frame.
        width = len(re.match(r"\s*[─▔━]+", lines[rules[-1]]).group())
        lines[rules[-1]:] = ["".join(char for char, at in columns(line) if at < width).rstrip() for line in lines[rules[-1]:]]
    if sum(1 for line in lines[end + 1:] if line.strip()) > 1:
        return None  # A dialog is the last thing on the screen. This one is a remainder above what came later.
    ask = next((n for n in range(start, min(start + 6, end)) if lines[n].rstrip().endswith("?")), None)
    if ask is None:
        return None
    top = rules[-1] + 1 if rules and tool != "ExitPlanMode" else 0
    if tool != "ExitPlanMode" and not shows(lines[top:ask + 1], tool, data, bool(rules), cwd, change):
        return None
    found = options(lines[ask + 1:end], strict=not ends)
    labels = [(n, re.sub(r"\s*(\((shift\+tab|esc|tab)\)|shift\+tab to .*)\s*$", "", label).strip())
              for n, label in found]
    hinted = any(label.rstrip().endswith(HINT) for _, label in found)
    labels = [(n, "No" if hinted and label[:2] == "No" and label[2:] and HINT.endswith(label[2:]) else label) for n, label in labels]
    noes = [label for _, label in labels if label.startswith(("No", "Type here"))]
    if len(labels) < 2 or tool != "ExitPlanMode" and (not noes or any(re.match(r"No(?!,|$)", label) for label in noes)):
        return None  # Still being drawn: every permission dialog has a No, and none has one that runs into other text.
    text = "" if tool == "ExitPlanMode" else "\n".join(line.rstrip() for line in lines[top:end + 1])
    return text.strip("\n"), labels


def unfinished(screen, labels):
    """Whether the dialog may still change: a label reaches the edge of the screen, as it does without its end right
    after the terminal became narrower, or a change is not drawn yet."""
    if re.search(r"(?m)^\s*…\s*$", screen):
        return True
    width = max((len(line.strip()) for line in screen.split("\n") if re.match(r"\s*[─▔━╌]{20,}\s*$", line)), default=0)
    ends = [columns(line.rstrip() + " ")[-1][1] for line in screen.split("\n") if re.match(r"\s*(?:[❯›>]\s*)?\d+\.\s", line)]
    return bool(labels) and any(end >= width > 0 for end in ends)


def options(lines, strict=False):
    """[(number or None, label)] of a list, with the wrapped lines of a label joined.
    strict: empty unless every line belongs to a numbered list, for dialogs without a line of keys below them."""
    labels, column, numbered = [], None, False
    for line in lines:
        item = re.match(r"(\s*(?:[❯›>]\s*)?(\d+)\.\s*)(\S.*)$", line)
        bare = re.match(r"(\s*(?:[❯›>]\s+)?)(\S.*)$", line)
        if item:
            column, numbered = len(item.group(1)), True
            labels.append((int(item.group(2)), item.group(3)))
        elif not bare or re.match(r"\s*↑ \d+ more", line):
            continue
        elif not strict and (column is None or (not numbered and len(bare.group(1)) == column)):
            column = len(bare.group(1))
            labels.append((None, bare.group(2)))
        elif strict and (not numbered or len(bare.group(1)) < column):
            return []
        elif len(bare.group(1)) >= column:
            labels[-1] = (labels[-1][0], labels[-1][1] + " " + bare.group(2))
    return labels


def shows(lines, tool, data, whole=True, cwd="/", change=None):
    """Whether these lines of a dialog are about this very call. Claude Code asks about parallel calls one after
    the other but runs their hooks together, so the dialog on screen may be that of a call that looks alike.
    whole: False when the dialog's top is off the screen, and only the end of a command can be seen."""
    seen, ends = "", {0}  # Where lines end, which is where the next ones begin.
    for line in lines:
        seen += visible(line)
        ends.add(len(seen))

    def there(text, closed=False):
        """closed: it must fill its line but for a name before it, quotes and brackets."""
        text, at = visible(text), -1
        while text:
            at = seen.find(text, at + 1)
            if at < 0:
                return False
            end = at + len(text)
            if not closed or (at in ends or seen[at - 1] in "\"'([:") and (end in ends or seen[end] in "\"')],"):
                return True
        return True

    path = data.get("file_path") or data.get("notebook_path")
    if tool in ("Bash", "PowerShell"):
        text = visible(str(data.get("command", "")))
        if there(text, closed=True):
            return bool(text)
        # Of a dialog that is higher than the screen, everything up to the command's end must be the command.
        return not whole and any(len(seen[:end]) >= 12 and text.endswith(seen[:end]) for end in ends)
    if data.get("url"):
        return any(there(form, closed=True) for form in addresses(str(data["url"])))
    home = os.path.expanduser("~")
    if path and tool in ("Write", "Edit", "MultiEdit", "NotebookEdit"):
        # Edits of one file, or of files with one name, follow each other, and the dialog before may still be up.
        path = str(path)
        named = {visible(form) for form in (path, os.path.relpath(path, cwd), path.replace(home, "~", 1))} & {visible(line) for line in lines}
        new = (change or {}).get("change") == "add"
        drawn = drawn_lines(lines, signs=not new)
        ours = {mark: visible("".join(text for hunk in (change or {}).get("hunks", []) for one, text in hunk["lines"] if one == mark))
                for mark in "+-"}
        if tool == "Write" and not any(mark for mark, _ in drawn):  # A new file is drawn without signs.
            new, drawn = True, drawn_lines(lines, signs=False)
        known = [text in ours[mark or "+"] for mark, text in drawn if mark or new]
        # A long change moves the path off the screen. Then the change itself must show whose dialog it is.
        return there(os.path.basename(path)) and all(known if change else []) and bool(named or (known and change))
    if path:
        return there(str(path), closed=True) or there(str(path).replace(home, "~", 1), closed=True)
    texts = [value for value in data.values() if isinstance(value, str) and value.strip()]
    return all(there(text) or there(json.dumps(text, ensure_ascii=False)[1:-1]) for text in texts) and bool(texts or there(tool.split("__")[-1]))


def addresses(url):
    """The address as it was asked for, and as Claude Code draws it once it has parsed it."""
    forms = [url, quote(url, safe="%:/?#[]@!$&'()*+,;=-._~|^`{}\\")]
    try:
        host = urlsplit(url).hostname or ""
        forms.append(forms[1].replace(quote(host), host.encode("idna").decode(), 1))
    except (UnicodeError, ValueError):
        pass
    return forms


def drawn_lines(lines, signs=True):
    """[(sign, text)] of the numbered lines of a change that a dialog shows. sign: +, - or nothing.
    It stands right after the number and a space; one further on belongs to the text."""
    found = [re.match(r"\s*\d+ ([+-])?(.*)$" if signs else r"\s*\d+ ()(.*)$", line) for line in lines]
    return [(one.group(1) or "", visible(one.group(2))) for one in found if one and visible(one.group(2))]


# What a label may say beside the names of its rules. Any other word makes it one only the terminal offers.
WORDS = set("""yes and dont ask again for command commands in this project session during allow reading from access to
always autoapprove file edits common""".split())


def names_of(update, tool):
    """For each part of a suggested permission, the ways a label may name it. None: never offered."""
    def folder(path):
        return [path, path.replace(os.path.expanduser("~"), "~", 1), os.path.basename(path) + "/"]

    if update.get("type") == "addDirectories":
        return [folder(str(path)) for path in update.get("directories") or []]
    if update.get("type") == "setMode" and update.get("mode") == "acceptEdits":
        return [["switch to accept edits", "auto-accept edits", "allow all edits"]]
    if update.get("type") != "addRules" or update.get("behavior") != "allow":
        return None
    parts = []
    for rule in update.get("rules") or []:
        name, content = str(rule.get("toolName", "")), rule.get("ruleContent")
        if not content:
            if name != tool or not name.startswith("mcp__"):
                return None
            parts.append(["this tool", name, " - ".join(name.split("__")[1:])])
        elif name in ("Read", "Edit") and content.startswith("//"):
            parts.append(folder(re.sub(r"/\*\*$", "", content[1:])))
        else:
            parts.append([content, re.sub(r"^domain:", "", content), re.sub(r":\*$", "", content)])
    return parts


def lasting(label, tool, suggestions, cwd):
    """The updates a label like "Yes, and don't ask again for ..." stands for, or None when that is not certain.
    Only what Claude Code itself suggested, only what the label names, and nothing the label says may be left over."""
    text = " ".join(label.replace("’", "'").split())
    if not text.startswith("Yes, "):
        return None
    rest, updates = text, []
    for update in suggestions:
        found = []
        for ways in names_of(update, tool) or []:
            patterns = [r"\s*".join(map(re.escape, squeeze(way))) for way in ways if squeeze(way)]
            found.append(next((p for p in patterns if re.search(r"(?<![\w/.])" + p + r"(?!\w)", rest)), None))
        if found and all(found):
            updates.append(update)
            for pattern in found:
                rest = re.sub(r"(?<![\w/.])" + pattern + r"(?!\w)", " ", rest)
    for place in (cwd, cwd.replace(os.path.expanduser("~"), "~", 1)):
        rest = re.sub(r"\s*".join(map(re.escape, squeeze(place))) + r"(?![\w/])", " ", rest) if place else rest
    left = [word for word in re.findall(r"[^\s,;:()·.]+", rest.replace("'", "").replace("-", "")) if word.lower() not in WORDS]
    return updates if updates and not left else None


def grants_of(updates):
    """Each lasting permission word for word, with the settings it goes to."""
    found = []
    for update in updates:
        place = PLACES.get(update.get("destination"), str(update.get("destination")))
        if update.get("type") == "setMode":
            what = ["Mode: accept edits. File edits and common file commands such as rm run without asking"]
        elif update.get("type") == "addDirectories":
            what = [f"Folder: {path}" for path in update["directories"]]
        else:
            what = [f"{r['toolName']}({r['ruleContent']})" if r.get("ruleContent") else str(r["toolName"]) for r in update["rules"]]
        found += [f"{one} — in {place}" for one in what]
    return found


class Choices:
    """What a card offers, in order, and the output each choice makes."""

    def __init__(self, asked, data, labels, suggestions, cwd, helper=False, lasts=False):
        """`helper`: a subagent asks. `lasts`: this version may be sent a lasting permission or mode."""
        self.asked, self.data, self.outputs, self.lasts = asked, data, {}, lasts
        self.shown, self.terminal_only = [], []
        self.labels = [(n, " ".join(label.replace("’", "'").split()), label) for n, label in labels or []]
        runs = not asked["truncated"]
        if asked["kind"] == "question":
            if runs:
                self.offer("answer", "Send these answers", "goes_on", "primary", {"behavior": "allow"})
        elif asked["kind"] == "plan":
            self.plan(runs and bool(data.get("planFilePath")))
        else:
            self.permission(runs, suggestions, cwd)
        if helper:
            self.offer("decline", "No, carry on without it", "goes_on", "default", {"behavior": "deny", "message": DECLINE})
        elif asked["kind"] != "plan":
            self.offer("stop", "No", "stops", "default", {"behavior": "deny", "message": STOP}, r"No$")
        self.offer("tell", "No, and say what to do instead", "goes_on", "default", {"behavior": "deny"},
                   r"Tell Claude what to change|Type here to tell |No, and tell |No, keep planning", text="required")
        self.offer("release", "Answer in the terminal", "goes_on", "default", None)
        self.terminal_only = [{"n": n, "label": label} for n, _, label in self.labels]

    def offer(self, key, words, then, style, output, label=None, text="none", grants=()):
        """Add a choice, under the dialog's own label and number when that is on the screen."""
        found = next((one for one in self.labels if label and re.match(label, one[1])), None)
        if found:
            self.labels.remove(found)
        key = key if key not in self.outputs else f"{key}-{len(self.shown) + 1}"
        self.shown.append({"key": key, "n": found[0] if found else None, "label": found[2] if found else words,
                           "then": then, "style": style, "grants": list(grants), "text": text})
        self.outputs[key] = output

    def permission(self, runs, suggestions, cwd):
        if not runs:
            return
        self.offer("allow", "Yes", "runs", "primary", {"behavior": "allow"}, r"Yes$")
        for _, text, _ in list(self.labels):
            updates = lasting(text, self.asked["tool"], suggestions, cwd)
            if updates and self.lasts and not self.asked["warnings"]:
                self.offer("always", text, "runs", "danger", {"behavior": "allow", "updatedPermissions": updates},
                           re.escape(text) + "$", grants=grants_of(updates))

    def plan(self, runs):
        """A plan goes back as it was drawn: Claude Code then approves that text and not what the file says by now."""
        if not runs:
            return
        back = dict(self.data, plan=self.data.get("plan", "") + "\n")
        for key, mode, words, style, label in (
                ("plan-each", "default", "Yes, and ask me about each edit", "primary", r"Yes, (and )?manually approve edits$"),
                ("plan-edits", "acceptEdits", "Yes, and accept edits without asking", "danger", r"Yes, (and )?auto-accept edits$")):
            if key == "plan-edits" and not self.lasts:
                continue
            update = {"type": "setMode", "mode": mode, "destination": "session"}
            self.offer(key, words, "runs", style, {"behavior": "allow", "updatedInput": back, "updatedPermissions": [update]},
                       label, grants=grants_of([update]) if style == "danger" else ())

    def reply(self, answer):
        """The hook output for an answer, None for a release. Refused when it does not fit the question."""
        if not isinstance(answer, dict):
            raise Refused("no answer")
        key, text = answer.get("choice"), answer.get("text") or ""
        choice = next((c for c in self.shown if c["key"] == key), None)
        if choice is None or not isinstance(text, str):
            raise Refused("unknown choice")
        text = text if text.strip() else ""  # The owner's words go on as they were typed, indentation and all.
        if bool(text) != (choice["text"] == "required") or len(text) > TEXT_LIMIT:
            raise Refused("text does not fit the choice")
        if self.outputs[key] is None:
            return None
        output = dict(self.outputs[key])  # Never with "interrupt": late, it cancels the agent's next question.
        if key == "tell":
            output["message"] = TELL + text
        elif key == "answer":
            output["updatedInput"] = dict(self.data, **answers_of(answer.get("answers"), self.data["questions"]))
        return output


def answers_of(given, questions):
    """Claude Code's `answers` and `annotations` from places and words, one entry per question, in order."""
    if not isinstance(given, list) or len(given) != len(questions):
        raise Refused("one answer per question")
    answers, notes = {}, {}
    for entry, ask in zip(given, questions):
        places = entry.get("options", []) if isinstance(entry, dict) else None
        text = entry.get("text") or "" if isinstance(entry, dict) else None
        options, multi = ask.get("options") or [], bool(ask.get("multiSelect"))
        if not isinstance(places, list) or not isinstance(text, str) or len(text) > TEXT_LIMIT:
            raise Refused("an entry is missing")
        if any(type(place) is not int or not 0 <= place < len(options) for place in places) or len(set(places)) != len(places):
            raise Refused("an unknown option")
        text = text if text.strip() else ""
        if not (places or text) or (not multi and len(places) + bool(text) != 1):
            raise Refused("options do not fit the question")
        parts = [str(options[place].get("label", "")) for place in sorted(places)] + ([text] if text else [])
        if multi:
            parts = [json.dumps(part, ensure_ascii=False) if re.search(r'[,"]', part) else part for part in parts]
        answers[ask["question"]] = ", ".join(parts)
        if not multi and places and options[places[0]].get("preview"):
            notes[ask["question"]] = {"preview": options[places[0]]["preview"]}
    return {"answers": answers, "annotations": notes} if notes else {"answers": answers}
