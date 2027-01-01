#!/usr/bin/env python3
"""The scenario file: what it may say, and everything that is wrong with one before anything runs.

    suite.py FILE      checks a file and says how many scenarios it has per language and surface

docs/input-real-uikit.md describes the format. Every problem is reported with the scenario and the step it is in.
"""
import argparse
from collections import Counter
import json
from pathlib import Path
import re
import sys

import layouts

FORMAT = 1
PACES = ("person", "fast")
HOSTS = ("herdr1", "herdr2")
TERMINALS = ("A", "B", "popup", "other")
# Surface -> how many text fields it has.
SURFACES = {"find": 1, "palette": 1, "search": 1, "hosts": 2, "forward": 1, "new-space": 0, "rename": 1, "settings": 1}
PLACES = ("terminal", *SURFACES)
SHORTCUTS = ("find", "palette", "settings")
NAMED = ("return", "escape", "delete", "tab", "space", "left", "right", "up", "down", "caps", "globe",
         "eisu", "kana")
MODIFIERS = ("control", "option", "shift", "command")
ALIASES = {"interrupt": "control-c", "paste": "command-v", "arrow": "left"}
# Verb -> what stands after the colon: None nothing, "?" may be left out, else the name of a check below.
STEPS = {
    # The hardware keyboard.
    "press": "key", "lift": "key", "key": "key", "type": "letters",
    # The input source.
    "switch-source": "language",
    # The software keyboard.
    "soft": "soft", "soft-return": None, "soft-delete": None, "soft-space": None, "hide-keyboard": None,
    "band-control": None,
    # Touches.
    "open": "surface", "close": None, "tap-field": "number", "tap-terminal": None, "menu": None, "menu-gone": None,
    "menu-paste": None, "switch-tab": "tab", "switch-host": None, "clipboard": "text",
    # The host.
    "drop": None, "redial": None, "hold-frames": None, "frame": None, "remote-focus": "tab", "popup": None,
    "popup-gone": None, "output": "text", "report-all": None,
    # The app as a whole. `resize` turns the iPad, as nothing else changes the size of its window here.
    "background": None, "foreground": None, "resize": None,
    # Time.
    "wait": "number", "settle": None,
}
SOFTWARE = ("soft", "soft-return", "soft-delete", "soft-space", "hide-keyboard", "band-control")
HARDWARE = ("press", "lift", "key", "type", "switch-source")
# Words of the lab that nobody can do here: they are what UIKit, the app or the lab's model do by themselves.
BY_ITSELF = {
    "repeat": "a key repeats while it is held: press, wait, lift",
    "accept": "a composition ends by a key: press:return", "accept-part": "UIKit does that by itself",
    "accept-twice": "UIKit does that by itself", "abandon": "press:escape", "turn": "UIKit does that by itself",
    "told": "the app does that by itself", "acquire": "UIKit does that by itself",
    "resign": "UIKit does that by itself", "dictate": "the Simulator has no dictation",
    "band-escape": "the key band's Escape has no QA identifier; use press:escape",
    "paste-ready": "a paste is ready by itself", "paste-failed": "no scenario can make a paste fail yet",
    "answer": "the host answers by itself; hold-frames keeps the frame back", "answer-failed": "not a host event here",
    "soft-letter": "soft:LETTER",
}
SCENARIO_KEYS = {"id", "about", "note", "language", "surface", "host", "start", "pace", "steps", "expect"}
EXPECT_KEYS = {"terminals", "fields"}
IDENTIFIER = re.compile(r"[a-z0-9][a-z0-9.-]{0,79}\Z")
FIELD = re.compile(r"([a-z-]+):(\d)\Z")


class SuiteError(Exception):
    """The file cannot be run. One line per problem."""


def split_chord(name):
    """`control-shift-t` -> (["control", "shift"], "t")."""
    held = []
    while True:
        head, dash, rest = name.partition("-")
        if not dash or not rest or head not in MODIFIERS or head in held:
            return held, name
        held.append(head)
        name = rest


def key_problem(name, language):
    """Why no key is called `name`, or None."""
    name = ALIASES.get(name, name)
    if name.startswith("open:"):
        surface = name[5:]
        return None if surface in SHORTCUTS else f"no shortcut opens {surface!r}; one of {', '.join(SHORTCUTS)}"
    held, key = split_chord(name)
    if key in NAMED or (key in MODIFIERS and not held):
        return None
    if len(key) == 1 and (layouts.key_for(key, language) or layouts.key_for(key, "en")):
        return None
    return f"no key {name!r} on the {language} keyboard"


class Checker:
    def __init__(self):
        self.problems = []

    def add(self, where, what):
        self.problems.append(f"{where}: {what}")

    def scenario(self, number, entry, seen):
        where = f"scenario {number}"
        if not isinstance(entry, dict):
            return self.add(where, "not an object")
        name = entry.get("id")
        if not isinstance(name, str) or not IDENTIFIER.match(name):
            self.add(where, "`id` has to be lower-case letters, digits, dots and dashes, at most 80")
        else:
            where = name
            if name in seen:
                self.add(where, "two scenarios have this id")
            seen.add(name)
        for key in sorted(set(entry) - SCENARIO_KEYS):
            self.add(where, f"unknown key {key!r}")
        if not isinstance(entry.get("note", ""), str):
            self.add(where, "`note` has to be a text")
        self.choice(where, entry, "surface", PLACES, None)
        self.choice(where, entry, "host", HOSTS, "herdr2")
        self.choice(where, entry, "start", ("A", "B"), "A")
        self.choice(where, entry, "pace", PACES, "person")
        languages = languages_of(entry)
        if not languages or any(language not in layouts.SOURCES for language in languages):
            return self.add(where, f"`language` has to be one or a list of {', '.join(layouts.SOURCES)}")
        if len(set(languages)) != len(languages) or len(languages) > 3:
            self.add(where, "`language` lists at most three different ones")
        steps = entry.get("steps")
        if not isinstance(steps, list) or not steps:
            return self.add(where, "`steps` has to be a list with at least one step")
        self.steps(where, steps, languages, entry.get("host", "herdr2"))
        self.one_keyboard(where, steps)
        self.one_copy(where, steps)
        self.expect(where, entry.get("expect"))

    def choice(self, where, entry, key, allowed, default):
        value = entry.get(key, default)
        if value not in allowed:
            self.add(where, f"`{key}` has to be one of {', '.join(allowed)}")

    def steps(self, where, steps, languages, host):
        current = languages[0]
        for number, step in enumerate(steps, 1):
            spot = f"{where}, step {number}"
            if isinstance(step, dict):
                self.field_check(spot, step)
                continue
            if not isinstance(step, str):
                self.add(spot, "a step is a string, or an object with `field` and `shows`")
                continue
            verb, colon, rest = step.partition(":")
            if verb in BY_ITSELF:
                self.add(spot, f"{verb!r} is not a step here: {BY_ITSELF[verb]}")
            elif verb not in STEPS:
                self.add(spot, f"unknown step {step!r}")
            elif STEPS[verb] is None and colon:
                self.add(spot, f"{verb!r} takes nothing after it")
            elif STEPS[verb] is not None and (problem := self.argument(STEPS[verb], rest, current, languages)):
                self.add(spot, f"{step!r}: {problem}")
            elif verb == "switch-source":
                current = rest or languages[(languages.index(current) + 1) % len(languages)]
            if host == "herdr2" and (verb in ("remote-focus", "popup", "popup-gone")
                                     or step in ("open:find", "press:open:find", "key:open:find")):
                self.add(spot, f"{step!r} needs `\"host\": \"herdr1\"`: Herdr 2 has none")

    def one_copy(self, where, steps):
        copies = [step for step in steps if isinstance(step, str) and step.startswith("clipboard:")]
        if len(copies) > 1:
            self.add(where, "one scenario has one `clipboard:`: the app gets the text when it starts")

    def one_keyboard(self, where, steps):
        verbs = {step.partition(":")[0] for step in steps if isinstance(step, str)}
        if verbs & set(SOFTWARE) and verbs & set(HARDWARE):
            self.add(where, "one scenario uses either the software keyboard or the hardware keyboard: the Simulator "
                            "hides the first for good when the second is used")

    def argument(self, kind, rest, current, languages):
        if kind == "key":
            return key_problem(rest, current)
        if kind == "letters":
            missing = [letter for letter in rest if not layouts.key_for(letter, current)]
            if not rest:
                return "nothing to type"
            return f"the {current} keyboard has no key for {' '.join(missing)}" if missing else None
        if kind == "soft":
            only = layouts.SOFT_ONLY.get(current, "")
            missing = [letter for letter in rest if letter not in only and not layouts.key_for(letter, current)]
            if not rest:
                return "nothing to touch"
            return f"the {current} software keyboard has no key for {' '.join(missing)}" if missing else None
        if kind == "surface":
            return None if rest in SURFACES else f"one of {', '.join(SURFACES)}"
        if kind == "tab":
            return None if rest in ("A", "B") else "A or B"
        if kind == "number":
            return None if rest.isdigit() and int(rest) <= 60000 else "a number"
        if kind == "language":
            return None if rest in ("", *languages) else f"one of the scenario's languages, {', '.join(languages)}"
        return None if rest else "nothing after the colon"

    def field_check(self, spot, step):
        if set(step) != {"field", "shows"}:
            return self.add(spot, "an object step has exactly `field` and `shows`")
        self.field(spot, step["field"], step["shows"])

    def field(self, where, name, text):
        found = FIELD.match(name) if isinstance(name, str) else None
        if not found or int(found[2]) >= SURFACES.get(found[1], 0):
            self.add(where, f"no field {name!r}; a field is `find:0`, `hosts:1`")
        if not isinstance(text, str) and not is_choice(text):
            self.add(where, f"what {name!r} shows has to be a string, or a list of the strings that are right")

    def expect(self, where, expect):
        if not isinstance(expect, dict):
            return self.add(where, "`expect` has to be an object")
        for key in sorted(set(expect) - EXPECT_KEYS):
            self.add(where, f"unknown key {key!r} in `expect`")
        terminals, fields = expect.get("terminals", {}), expect.get("fields", {})
        if not isinstance(terminals, dict) or not isinstance(fields, dict):
            return self.add(where, "`terminals` and `fields` have to be objects")
        for name, items in terminals.items():
            if name not in TERMINALS:
                self.add(where, f"no terminal {name!r}; one of {', '.join(TERMINALS)}")
            if not isinstance(items, list) or not all(self.item(item) for item in items):
                self.add(where, f"terminal {name}: a list of texts, {{\"key\": NAME}} and {{\"paste\": TEXT}}")
        for name, text in fields.items():
            self.field(where, name, text)

    @staticmethod
    def item(item):
        if isinstance(item, str):
            return True
        if not isinstance(item, dict):
            return False
        if set(item) == {"one-of"}:
            return is_choice(item["one-of"])
        if set(item) == {"paste"}:
            return isinstance(item["paste"], str)
        if "at-least" in item:
            return set(item) == {"key", "at-least"} and isinstance(item["key"], str) \
                and isinstance(item["at-least"], int) and item["at-least"] > 0
        return set(item) in ({"key"}, {"key", "state"}) and isinstance(item["key"], str) and \
            item.get("state", "repeat") in ("repeat", "lift")


def is_choice(value):
    return isinstance(value, list) and 2 <= len(value) <= 6 and all(isinstance(text, str) for text in value)


def languages_of(entry):
    """The input sources that are turned on, the one in use first."""
    value = entry.get("language")
    return [value] if isinstance(value, str) else value if isinstance(value, list) else []


def by_touch(entry):
    """Whether a scenario needs the software keyboard. The Simulator hides it as soon as a hardware key was sent, for
    good, so these are played first."""
    return any(isinstance(step, str) and step.partition(":")[0] in SOFTWARE for step in entry["steps"])


def problems_of(suite):
    checker = Checker()
    if not isinstance(suite, dict):
        return ["the file: not an object"]
    if suite.get("format") != FORMAT:
        checker.add("the file", f"`format` has to be {FORMAT}")
    for key in sorted(set(suite) - {"format", "name", "about", "scenarios"}):
        checker.add("the file", f"unknown key {key!r}")
    if not isinstance(suite.get("name"), str) or not IDENTIFIER.match(suite["name"]):
        checker.add("the file", "`name` has to be lower-case letters, digits, dots and dashes")
    scenarios = suite.get("scenarios")
    if not isinstance(scenarios, list) or not scenarios:
        checker.add("the file", "`scenarios` has to be a list with at least one scenario")
    else:
        seen = set()
        for number, entry in enumerate(scenarios, 1):
            checker.scenario(number, entry, seen)
    return checker.problems


def load(path):
    """The checked suite; raises SuiteError with every problem."""
    try:
        suite = json.loads(Path(path).read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        raise SuiteError(f"{path}: {error}") from error
    if problems := problems_of(suite):
        raise SuiteError("\n".join(problems))
    return suite


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("files", nargs="+", type=Path)
    failed = False
    for path in parser.parse_args().files:
        try:
            suite = load(path)
        except SuiteError as error:
            print(f"{path} cannot be run:\n{error}", file=sys.stderr)
            failed = True
            continue
        scenarios = suite["scenarios"]
        print(f"{path}: {len(scenarios)} scenarios")
        for title, count in (("language", Counter(languages_of(entry)[0] for entry in scenarios)),
                             ("surface", Counter(entry["surface"] for entry in scenarios))):
            print(f"  by {title}: " + ", ".join(f"{name} {number}" for name, number in sorted(count.items())))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
