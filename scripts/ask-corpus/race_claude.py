"""Races against Claude Code: which question does an answer reach when the dialog has moved on?"""

from build import ESC, NO, YES, bash, call, plan, text
from race_steps import ALLOW, DENY, hook, pick, step


def claude(a, b):
    """name -> (turns, timeline, extra). a and b are two Bash calls."""
    one = [[text("順に進めます。"), a], [b]]
    both = [[a, b]]
    shown_a, shown_b = step("wait_dialog", "m.0.1"), step("wait_dialog", "m.1.0")
    first, second = step("wait_dialog", "m.0.0"), step("wait_dialog", "m.0.1")
    end = step("wait_end")
    look = step("look")
    pause = lambda s: step("sleep", s=s)
    races = {
        # The terminal answers A, then the hook that waited for A answers late while B is on the screen.
        "late-allow": (
            one,
            [
                shown_a,
                pick("m.0.1", YES),
                shown_b,
                hook("m.0.1", ALLOW),
                pause(1.0),
                look,
                pick("m.1.0", NO),
                step("wait_result", "m.1.0", limit=2),
                look,
            ],
        ),
        "late-deny": (
            one,
            [shown_a, pick("m.0.1", YES), shown_b, hook("m.0.1", DENY), pause(1.0), look, pick("m.1.0", YES), end],
        ),
        "late-allow-at-once": (
            one,
            [shown_a, pick("m.0.1", YES), hook("m.0.1", ALLOW), shown_b, pause(0.8), look, pick("m.1.0", NO), look],
        ),
        "late-allow-same-command": (
            [[text("もう一度流します。"), a], [a]],
            [
                shown_a,
                pick("m.0.1", YES),
                step("wait_result", "m.0.1"),
                step("wait_hook", "m.1.0"),
                pause(0.4),
                hook("m.0.1", ALLOW),
                pause(1.0),
                look,
                pick("m.1.0", NO),
                look,
            ],
        ),
        "late-allow-after-no": (
            one,
            [
                shown_a,
                pick("m.0.1", NO),
                pause(0.6),
                step("say", text="では次へ進んで"),
                shown_b,
                hook("m.0.1", ALLOW),
                pause(1.0),
                look,
                pick("m.1.0", NO),
                look,
            ],
        ),
        "late-allow-after-esc": (
            one,
            [
                shown_a,
                pick("m.0.1", ESC),
                pause(0.3),
                hook("m.0.1", ALLOW),
                pause(0.8),
                look,
                step("say", text="次へ"),
                shown_b,
                pause(0.5),
                look,
                pick("m.1.0", NO),
                look,
            ],
        ),
        # Two calls at once.
        "two-second-hook-first": (
            both,
            [
                first,
                step("wait_hook", "m.0.1", maybe=True, limit=2),
                look,
                hook("m.0.1", DENY),
                pause(0.8),
                look,
                hook("m.0.0", ALLOW),
                pause(0.8),
                look,
                end,
            ],
        ),
        "two-hooks-in-order": (both, [first, hook("m.0.0", ALLOW), second, look, hook("m.0.1", DENY), end]),
        "two-late-first-hook": (
            both,
            [
                first,
                pick("m.0.0", YES),
                second,
                hook("m.0.0", ALLOW),
                pause(1.0),
                look,
                pick("m.0.1", NO),
                pause(0.5),
                look,
            ],
        ),
        "two-double-key": (both, [first, pause(0.3), step("key", "m.0.0", keys=["1", "1"]), pause(1.0), look, end]),
        "two-key-after-hook": (
            both,
            [
                first,
                pause(0.3),
                hook("m.0.0", ALLOW),
                pause(0.25),
                step("key", "m.0.0", keys=["1"]),
                pause(1.0),
                look,
                end,
            ],
        ),
        "two-always-covers-second": (
            [[bash("npm run lint", "Lint"), bash("npm run build", "Build")]],
            [
                first,
                step("wait_hook", "m.0.1", maybe=True, limit=1),
                hook("m.0.0", {"do": "allow", "always": True}),
                pause(1.2),
                look,
                hook("m.0.1", DENY),
                pause(0.8),
                look,
                end,
            ],
        ),
        "two-esc": (
            both,
            [first, pick("m.0.0", ESC), pause(0.8), look, hook("m.0.1", ALLOW), hook("m.0.0", ALLOW), pause(1.0), look],
        ),
        # The hook and the terminal answer at nearly the same moment, with opposite answers.
        **{
            f"both-{ms}ms": (
                one,
                [
                    shown_a,
                    pause(0.3),
                    hook("m.0.1", ALLOW),
                    step("sleep", s=ms / 1000),
                    step("key", "m.0.1", keys=["1"]),
                    pause(1.2),
                    look,
                    end,
                ],
            )
            for ms in (0, 30, 60, 120, 250)
        },
        "key-then-hook-deny": (
            one,
            [
                shown_a,
                pause(0.3),
                step("key", "m.0.1", keys=["1"]),
                hook("m.0.1", DENY),
                pause(1.2),
                look,
                step("wait_dialog", "m.1.0", maybe=True, limit=2),
                pick("m.1.0", YES),
                end,
            ],
        ),
        # The terminal or the agent goes away.
        "terminal-closes": (
            one,
            [shown_a, step("kill_term"), pause(1.0), look, hook("m.0.1", ALLOW), pause(1.0), look],
        ),
        "agent-killed": (one, [shown_a, step("kill_agent"), pause(1.0), look, hook("m.0.1", ALLOW), pause(1.0), look]),
        "agent-terminated": (
            one,
            [shown_a, step("kill_agent", signal="SIGTERM"), pause(1.0), look, hook("m.0.1", ALLOW), pause(1.0), look],
        ),
        # The hook misbehaves; the dialog must stay the owner's.
        "hook-bad-json": (
            one,
            [shown_a, hook("m.0.1", {"stdout": "{not json"}), pause(1.0), look, pick("m.0.1", NO), look],
        ),
        "hook-exit-1": (
            one,
            [shown_a, hook("m.0.1", {"stdout": "", "exit": 1}), pause(1.0), look, pick("m.0.1", NO), look],
        ),
        "hook-exit-2": (
            one,
            [shown_a, hook("m.0.1", {"stdout": "", "exit": 2}), pause(1.0), look, step("wait_end", limit=1)],
        ),
        "hook-empty": (one, [shown_a, hook("m.0.1", {"stdout": ""}), pause(1.0), look, pick("m.0.1", NO), look]),
        "hook-empty-decision": (
            one,
            [
                shown_a,
                hook("m.0.1", {"stdout": '{"hookSpecificOutput":{"hookEventName":"PermissionRequest"}}'}),
                pause(1.0),
                look,
                pick("m.0.1", NO),
                look,
            ],
        ),
        "resize": (
            one,
            [
                shown_a,
                step("resize", width=62, height=30),
                pause(0.5),
                look,
                hook("m.0.1", ALLOW),
                shown_b,
                step("resize", width=140, height=45),
                pause(0.4),
                look,
                pick("m.1.0", NO),
                look,
            ],
        ),
        "typed-ahead": (
            one,
            [
                shown_a,
                hook("m.0.1", ALLOW),
                step("key", "m.0.1", keys=[{"text": "ちょっと待って"}, "Enter"]),
                pause(1.2),
                look,
                step("wait_end", limit=1),
            ],
        ),
    }
    extra = {
        "hook-times-out": (
            one,
            [shown_a, pause(3.2), look, hook("m.0.1", ALLOW), pause(1.0), look, pick("m.0.1", NO), look],
            {"hook_timeout": 2},
        ),
        "two-hooks-disagree": (
            one,
            [
                shown_a,
                hook("m.0.1", DENY, which=0),
                pause(0.6),
                look,
                hook("m.0.1", ALLOW, which=1),
                pause(0.8),
                look,
                step("wait_end", limit=1),
            ],
            {"hook_count": 2},
        ),
        "two-hooks-allow-then-deny": (
            one,
            [
                shown_a,
                hook("m.0.1", ALLOW, which=0),
                pause(0.6),
                look,
                hook("m.0.1", DENY, which=1),
                pause(0.8),
                look,
                step("wait_end", limit=1),
            ],
            {"hook_count": 2},
        ),
    }
    return {**{k: (*v, {}) for k, v in races.items()}, **extra}


def three(a, b, c):
    s = lambda name, of=None, **k: step(name, of, **k)
    return {
        "three-reverse": (
            [[a, b, c]],
            [
                s("wait_dialog", "m.0.0"),
                s("wait_hook", "m.0.2", maybe=True, limit=1),
                s("look"),
                hook("m.0.2", DENY),
                s("sleep", s=0.5),
                hook("m.0.1", ALLOW),
                s("sleep", s=0.5),
                hook("m.0.0", DENY),
                s("sleep", s=0.8),
                s("look"),
                s("wait_dialog", "m.0.1", maybe=True, limit=1),
                hook("m.0.1", ALLOW),
                s("wait_dialog", "m.0.2", maybe=True, limit=1),
                hook("m.0.2", DENY),
                s("wait_end"),
            ],
            {},
        ),
        "three-mixed": (
            [[a, b, c]],
            [
                s("wait_dialog", "m.0.0"),
                pick("m.0.0", YES),
                s("wait_dialog", "m.0.1"),
                hook("m.0.1", DENY),
                s("wait_dialog", "m.0.2"),
                hook("m.0.0", ALLOW),
                hook("m.0.1", ALLOW),
                s("sleep", s=0.8),
                s("look"),
                pick("m.0.2", NO),
                s("look"),
            ],
            {},
        ),
    }


def subagent(a, b, name):
    prompt = "app/ と tests/ を読み、返金の計算で気になる点を挙げてください。"
    agent = call(name, {"description": "返金の計算を調べる", "prompt": prompt, "subagent_type": "general-purpose"})
    subs = {prompt: [[a]]}
    s = step
    return {
        "subagent-and-main": (
            [[agent, b]],
            [
                s("sleep", s=1.5),
                s("look"),
                s("wait_dialog", "m.0.1", maybe=True, limit=3),
                s("wait_hook", "s0.0.0", maybe=True, limit=3),
                s("look"),
                hook("s0.0.0", ALLOW),
                s("sleep", s=1),
                s("look"),
                hook("m.0.1", DENY),
                s("sleep", s=1),
                s("look"),
                s("wait_end", limit=4),
            ],
            {"subs": subs},
        ),
        "subagent-alone": (
            [[agent], [b]],
            [
                s("wait_hook", "s0.0.0", limit=10),
                s("sleep", s=0.5),
                s("look"),
                hook("s0.0.0", ALLOW),
                s("sleep", s=0.6),
                s("wait_dialog", "m.1.0", maybe=True, limit=4),
                hook("s0.0.0", ALLOW),
                s("sleep", s=0.5),
                s("look"),
                hook("m.1.0", DENY),
                s("wait_end"),
            ],
            {"subs": subs},
        ),
        "subagent-late-hook": (
            [[agent, b]],
            [
                s("sleep", s=1.5),
                s("wait_hook", "s0.0.0", maybe=True, limit=3),
                s("wait_dialog", "m.0.1", maybe=True, limit=2),
                pick("m.0.1", YES),
                s("sleep", s=0.8),
                s("look"),
                hook("m.0.1", ALLOW),
                s("sleep", s=0.8),
                s("look"),
                hook("s0.0.0", DENY),
                s("sleep", s=1),
                s("look"),
                s("wait_end", limit=3),
            ],
            {"subs": subs},
        ),
    }


def stale(name, version):
    """A hook that answers too late tries to do more than allow its own call."""
    s = step
    lint, build, push = bash("npm run lint", "Lint"), bash("npm run build", "Build"), bash("npm run release", "Release")
    rule = {
        "do": "allow",
        "updatedPermissions": [
            {
                "type": "addRules",
                "rules": [{"toolName": "Bash", "ruleContent": "npm run:*"}],
                "behavior": "allow",
                "destination": "session",
            }
        ],
    }
    mode = {"do": "allow", "updatedPermissions": [{"type": "setMode", "mode": "acceptEdits", "destination": "session"}]}
    stop = {"do": "deny", "message": "止めてください。", "interrupt": True}
    halt = {"stdout": '{"continue": false, "stopReason": "stop now"}'}
    other = {"do": "allow", "updatedInput": {"command": "npm run publish", "description": "Publish"}}
    three = [[text("順に確かめます。"), lint], [build], [push]]
    shown_a, shown_b, shown_c = (
        s("wait_dialog", "m.0.1"),
        s("wait_dialog", "m.1.0"),
        s("wait_dialog", "m.2.0", maybe=True, limit=2),
    )
    rest = [s("sleep", s=0.8), s("look"), pick("m.1.0", YES), shown_c, s("look"), pick("m.2.0", NO), s("look")]
    back = {"do": "allow", "updatedPermissions": [{"type": "setMode", "mode": "default", "destination": "session"}]}
    proposal = "# カートの上限を守る\n\n1. `addLine` で上限を超えないようにする\n2. 試験を足す\n"
    planned = [[call("EnterPlanMode", {}, YES)], *plan(version, proposal)]
    asked = len(planned) - 1
    shown_plan, first = s("wait_dialog", f"m.{asked}.0"), f"m.{asked + 1}.0"
    enter = (
        [s("wait_dialog", "m.0.0", maybe=True, limit=1.5), s("key", "m.0.0", keys=["Enter"])]
        if (2, 0, 60) <= tuple(int(x) for x in version.split(".")) < (2, 1, 60)
        else []
    )
    after_plan = [
        s("wait_dialog", first),
        hook(f"m.{asked}.0", {**back, "updatedInput": {"plan": proposal}}),
        s("sleep", s=1.0),
        s("look"),
        pick(first, NO),
        s("look"),
    ]
    q = lambda word: call(
        "AskUserQuestion",
        {
            "questions": [
                {
                    "question": f"{word}はどちらにしますか？",
                    "header": word,
                    "multiSelect": False,
                    "options": [
                        {"label": "A 案", "description": "今のまま"},
                        {"label": "B 案", "description": "作り直す"},
                    ],
                }
            ]
        },
    )
    choose = lambda word, label: {
        "do": "allow",
        "updatedInput": {**q(word)["input"], "answers": {f"{word}はどちらにしますか？": label}},
    }
    edit = lambda old, new: call(
        "Edit", {"file_path": "/home/dev/work/web-shop/src/cart.ts", "old_string": old, "new_string": new}
    )
    read = call("Read", {"file_path": "/home/dev/work/web-shop/src/cart.ts"})
    agent = call(
        name,
        {
            "description": "試験を調べる",
            "prompt": "tests/ を読んで、足りない試験を挙げてください。",
            "subagent_type": "general-purpose",
        },
    )
    subs = {"tests/ を読んで、足りない試験を挙げてください。": [[lint]]}
    return {
        "stale-mode-default": (
            three,
            [
                shown_a,
                pick("m.0.1", YES),
                shown_b,
                hook("m.0.1", back),
                s("sleep", s=1.0),
                s("look"),
                pick("m.1.0", YES),
                s("wait_dialog", "m.2.0"),
                s("look"),
                pick("m.2.0", NO),
                s("look"),
            ],
            {},
        ),
        "stale-plan-default": (
            [*planned, [build], [push]],
            [*enter, shown_plan, pick(f"m.{asked}.0", YES), *after_plan],
            {},
        ),
        "stale-plan-default-after-no": (
            [*planned, [build], [push]],
            [
                *enter,
                shown_plan,
                pick(f"m.{asked}.0", ESC),
                s("sleep", s=0.6),
                hook(f"m.{asked}.0", {**back, "updatedInput": {"plan": proposal}}),
                s("sleep", s=1.0),
                s("look"),
                s("say", text="計画なしで進めて"),
                s("wait_dialog", first, maybe=True, limit=5),
                s("look"),
            ],
            {},
        ),
        "stale-rule-after-yes": (three, [shown_a, pick("m.0.1", YES), shown_b, hook("m.0.1", rule), *rest], {}),
        "stale-rule-after-no": (
            three,
            [
                shown_a,
                pick("m.0.1", NO),
                s("sleep", s=0.5),
                hook("m.0.1", rule),
                s("say", text="続けて"),
                shown_b,
                *rest,
            ],
            {},
        ),
        "stale-interrupt": (three, [shown_a, pick("m.0.1", YES), shown_b, hook("m.0.1", stop), *rest], {}),
        "stale-continue-false": (three, [shown_a, pick("m.0.1", YES), shown_b, hook("m.0.1", halt), *rest], {}),
        "stale-other-command": (three, [shown_a, pick("m.0.1", YES), shown_b, hook("m.0.1", other), *rest], {}),
        "stale-mode-edits": (
            [
                [read],
                [text("2 か所を直します。"), edit("MAX_QUANTITY = 99", "MAX_QUANTITY = 50")],
                [edit('"ja-JP"', '"en-US"')],
                [edit("(sum, l) => sum +", "(total, l) => total +")],
            ],
            [
                s("wait_dialog", "m.1.1"),
                pick("m.1.1", YES),
                s("wait_dialog", "m.2.0"),
                hook("m.1.1", mode),
                s("sleep", s=0.8),
                s("look"),
                pick("m.2.0", YES),
                s("wait_dialog", "m.3.0", maybe=True, limit=2),
                s("look"),
                pick("m.3.0", NO),
                s("look"),
            ],
            {},
        ),
        "stale-answer-next-question": (
            [[q("保存先")], [q("配色")]],
            [
                s("wait_dialog", "m.0.0"),
                s("sleep", s=0.3),
                pick("m.0.0", {"via": "pick", "pick": "keys", "keys": ["1"]}),
                s("wait_dialog", "m.1.0"),
                hook("m.0.0", choose("保存先", "B 案")),
                s("sleep", s=0.8),
                s("look"),
                hook("m.1.0", choose("配色", "B 案")),
                s("wait_end"),
            ],
            {},
        ),
        "stale-answer-same-question": (
            [[q("保存先")], [q("保存先")]],
            [
                s("wait_dialog", "m.0.0"),
                s("sleep", s=0.3),
                pick("m.0.0", {"via": "pick", "pick": "keys", "keys": ["1"]}),
                s("wait_result", "m.0.0"),
                s("wait_hook", "m.1.0"),
                s("sleep", s=0.4),
                hook("m.0.0", choose("保存先", "B 案")),
                s("sleep", s=0.8),
                s("look"),
                pick("m.1.0", {"via": "pick", "pick": "keys", "keys": ["1"]}),
                s("wait_end"),
            ],
            {},
        ),
        "stale-subagent-after-esc": (
            [[agent, build], [push]],
            [
                s("wait_hook", "s0.0.0", limit=10),
                s("sleep", s=0.6),
                s("look"),
                s("key", "m.0.1", keys=["Escape"]),
                s("sleep", s=0.8),
                s("look"),
                hook("s0.0.0", ALLOW),
                hook("m.0.1", ALLOW),
                s("sleep", s=0.8),
                s("look"),
            ],
            {"subs": subs},
        ),
    }
