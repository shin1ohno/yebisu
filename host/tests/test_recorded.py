"""Questions recorded from the real CLIs (tests/fixtures, made with scripts/ask-corpus) through the card and its choices."""

import json
import os
from pathlib import Path
import re
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))

from support import HomeCase  # noqa: E402
from yebisu_ask.choices import Choices, dialog, grants_of  # noqa: E402
from yebisu_ask.codex import Request  # noqa: E402
from yebisu_ask.question import DOCUMENT_LIMIT, clean, describe, fit  # noqa: E402
from yebisu_ask.versions import OLDEST, parsed  # noqa: E402

FIXTURES = Path(__file__).resolve().parent / "fixtures"
HINTS = re.compile(r"\s*(\((shift\+tab|esc|tab)\)|shift\+tab to .*)\s*$")
LASTING = re.compile(r"ask again|always allow|allow access|allow reading|allow all edits|accept edits|auto mode")


def rows(name):
    with open(FIXTURES / name, encoding="utf-8") as source:
        return [json.loads(line) for line in source]


def screen_of(row):
    return json.loads(row["screen"]) if row["screen"].startswith('"') else row["screen"]


def said(label):
    return " ".join(HINTS.sub("", label).replace("’", "'").split())


class Claude(HomeCase):
    def asked(self):
        """(row, hook input, dialog) of every recorded question that raised the hook."""
        for row in rows("claude.jsonl"):
            hook = row.get("hook")
            if hook:
                yield row, hook, dialog(screen_of(row), hook["tool_name"], hook["tool_input"], hook["cwd"])

    def choices(self, hook, found, **more):
        asked = describe(hook["tool_name"], hook["tool_input"], hook["cwd"], hook["cwd"])
        asked["warnings"] = []  # The recording's folders do not exist here.
        return Choices(asked, hook["tool_input"], found and found[1], hook.get("permission_suggestions") or [], hook["cwd"], lasts=True, **more)

    def test_dialogs_are_read_or_the_choices_are_plain(self):
        read = 0
        for row, hook, found in self.asked():
            if hook["tool_name"] == "AskUserQuestion":
                continue
            with self.subTest(row["id"], version=row["version"], width=row["width"]):
                screen, path = screen_of(row), hook["tool_input"].get("file_path") or hook["tool_input"].get("notebook_path")
                if parsed(row["version"]) >= OLDEST and not re.search(r"\d\. No\w", screen):  # One was recorded half drawn.
                    path = path and hook["tool_name"] != "Read" and os.path.relpath(path, hook["cwd"])
                    # The change would tell whose dialog it is when its path is off the screen. The recorded files are not here.
                    self.assertTrue(found or (path and not re.search(rf"(?m)^[\s│]*{re.escape(path)}\s*($|│)", screen)))
                choices = self.choices(hook, found)
                if found is None:
                    self.assertEqual([c["n"] for c in choices.shown], [None] * len(choices.shown))
                    self.assertEqual(choices.terminal_only, [])
                    continue
                read += 1
                labels = [said(label) for _, label in found[1]]
                if not re.search(r"^\s*\d\.\S", screen_of(row), re.M):  # The recorder missed numbers without a space.
                    self.assertEqual(labels, [said(label.split("│")[0]) for label in row["labels"]][:len(labels)])
                self.assertEqual([n for n, _ in found[1]], list(range(1, len(labels) + 1)))
                kept = [(c["n"], c["label"]) for c in choices.shown if c["n"]] + [(c["n"], c["label"]) for c in choices.terminal_only]
                self.assertEqual(sorted(kept), sorted(found[1]), "each label is on the card once, under its own number")
        self.assertGreater(read, 100)

    def test_a_lasting_yes_stores_exactly_what_its_label_says(self):
        """In 2.1.358 a quarter of these labels name a wider rule than the one Claude Code suggests with them."""
        offered = kept_back = 0
        for row, hook, found in self.asked():
            if not found:
                continue
            choices = self.choices(hook, found)
            kept_back += sum(bool(LASTING.search(one["label"])) for one in choices.terminal_only)
            for choice in choices.shown:
                if choice["key"] == "plan-edits":
                    continue
                if not choice["key"].startswith("always"):
                    self.assertNotRegex(choice["label"], LASTING)
                    continue
                offered += 1
                with self.subTest(row["id"], label=choice["label"]):
                    updates = choices.outputs[choice["key"]]["updatedPermissions"]
                    self.assertTrue(all(update in hook["permission_suggestions"] for update in updates))
                    self.assertEqual((choice["style"], choice["grants"]), ("danger", grants_of(updates)))
                    stored = self.stored(updates)
                    if re.search(r"(from|to) \w+/ ", choice["label"]):  # Old labels give only the last part of a folder.
                        stored = {"/" + path.rpartition("/")[2] if path.startswith("/") else path for path in stored}
                    self.assertEqual(self.named(choice["label"], hook), stored)
        self.assertGreater(offered, 60)
        self.assertGreater(kept_back, 15)

    def named(self, label, hook):
        """The rules and folders a label names, read in another way than the helper reads them."""
        text = said(label)
        if "accept edits" in text or "allow all edits" in text:
            return {"accept edits"} | ({text.split("access to ")[1].split(" for this")[0]} if "access to " in text else set())
        if "for this tool" in text:
            return {hook["tool_name"]}
        text = re.sub(r"^Yes, (and )?(don't ask again for:?|always allow|allow)\s*", "", text)
        text = re.sub(r"\s+(commands( in \S+)?|(from|in) this project|during this session)$", "", text)
        text = re.sub(r"\s+from this project$", "", text)
        text = re.sub(r"^(reading from|access to)\s*", "", text)
        text = re.sub(r"\s+access( and |$)", r"\1", text)
        parts = [part for part in re.split(r"\s+and\s+|,\s+", text) if part]
        return {"/" + part[:-1] if re.fullmatch(r"\w+/", part) else "mcp__" + part.replace(" - ", "__") if " - " in part else part
                for part in parts}

    def stored(self, updates):
        found = set()
        for update in updates:
            if update["type"] == "setMode":
                found.add("accept edits")
            for path in update.get("directories", []):
                found.add(path)
            for rule in update.get("rules", []):
                content = rule.get("ruleContent")
                found.add(re.sub(r":\*$|/\*\*$|^domain:|^/(?=/)", "", content) if content else rule["toolName"])
        return found

    def test_every_card_fits_and_hides_nothing(self):
        for row, hook, found in self.asked():
            with self.subTest(row["id"]):
                card = clean({"question": describe(hook["tool_name"], hook["tool_input"], hook["cwd"], hook["cwd"])})
                self.assertTrue(fit(card, lambda card: len(json.dumps(json.dumps(card, ensure_ascii=False), ensure_ascii=False).encode())))
                self.assertFalse(card["question"]["truncated"])
                shown = json.dumps(card, ensure_ascii=False)
                for name, value in hook["tool_input"].items():
                    if isinstance(value, str) and name not in ("planFilePath", "file_path", "notebook_path"):
                        for line in value.split("\n"):
                            self.assertIn(json.dumps(clean(line), ensure_ascii=False)[1:-1].split("\\n")[0], shown, name)
        self.assertLess(DOCUMENT_LIMIT, 1024 * 1024)


class Codex(unittest.TestCase):
    def test_every_request_of_the_daemon_makes_a_card(self):
        kinds = {}
        for row in rows("codex.jsonl"):
            log = row.get("app_server")
            if not log:
                continue
            with self.subTest(row["id"], method=log["request"]["method"]):
                request = Request.of(dict(log["request"], id=0), log["item"], "/home/dev/work")
                self.assertIsNotNone(request)
                kind = request.KINDS[request.method]
                kinds.setdefault(kind, []).append(request)
                json.dumps(clean(request.asked))
                self.assertTrue(request.choices, "each recorded kind can be answered")
                if kind == "change":
                    self.assertTrue(request.asked["files"] and all(f["hunks"] or f["note"] for f in request.asked["files"]))
        self.assertGreater(min(len(kinds.get(kind, [])) for kind in ("command", "change", "question")), 2)
