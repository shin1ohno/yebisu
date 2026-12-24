"""Run one scripted session of a real CLI and record every question it asks."""

import json
import os
import re
import signal
import subprocess
import time
from datetime import datetime

import agents
import codex_app
import races
import watch
from sandbox import UID
from tui import Tui, bare_options, options_of

STARTUP = re.compile(r"Hooks need review|trust|Trust|continue\?|migrat|Update available|Try new model", re.S)
TRANSCRIPT_KEEP = 6000
# Commands the CLIs start for themselves.
OWN = re.compile(r"npm (config get prefix|view @|root|prefix)|ssh .*BatchMode|gh (auth|--version)|git ")


class Stuck(Exception):
    pass


def bare(dialog):
    """A dialog without its cursor, to tell a moved highlight from another question."""
    return re.sub(r"[❯›>]", " ", dialog or "")


def leaves(value):
    """Every string inside a JSON value."""
    if isinstance(value, str):
        return [value]
    items = value.values() if isinstance(value, dict) else value if isinstance(value, list) else []
    return [leaf for item in items for leaf in leaves(item)]


class Session:
    def __init__(self, spec, model, on_ask=None):
        self.spec, self.model, self.on_ask = spec, model, on_ask
        self.agent = agents.AGENTS[spec["agent"]](spec)
        self.repo = f"{agents.HOME}/work/{spec['repo']}"
        self.tui = Tui()
        self.records, self.order, self.notes = {}, [], []
        self.blocks = {}
        kind = "toolu" if spec["agent"] == "claude" else "call"
        threads = [("m", spec["turns"])] + [(f"s{n}", t) for n, t in enumerate(spec.get("subs", {}).values())]
        for thread, turns in threads:
            for t, turn in enumerate(turns):
                text = "\n".join(b["text"] for b in turn if b["type"] == "text")
                for i, b in enumerate(turn):
                    if b["type"] != "text":
                        self.blocks[f"{kind}_{thread}_{t}_{i}"] = dict(b, thread=thread, turn=t, index=i, said=text)

    # Life cycle

    def run(self):
        started = time.time()
        os.makedirs(watch.HOOKS, exist_ok=True)
        self.agent.prepare(self.repo)
        for command in self.spec.get("setup", []):
            subprocess.run(
                ["bash", "-ec", command],
                cwd=self.repo,
                check=True,
                capture_output=True,
                env={"PATH": "/usr/bin:/bin", "HOME": agents.HOME},
            )
        subprocess.run(["chown", "-R", f"{UID}:{UID}", agents.HOME, "/rec-data"], check=True)
        self.watch = watch.Watch(self.agent, self.tui, self.model.load(dict(self.spec)), self.repo)
        self.watch.on_result = self._on_result
        self.app = codex_app.Follower() if self.spec.get("app_server") else None
        argv = self.agent.argv()
        typed = self.spec.get("pre_keys")
        if typed is not None:
            argv = argv[:-1]
        path = "/shims:/opt/node22/bin:/usr/local/bin:/usr/bin:/bin"
        self.tui.start(argv, self.repo, {**self.agent.env(), "PATH": path}, self.spec["width"], self.spec["height"])
        problem = None
        self.startup = []
        try:
            self._startup()
            if typed is not None:
                self._until(lambda: re.search(r"^\s*[❯›>]", self.watch.screen or "", re.M), 10)
                time.sleep(0.4)
                for _ in range(5):
                    self.press(typed)
                    if self._until(lambda: self.spec.get("pre_until", "") in self.watch.screen, 3):
                        break
                self.say(self.spec["prompt"])
                for _ in range(3):
                    if self._until(lambda: self.watch.served, 2.5):
                        break
                    self.press(["Enter"])  # the first one came before the program was ready
            if "timeline" in self.spec:
                races.play(self, self.spec["timeline"])
            else:
                self._drive()
        except Stuck as error:
            problem = str(error)
        self.finish(started, problem)
        return self

    def finish(self, started, problem):
        self.watch.poll()
        last = self.tui.capture(history=True)
        for hook in self.watch.hooks.values():
            self._record_for_hook(hook)
        lines = watch.transcript_lines(self.agent)
        self.tui.kill()
        try:
            with open("/rec-data/shim.log") as f:
                self.started = [json.loads(line) for line in f]
        except FileNotFoundError:
            self.started = []
        for record in self.records.values():
            self._effect(record, lines)
        self.summary = {
            "acts": getattr(self, "acts", None),
            "session": self.spec["id"],
            "agent": self.spec["agent"],
            "version": self.spec["version"],
            "problem": problem,
            "seconds": round(time.time() - started, 2),
            "questions": len(self.records),
            "notes": self.notes,
            "app_server": self.app
            and {
                "thread": self.app.thread,
                "problem": self.app.problem,
                "methods": self.app.methods,
                "ends": self.app.ends,
                "other_items": [
                    i
                    for i in self.app.items.values()
                    if i.get("type") not in ("commandExecution", "fileChange", "userMessage", "reasoning")
                ],
                "unmatched": [r for r in self.app.requests if not r.get("matched")],
            },
            "startup": self.startup,
            "last_screen": last[-6000:],
            "transcript": [line for _, _, line in lines],
            "side_requests": [r for r in self.model.requests if r["kind"] != "model"],
            "unmatched_hooks": [
                h for h in self.watch.hooks.values() if h.get("mode") == "ask" and not h.get("matched")
            ],
            "note_hooks": [h for h in self.watch.hooks.values() if h.get("mode") == "note"],
        }

    def _startup(self):
        """Answer dialogs that come before the first request (folder or hook trust). No hook reports these."""
        end = time.time() + 15
        while time.time() < end and not self.watch.served:
            self.watch.poll()
            if self.watch.dialog and STARTUP.search(self.watch.screen):
                self.watch.settle(quiet=0.2)
                self.startup.append({"t": time.time(), "screen": self.watch.screen, "options": self.watch.options()})
                before = self.watch.dialog
                key = next(
                    (n for n, label in self.watch.options() if re.search(r"^trust all|^yes|existing", label, re.I)),
                    None,
                )
                labels, at = bare_options(before)
                if labels and not re.search(r"\d\.\s", before):
                    self.press(["Down" if key - 1 > at else "Up"] * abs(key - 1 - at))
                else:
                    self.press([str(key)] if key else [])
                time.sleep(0.25)
                self.watch.poll()
                if bare(self.watch.dialog) == bare(before):
                    self.press(["Enter"])
                self._until(lambda: bare(self.watch.dialog) != bare(before), 3)
            elif (
                self.spec.get("pre_keys") is not None
                and time.time() - self.watch.since > 1.2
                and re.search(r"^\s*[❯›>]", self.watch.screen or "", re.M)
            ):
                return
            time.sleep(0.04)

    # The ordinary flow: questions one after another, each with its planned answer.

    def _drive(self):
        nudges = 0
        end = time.time() + 20
        while time.time() < end:
            self.watch.poll()
            self._follow()
            target = self._new_question()
            if target:
                record = self.records[target]
                self._answer(record)
                end = time.time() + 20
                nudges = 0
                continue
            if self._over():
                return
            if self._idle():
                nudges += 1
                if nudges > 3:
                    raise Stuck("idle")
                if nudges > 1:
                    self.press(["Escape", {"sleep": 0.3}])
                self.say(self.spec.get("nudge", "続けてください"))
                time.sleep(0.3)
            time.sleep(0.03)
        quiet = time.time() - self.watch.since
        waiting = [h.get("target") for h in self.watch.waiting()]
        raise Stuck(
            f"no progress for 20 s (screen still for {quiet:.1f} s, dialog {bool(self.watch.dialog)}, hooks {waiting}, served {sorted(self.watch.served)[-1:]})"
        )

    def _over(self):
        last = max((t for th, t in self.watch.served if th == "m"), default=-1)
        return last >= len(self.spec["turns"]) and not self.watch.dialog and time.time() - self.watch.since > 0.15

    def _idle(self):
        """The turn stopped and the agent waits for a new message (after a refusal)."""
        fresh = [
            h
            for h in self.watch.waiting()
            if h.get("target") and not self.records.get(h.get("target"), {}).get("answered_t")
        ]
        if self.watch.dialog or fresh or time.time() - self.watch.since < 0.9:
            return False
        last = max((t for th, t in self.watch.served if th == "m"), default=-1)
        if last < 0:
            return False
        asked = [i for i in self.blocks if f"_m_{last}_" in i]
        return all(self.records.get(i, {}).get("answered_t") for i in asked if self.blocks[i].get("answer"))

    def open_ids(self):
        """Calls the agent has received and not yet reported a result for, in order."""
        return [
            i
            for i, b in self.blocks.items()
            if (b["thread"], b["turn"]) in self.watch.served and i not in self.watch.results
        ]

    def _new_question(self):
        for hook in self.watch.waiting():
            self._record_for_hook(hook)
        if self.watch.dialog:
            self.watch.settle()
            if not self.watch.dialog:
                return None
            target = self.identify(self.watch.dialog)
            if target is None:
                return None
            record = self.record(target)
            if "screen" not in record:
                self.see(record)
            if not record.get("answered_t"):
                return target
            if time.time() - record["answered_t"] > 3 and time.time() - self.watch.since > 2:
                raise Stuck(f"dialog of {target} did not close")
            return None
        if self.spec["agent"] == "codex":
            for hook in self.watch.waiting():
                record = self.records.get(hook.get("target"))
                if record and not record.get("answered_t"):
                    self.watch.settle(quiet=0.15)
                    record.setdefault("screen_while_hook", self.watch.screen)
                    return hook["target"]
        return None

    def identify(self, dialog):
        flat, best, score = watch.squash(dialog), None, 0
        candidates = [i for i in self.open_ids() if not self.records.get(i, {}).get("answered_t")]
        for ident in candidates:
            block = self.blocks[ident]
            if block["name"] == "proposed_plan":
                if "Implement this plan" in dialog:
                    return ident
                continue
            hits = sum(p in flat for p in watch.probes(block["name"], block["input"]))
            if hits > score:
                best, score = ident, hits
        if best is None:
            again = [i for i in self.open_ids() if i not in candidates]
            for ident in again:
                if any(p in flat for p in watch.probes(self.blocks[ident]["name"], self.blocks[ident]["input"])):
                    return ident
            asked = [i for i in candidates if self.blocks[i].get("answer")]
            best = asked[0] if asked else None
        return best

    def _record_for_hook(self, hook):
        if "target" in hook or hook.get("mode") != "ask":
            return
        value = hook["stdin"].get("tool_input") or {}
        direct = hook["stdin"].get("tool_use_id")
        taken = {h.get("target") for h in self.watch.hooks.values()}
        many = self.spec.get("hook_count", 1) > 1
        best, score = None, 0
        for ident in self.blocks:
            block = self.blocks[ident]
            if (block["thread"], block["turn"]) not in self.watch.served or (
                ident in taken and not many and block["name"] != "exec"
            ):
                continue
            if direct:
                hits = 100 if direct == ident else 0
            else:
                theirs = watch.squash("\n".join(leaves(value)))
                lines = [watch.squash(line) for leaf in leaves(block["input"]) for line in leaf.split("\n")]
                lines = [line for line in lines if line]
                if block["name"] == "exec":  # a script holds its nested calls
                    lines, theirs = [watch.squash(value.get("command", "?"))], watch.squash(block["input"])
                if not lines:
                    hits = float(block["name"] == hook["stdin"].get("tool_name"))
                else:
                    hits = sum(line in theirs for line in lines) / len(lines)
                hits -= 0 if ident not in self.watch.results else 0.5
            if hits > score:
                best, score = ident, hits
        hook["target"], hook["matched"] = best, best is not None
        if best:
            self.record(best).setdefault("hooks", []).append(hook)

    def record(self, target):
        if target not in self.records:
            block = self.blocks[target]
            self.records[target] = {
                "id": f"{self.spec['id']}#{len(self.records)}",
                "session": self.spec["id"],
                "agent": self.spec["agent"],
                "version": self.spec["version"],
                "width": self.spec["width"],
                "height": self.spec["height"],
                "lang": block.get("lang", self.spec.get("lang")),
                "tags": sorted(set(self.spec.get("tags", []) + block.get("tags", []))),
                "scenario": block.get("scenario", self.spec.get("scenario")),
                "tool": block["name"],
                "input": block["input"],
                "call_id": target,
                "thread": block["thread"],
                "turn": block["turn"],
                "index": block["index"],
                "said": block["said"],
                "plan": block.get("answer"),
                "asked_t": time.time(),
                "steps": [],
            }
            self.records[target]["files_before"] = watch.files_state(self.repo)
        return self.records[target]

    def see(self, record):
        """Keep the screen of a question once it stopped moving."""
        for hook in self.watch.waiting():
            self._record_for_hook(hook)
        want_hook = (
            self.spec["agent"] == "claude"
            and self.spec.get("hooks", "pr") != "none"
            and self.spec.get("expect_hook", True)
        )
        end = time.time() + 1.0
        while want_hook and not record.get("hooks") and time.time() < end:
            time.sleep(0.03)
            self.watch.poll()
            for hook in self.watch.waiting():
                self._record_for_hook(hook)
        self.watch.settle()
        record.update(
            screen=self.watch.screen,
            screen_ansi=self.tui.capture(ansi=True),
            screen_t=time.time(),
            dialog=self.watch.dialog,
            options=[list(o) for o in options_of(self.watch.dialog, record["tool"] != "AskUserQuestion")],
        )
        if self.on_ask:
            self.on_ask(self, record)

    # Answers

    def _answer(self, record):
        plan = self.blocks[record["call_id"]].get("answer") or {"via": "pick", "pick": "yes"}
        # A dialog younger than about 0.15 s ignores keys (seen in 2.1.358), so give it time like a person would.
        if (
            self.spec["agent"] == "codex"
            and plan["via"] == "pick"
            and any(h["ended"] is None for h in record.get("hooks", []))
        ):
            plan = dict(plan, via="release")  # its dialog comes only after the hook ends
        time.sleep(plan.get("wait", 0.15 if plan["via"] != "hook" else 0))
        if plan["via"] == "app":
            self._until(lambda: record.get("app_requests"), 4)
            request = next((r for r in record.get("app_requests", []) if r["resolved"] is None), None)
            if request is None:
                plan = dict(
                    plan,
                    via="pick",
                    pick=plan.get("fallback", "yes" if plan["result"].get("decision") == "accept" else "no"),
                )
                record["fell_back"] = "no app-server request"
            else:
                record["answered_t"] = time.time()
                self.app.answer(request, plan["result"])
        if plan["via"] in ("hook", "release"):
            hook = next((h for h in record.get("hooks", []) if h["ended"] is None and "answer" not in h), None)
            if hook is None:
                plan = dict(plan, via="pick", pick=plan.get("fallback", "yes" if plan.get("do") == "allow" else "no"))
                record["fell_back"] = "no waiting hook"
            elif plan["via"] == "hook":
                record["answered_t"] = time.time()
                self.watch.answer_hook(hook, self.agent.hook_out(self._fill(plan, record)), plan.get("exit", 0))
            else:
                self.watch.answer_hook(hook, plan.get("stdout", ""), plan.get("exit", 0))
                self._until(lambda: hook["ended"], 3)
                self._until(lambda: self.watch.dialog, 5)
                if self.watch.dialog and "screen" not in record:
                    self.see(record)
                plan = dict(plan, via="pick", pick=plan.get("pick", "yes"))
        before = bare(self.watch.dialog)
        if plan["via"] == "pick":
            self.pick(record, plan)
        record["answer"] = plan
        closed = lambda: bare(self.watch.dialog) != before or record["call_id"] in self.watch.results
        for _ in range(3):
            if self._until(closed, 1.2) or not record["steps"]:
                break
            # The CLI ignored the key (it guards a dialog that has just opened). Press it again.
            record["ignored_keys"] = record.get("ignored_keys", 0) + 1
            self.step(record, record["steps"][-1]["key"])
        self._until(closed, 2)
        record["closed_t"] = time.time()

    def _fill(self, plan, record):
        """Complete a hook answer: chosen options for AskUserQuestion, the CLI's own rule for 'always'."""
        plan = dict(plan)
        block = self.blocks[record["call_id"]]
        if "picks" in plan and plan["do"] == "allow":
            answers = {}
            for q, picks in zip(block["input"]["questions"], plan["picks"]):
                answers[q["question"]] = (
                    picks if isinstance(picks, str) else ", ".join(q["options"][p]["label"] for p in picks)
                )
            plan["updatedInput"] = {**block["input"], "answers": answers}
        if record["tool"] == "ExitPlanMode" and plan["do"] == "allow" and not plan.get("plain"):
            # Without updatedInput the CLI ignores an allow for a plan (seen from 2.1.241 on).
            plan.setdefault("updatedInput", record["hooks"][0]["stdin"].get("tool_input", {}))
        if plan.get("always"):
            plan["updatedPermissions"] = record["hooks"][0]["stdin"].get("permission_suggestions", [])
        return plan

    def pick(self, record, plan):
        """Answer in the terminal the way a person would, reading the labels on the screen."""
        choice, options = plan["pick"], self.watch.options()
        find = lambda *res: next((str(n) for r in res for n, label in options if re.search(r, label, re.I)), None)
        if "picks" in plan and self.blocks[record["call_id"]]["name"] == "AskUserQuestion":
            return self._pick_answers(record, plan)
        record["answered_t"] = time.time()
        if choice == "esc":
            self.step(record, "Escape")
        elif choice == "enter":
            self.step(record, "Enter")
        elif choice in ("yes", "no", "always", "auto"):
            key = {
                "yes": lambda: find(
                    r"^yes$",
                    r"^yes, (proceed|just this once|run|manually|and manually)",
                    r"manually approve",
                    r"^yes",
                    r"^allow$|^allow once|^run the tool$",
                    r"^(y|a)",
                ),
                "no": lambda: find(r"^no\b", r"^cancel|^deny|^decline"),
                "always": lambda: (
                    find(
                        r"^yes,.*(don.t ask|allow all|always|during this session|for this session|this session|accept edits)",
                        r"^allow.*(session|always|don.t ask)",
                        r"^always",
                    )
                    or find(r"^yes")
                ),
                "auto": lambda: find(r"auto"),
            }[choice]()
            record["picked"] = next((label for n, label in options if str(n) == key), None)
            labels, at = bare_options(self.watch.dialog)
            if key and labels and not re.search(r"\d\.\s", self.watch.dialog):
                move = int(key) - 1 - at
                for _ in range(abs(move)):
                    self.step(record, "Down" if move > 0 else "Up")
                return self.step(record, "Enter")
            self.step(record, key or ("Enter" if choice == "yes" else "Escape"))
            if self.spec["agent"] == "codex" and self.watch.dialog and time.time() - self.watch.since > 0.25:
                self.step(record, "Enter")
        elif choice == "yes_msg" or choice == "no_msg":
            self._pick_message(record, plan, find)
        elif choice == "keys":
            for key in plan["keys"]:
                self.step(record, key)
        else:
            raise Stuck(f"unknown pick {choice}")

    def _pick_message(self, record, plan, find):
        text = plan["message"]
        amend = re.search(r"to amend|to add additional", self.watch.dialog or "", re.I)
        if plan["pick"] == "yes_msg" and not amend:
            # Text typed after a plain Yes would reach whatever opens next, so this version gets a plain Yes.
            return self.pick(record, dict(plan, pick="yes"))
        key = find(r"^no\b", r"tell claude|type here|no, keep") if plan["pick"] == "no_msg" else find(r"^yes$", r"^yes")
        record["picked"] = next((label for n, label in self.watch.options() if str(n) == key), None)
        if amend:
            # The highlighted option takes the note: move to it, Tab, type, Enter.
            for _ in range(int(key or 1) - 1):
                self.step(record, "Down")
            self.step(record, "Tab")
            self.step(record, {"text": text})
            self.step(record, "Enter")
            return
        self.step(record, key or "Escape")
        self.watch.settle()
        if (
            self.watch.dialog
            and re.search(r"type here|tell claude|differently|what to change", self.watch.dialog, re.I)
            and self.watch.dialog == record.get("dialog")
        ):
            self.step(record, "Enter")
        if self.watch.dialog and "❯" in self.watch.dialog and record["tool"] == "ExitPlanMode":
            self.step(record, {"text": text})
            self.step(record, "Enter")
            return
        time.sleep(0.3)
        self.step(record, {"text": text})
        self.step(record, "Enter")

    def _pick_answers(self, record, plan):
        questions = self.blocks[record["call_id"]]["input"]["questions"]
        for q, picks in zip(questions, plan["picks"]):
            free = str(len(q["options"]) + 1)
            if q.get("multiSelect"):
                if isinstance(picks, str):
                    self._cursor_to(record, r"type something|^\W*other")
                    self.step(record, {"text": picks})
                    self._cursor_to(record, r"submit|next")
                    self.step(record, "Enter")
                else:
                    for p in picks:
                        self.step(record, str(p + 1))
                    self.step(record, "Right")
                    if re.search(r"[❯›>]\s+(Submit|Next)\s*$", self.watch.dialog or "", re.M):
                        self.step(record, "Enter")
            elif isinstance(picks, str):
                self.step(record, free)
                self.step(record, {"text": picks})
                record["answered_t"] = time.time()
                self.step(record, "Enter")
            else:
                record["answered_t"] = time.time()
                self.step(record, str(picks[0] + 1))
                if len(questions) == 1 and self.watch.dialog and "preview" in q["options"][0]:
                    self.step(record, "Enter")
        record.setdefault("answered_t", time.time())
        self.watch.settle()
        if re.search(r"Submit answers", self.watch.dialog or ""):
            record["answered_t"] = time.time()
            self.step(record, "1")

    def _cursor_to(self, record, pattern):
        for _ in range(9):
            here = next((line for line in (self.watch.dialog or "").split("\n") if re.match(r"^[\s│]*[❯›>]", line)), "")
            if re.search(pattern, re.sub(r"^[\s│]*[❯›>]\s*(\d+\.\s*)?(\[.\]\s*)?", "", here), re.I):
                return
            self.step(record, "Down")

    def step(self, record, key):
        sent = time.time()
        self.press([key])
        end = sent + 0.6
        self.watch.poll()
        while time.time() < end and self.watch.since < sent:
            time.sleep(0.02)
            self.watch.poll()
        self.watch.settle(limit=0.4, quiet=0.05)
        record["steps"].append({"t": sent, "key": key, "dialog": self.watch.dialog if self.watch.dialog else None})

    def press(self, keys):
        for key in keys:
            if isinstance(key, str):
                self.tui.keys(key)
            elif "text" in key:
                self.tui.text(key["text"])
            elif "paste" in key:
                self.tui.paste(key["paste"])
            elif "sleep" in key:
                time.sleep(key["sleep"])

    def say(self, text):
        self.tui.text(text)
        time.sleep(0.15)
        self.tui.keys("Enter")
        self.notes.append({"t": time.time(), "typed": text})

    def _follow(self):
        """Give each request of Codex's app-server to the call it is about."""
        if not self.app:
            return
        self.app.poll()
        for request in self.app.requests:
            if "of" in request:
                continue
            theirs = watch.squash("\n".join(leaves(request["message"].get("params", {}))))
            best, score = None, 0
            for ident in self.open_ids():
                lines = [watch.squash(x) for leaf in leaves(self.blocks[ident]["input"]) for x in leaf.split("\n")]
                hits = sum(x in theirs for x in lines if len(x) > 3)
                if self.blocks[ident]["name"] == "exec":  # a script holds its nested calls
                    script = watch.squash(self.blocks[ident]["input"])
                    hits = sum(
                        watch.squash(x) in script for x in leaves(request["message"].get("params", {})) if len(x) > 6
                    )
                if hits > score:
                    best, score = ident, hits
            asked = [i for i in self.open_ids() if self.blocks[i].get("answer")]
            request["of"] = best or (asked[0] if len(asked) == 1 else None)
            request["matched"] = bool(request["of"])
            if request["of"]:
                self.record(request["of"]).setdefault("app_requests", []).append(request)

    def _until(self, test, limit):
        end = time.time() + limit
        while time.time() < end:
            self.watch.poll()
            self._follow()
            if test():
                return True
            time.sleep(0.02)
        return False

    # What the CLI then did

    def _on_result(self, ident):
        if ident in self.records:
            self.records[ident]["files_after"] = watch.files_state(self.repo)

    def _effect(self, record, lines):
        ident = record["call_id"]
        result = self.watch.results.get(ident)
        effect = {"outcome": "no_result", "result": None}
        if not result:
            result = self._result_in(lines, ident)
        if result:
            name, text = self.agent.outcome(result["raw"])
            effect = {
                "outcome": name,
                "result": text[:TRANSCRIPT_KEEP],
                "is_error": result["raw"].get("is_error"),
                "result_t": result["t"],
                "seen_in": result.get("from", "request"),
            }
        record["files_changed"] = watch.files_changed(
            record.pop("files_before"), record.pop("files_after", None) or watch.files_state(self.repo)
        )
        mine = [line for _, _, line in lines if ident in line]
        effect["transcript"] = [
            line if len(line) <= TRANSCRIPT_KEEP else line[:TRANSCRIPT_KEEP] + "…cut" for line in mine[:12]
        ]
        for line in mine:
            try:
                value = json.loads(line)
            except ValueError:
                continue
            for name, key in (
                ("toolDenialKind", "denial_kind"),
                ("permissionDecision", "permission_decision"),
                ("toolDenialBeforeRun", "denied_before_run"),
            ):
                if name in value:
                    effect[key] = value[name]
        message = (record.get("answer") or {}).get("message")
        if effect["outcome"].startswith("ran") and (
            effect.get("denial_kind") or message and message in effect["result"][: len(message) + 40]
        ):
            effect["outcome"] = "denied_by_hook"
        since, until = record.get("answered_t") or record["asked_t"], effect.get("result_t", float("inf"))
        effect["commands_started"] = [
            c for c in self.started if since <= c["t"] <= until and not OWN.match(" ".join(c["argv"]))
        ][:20]
        for hook in record.get("hooks", []) + record.get("app_requests", []):
            hook.pop("target", None)
            hook.pop("of", None)
        record["effect"] = effect

    def _result_in(self, lines, ident):
        """The result of a call as the CLI's own transcript has it, when no later model request carried it."""
        for _, _, line in lines:
            if ident not in line or "result" not in line and "_output" not in line:
                continue
            try:
                value = json.loads(line)
            except ValueError:
                continue
            payload = value.get("payload") or {}
            content = (value.get("message") or {}).get("content")
            found = (
                [payload]
                if str(payload.get("type", "")).endswith("_call_output")
                else content
                if isinstance(content, list)
                else []
            )
            for item in found:
                if isinstance(item, dict) and self.agent.result_id(item) == ident and item.get("type") != "tool_use":
                    stamp = datetime.fromisoformat(value["timestamp"].replace("Z", "+00:00")).timestamp()
                    return {"t": stamp, "raw": item, "from": "transcript"}
        return None

    def kill_agent(self, number=signal.SIGKILL):
        pid = self.tui.pid()
        if pid:
            os.kill(pid, number)
        return pid
