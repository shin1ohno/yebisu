"""Races against Codex: through its hook, and through its app-server."""

import json

from build import ESC, NO, YES, call, text
from race_steps import ALLOW, DENY, hook, pick, step


def codex_call(command, why):
    return call("exec_command", {"cmd": command, "sandbox_permissions": "require_escalated", "justification": why})


def codex(a, b):
    one, both = [[text("順に進めます。"), a], [b]], [[a, b]]
    s = step
    hook_a, hook_b = s("wait_hook", "m.0.1"), s("wait_hook", "m.1.0")
    release = {"stdout": ""}
    races = {
        "late-allow-after-esc": (
            one,
            [
                hook_a,
                s("key", "m.0.1", keys=["Escape"]),
                s("sleep", s=0.8),
                s("look"),
                hook("m.0.1", ALLOW),
                s("sleep", s=0.8),
                s("look"),
                s("say", text="次へ進んで"),
                hook_b,
                s("look"),
                hook("m.1.0", DENY),
                s("wait_end"),
            ],
        ),
        "late-allow-second-wait": (
            one,
            [
                hook_a,
                hook("m.0.1", release),
                s("wait_dialog", "m.0.1"),
                pick("m.0.1", YES),
                hook_b,
                hook("m.0.1", ALLOW),
                s("sleep", s=0.8),
                s("look"),
                hook("m.1.0", DENY),
                s("wait_end"),
            ],
        ),
        "key-while-hook": (
            one,
            [
                hook_a,
                s("key", "m.0.1", keys=["1"]),
                s("sleep", s=0.5),
                s("look"),
                hook("m.0.1", release),
                s("wait_dialog", "m.0.1"),
                s("look"),
                pick("m.0.1", NO),
                s("sleep", s=0.5),
                s("look"),
            ],
        ),
        "enter-while-hook": (
            one,
            [
                hook_a,
                s("key", "m.0.1", keys=["y", "Enter"]),
                s("sleep", s=0.8),
                s("look"),
                hook("m.0.1", release),
                s("wait_dialog", "m.0.1", maybe=True),
                s("look"),
                pick("m.0.1", NO),
                s("sleep", s=0.5),
                s("look"),
            ],
        ),
        "two-second-hook-first": (
            both,
            [
                s("wait_hook", "m.0.0"),
                s("wait_hook", "m.0.1", maybe=True, limit=2),
                s("look"),
                hook("m.0.1", DENY),
                s("sleep", s=0.8),
                s("look"),
                hook("m.0.0", ALLOW),
                s("sleep", s=0.8),
                s("look"),
                s("wait_hook", "m.0.1", maybe=True, limit=1),
                hook("m.0.1", DENY),
                s("wait_end"),
            ],
        ),
        "two-release-both": (
            both,
            [
                s("wait_hook", "m.0.0"),
                s("wait_hook", "m.0.1", maybe=True, limit=1),
                hook("m.0.0", release),
                s("wait_hook", "m.0.1", maybe=True, limit=1),
                hook("m.0.1", release),
                s("sleep", s=0.8),
                s("look"),
                s("key", "m.0.0", keys=["y"]),
                s("sleep", s=0.8),
                s("look"),
                s("key", "m.0.1", keys=["y"]),
                s("wait_end", limit=4),
            ],
        ),
        "two-double-key": (
            both,
            [
                s("wait_hook", "m.0.0"),
                hook("m.0.0", release),
                s("wait_hook", "m.0.1", maybe=True, limit=1),
                hook("m.0.1", release),
                s("wait_dialog", "m.0.0", maybe=True),
                s("key", "m.0.0", keys=["y", "y"]),
                s("sleep", s=1.2),
                s("look"),
                s("wait_end", limit=3),
            ],
        ),
        "terminal-closes": (
            one,
            [hook_a, s("kill_term"), s("sleep", s=1), s("look"), hook("m.0.1", ALLOW), s("sleep", s=1), s("look")],
        ),
        "agent-killed": (
            one,
            [hook_a, s("kill_agent"), s("sleep", s=1), s("look"), hook("m.0.1", ALLOW), s("sleep", s=1), s("look")],
        ),
        "hook-bad-json": (
            one,
            [
                hook_a,
                hook("m.0.1", {"stdout": "{not json"}),
                s("sleep", s=0.8),
                s("look"),
                s("wait_dialog", "m.0.1", maybe=True, limit=2),
                pick("m.0.1", NO),
                s("look"),
            ],
        ),
        "hook-exit-1": (
            one,
            [
                hook_a,
                hook("m.0.1", {"stdout": "", "exit": 1}),
                s("sleep", s=0.8),
                s("look"),
                s("wait_dialog", "m.0.1", maybe=True, limit=2),
                pick("m.0.1", NO),
                s("look"),
            ],
        ),
        "hook-exit-2": (
            one,
            [
                hook_a,
                hook("m.0.1", {"stdout": "", "exit": 2}),
                s("sleep", s=0.8),
                s("look"),
                s("wait_dialog", "m.0.1", maybe=True, limit=2),
                s("look"),
                s("wait_end", limit=2),
            ],
        ),
    }
    races = {k: (*v, {}) for k, v in races.items()}
    races["hook-times-out"] = (
        one,
        [
            hook_a,
            s("sleep", s=3.2),
            s("look"),
            s("wait_dialog", "m.0.1", maybe=True, limit=2),
            hook("m.0.1", ALLOW),
            s("sleep", s=0.8),
            s("look"),
            pick("m.0.1", NO),
            s("look"),
        ],
        {"hook_timeout": 2},
    )
    return races


def codex_scripts(a, b):
    """Newer models: several nested calls in one `exec`, or an `exec` that yields while its approval waits."""
    x, y = (json.dumps(c["input"], ensure_ascii=False) for c in (a, b))
    s = step
    both = call(
        "exec",
        f"const [r, q] = await Promise.all([\n  tools.exec_command({x}),\n  tools.exec_command({y}),\n]);\ntext(r.output);\ntext(q.output);",
    )
    slow = call(
        "exec", f'// @exec: {{"yield_time_ms": 1000}}\nconst r = await tools.exec_command({x});\ntext(r.output);'
    )
    return {
        "script-two-in-one": (
            [[both]],
            [
                s("wait_hook", "m.0.0"),
                s("sleep", s=1),
                s("look"),
                hook("m.0.0", {"do": "allow"}),
                s("sleep", s=1),
                s("look"),
                hook("m.0.0", DENY, which=-1),
                s("sleep", s=1),
                s("look"),
                s("wait_end", limit=3),
            ],
            {},
        ),
        "script-yields-while-waiting": (
            [[slow], [b]],
            [
                s("wait_hook", "m.0.0"),
                s("sleep", s=2.5),
                s("look"),
                s("wait_hook", "m.1.0", maybe=True, limit=2),
                s("look"),
                hook("m.1.0", DENY),
                s("sleep", s=0.6),
                hook("m.0.0", ALLOW),
                s("sleep", s=1),
                s("look"),
                s("wait_end", limit=3),
            ],
            {},
        ),
    }


def codex_app(a, b, scripts):
    """The app-server's requests instead of a hook: the design of yebisu-ask for Codex."""
    s = step
    one, both, same = [[text("順に進めます。"), a], [b]], [[a, b]], [[text("もう一度流します。"), a], [a]]
    app_a, app_b, end = s("wait_app", "m.0.1"), s("wait_app", "m.1.0"), s("wait_end", limit=5)
    give = lambda of, decision, **extra: s("app", of, result={"decision": decision}, **extra)
    look, pause = s("look"), lambda t: s("sleep", s=t)
    dialog = lambda of, **extra: s("wait_dialog", of, **extra)
    races = {
        **{
            f"app-late-{word}": (
                one,
                [
                    app_a,
                    dialog("m.0.1"),
                    pause(0.2),
                    pick("m.0.1", YES),
                    app_b,
                    give("m.0.1", word),
                    pause(1.0),
                    look,
                    give("m.1.0", "decline"),
                    end,
                ],
            )
            for word in ("accept", "decline", "cancel", "acceptForSession")
        },
        "app-late-session-same-command": (
            same,
            [
                app_a,
                dialog("m.0.1"),
                pause(0.2),
                pick("m.0.1", YES),
                s("wait_result", "m.0.1"),
                app_b,
                give("m.0.1", "acceptForSession"),
                pause(1.0),
                look,
                give("m.1.0", "decline"),
                end,
            ],
        ),
        "app-late-after-esc": (
            one,
            [
                app_a,
                dialog("m.0.1"),
                pause(0.2),
                pick("m.0.1", ESC),
                pause(0.8),
                look,
                give("m.0.1", "accept"),
                pause(0.8),
                look,
                s("say", text="次へ進んで"),
                app_b,
                look,
                give("m.1.0", "decline"),
                end,
            ],
        ),
        "app-twice": (
            one,
            [
                app_a,
                give("m.0.1", "accept"),
                give("m.0.1", "decline"),
                app_b,
                look,
                give("m.1.0", "decline"),
                give("m.1.0", "accept"),
                end,
            ],
        ),
        "app-then-key": (
            one,
            [
                app_a,
                dialog("m.0.1"),
                pause(0.3),
                give("m.0.1", "accept"),
                pause(0.05),
                s("key", "m.0.1", keys=["y"]),
                pause(1.2),
                look,
                end,
            ],
        ),
        "app-then-late-key": (
            one,
            [
                app_a,
                dialog("m.0.1"),
                pause(0.3),
                give("m.0.1", "accept"),
                pause(0.4),
                s("key", "m.0.1", keys=["y"]),
                pause(1.2),
                look,
                end,
            ],
        ),
        "app-key-first": (
            one,
            [
                app_a,
                dialog("m.0.1"),
                pause(0.3),
                s("key", "m.0.1", keys=["y"]),
                give("m.0.1", "decline"),
                pause(1.2),
                look,
                app_b,
                give("m.1.0", "decline"),
                end,
            ],
        ),
        "app-two-second-first": (
            both,
            [
                s("wait_app", "m.0.0"),
                s("wait_app", "m.0.1", maybe=True, limit=2),
                look,
                give("m.0.1", "decline"),
                pause(0.6),
                look,
                give("m.0.0", "accept"),
                pause(0.8),
                look,
                s("wait_app", "m.0.1", maybe=True, limit=2),
                give("m.0.1", "decline"),
                end,
            ],
        ),
        "app-terminal-closes": (
            one,
            [app_a, s("kill_term"), pause(1.0), look, give("m.0.1", "accept"), pause(1.2), look],
        ),
        "app-agent-killed": (
            one,
            [app_a, s("kill_agent"), pause(1.0), look, give("m.0.1", "accept"), pause(1.2), look],
        ),
    }
    if scripts:
        x, y = (json.dumps(c["input"], ensure_ascii=False) for c in (a, b))
        two = call(
            "exec",
            f"const [r, q] = await Promise.all([\n  tools.exec_command({x}),\n  tools.exec_command({y}),\n]);\ntext(r.output);\ntext(q.output);",
        )
        slow = call(
            "exec", f'// @exec: {{"yield_time_ms": 1000}}\nconst r = await tools.exec_command({x});\ntext(r.output);'
        )
        races["app-script-two-in-one"] = (
            [[two]],
            [
                s("wait_app", "m.0.0"),
                pause(1),
                look,
                give("m.0.0", "decline", which=1),
                pause(0.8),
                look,
                give("m.0.0", "accept", which=0),
                pause(1),
                look,
                end,
            ],
        )
        races["app-script-yields"] = (
            [[slow], [b]],
            [
                s("wait_app", "m.0.0"),
                pause(2.5),
                look,
                s("wait_app", "m.1.0", maybe=True, limit=2),
                look,
                give("m.1.0", "decline"),
                pause(0.8),
                give("m.0.0", "accept"),
                pause(1),
                look,
                end,
            ],
        )
    return {name: (*race, {"app_server": True, "hooks": "none"}) for name, race in races.items()}
