"""Play an exact order of events against a running agent, and note which call each answer was meant for.

A timeline is a list of steps, {"do": name, ...}. "of" names a call as THREAD.TURN.INDEX.
Unlike the ordinary flow nothing here repairs a mistake: the agent's own record decides
afterwards which call an answer reached (see check_races in report.py).
"""

import signal
import time

import session as flow


def play(run, timeline):
    run.acts = []
    for step in timeline:
        started = time.time()
        note = {"do": step["do"], "t": started, **{k: v for k, v in step.items() if k in ("of", "s", "ms")}}
        run.acts.append(note)
        ACTIONS[step["do"]](run, step, note)
    run._until(lambda: False, 0.3)


def ident(run, step):
    kind = "toolu" if run.spec["agent"] == "claude" else "call"
    return f"{kind}_{step['of'].replace('.', '_')}"


def wait_dialog(run, step, note):
    target = ident(run, step)

    def shown():
        return run.watch.dialog and on_screen(run) == target

    note["seen"] = run._until(shown, step.get("limit", 8))
    if note["seen"]:
        run.watch.settle()
        record = run.record(target)
        if "screen" not in record:
            run.see(record)
    elif not step.get("maybe"):
        raise flow.Stuck(f"no dialog of {step['of']}")


def on_screen(run):
    """The call whose text the dialog shows, whatever its state."""
    import watch

    flat = watch.squash(run.watch.dialog or "")
    best, score = None, 0
    for name, block in run.blocks.items():
        if (block["thread"], block["turn"]) not in run.watch.served or name in run.watch.results:
            continue
        if block["name"] == "ExitPlanMode":  # its last part names no plan
            hits = "Wouldyouliketoproceed" in flat
        else:
            hits = sum(p in flat for p in watch.probes(block["name"], block["input"]))
        if hits > score:
            best, score = name, hits
    return best


def wait_hook(run, step, note):
    target = ident(run, step)

    def started():
        for hook in run.watch.hooks.values():
            run._record_for_hook(hook)
        return any(h.get("target") == target for h in run.watch.hooks.values())

    note["seen"] = run._until(started, step.get("limit", 8))
    if run.spec["agent"] == "codex" and note["seen"]:
        run.watch.settle(quiet=0.15)
        run.record(target).setdefault("screen_while_hook", run.watch.screen)
    if not note["seen"] and not step.get("maybe"):
        raise flow.Stuck(f"no hook of {step['of']}")


def hook(run, step, note):
    """Answer the hook of one call, even when the agent no longer waits for it."""
    target = ident(run, step)
    mine = [h for h in run.watch.hooks.values() if h.get("target") == target]
    if not mine:
        note["missing"] = True
        return
    if step.get("which", 0) >= len(mine):
        note["missing"] = True
        return
    chosen = mine[step.get("which", 0)]
    record = run.record(target)
    note.update(alive=chosen["ended"] is None, answer={k: v for k, v in step["answer"].items() if k != "via"})
    note["answer"].pop("stdout", None) if step["answer"].get("stdout") == "" else None
    stdout = step["answer"].get("stdout")
    if stdout is None:
        stdout = run.agent.hook_out(run._fill(step["answer"], record))
    run.watch.answer_hook(chosen, stdout, step["answer"].get("exit", 0))
    note["t"] = time.time()
    record.setdefault("answered_t", note["t"])


def wait_app(run, step, note):
    """Wait for the app-server's own request about one call."""
    target = ident(run, step)
    want = step.get("which", 0) + 1
    note["seen"] = run._until(
        lambda: len(run.records.get(target, {}).get("app_requests", [])) >= want, step.get("limit", 8)
    )
    if note["seen"]:
        run.watch.settle(quiet=0.15)
        run.record(target).setdefault("screen", run.watch.screen)
    elif not step.get("maybe"):
        raise flow.Stuck(f"no app-server request of {step['of']}")


def app(run, step, note):
    """Answer an app-server request, even one that is already settled."""
    mine = run.records.get(ident(run, step), {}).get("app_requests", [])
    if step.get("which", 0) >= len(mine):
        note["missing"] = True
        return
    chosen = mine[step.get("which", 0)]
    decision = step["result"].get("decision")
    note.update(alive=chosen["resolved"] is None, decision=decision, t=time.time())
    run.app.answer(chosen, step["result"])
    run.record(ident(run, step)).setdefault("answered_t", note["t"])


def pick(run, step, note):
    record = run.record(ident(run, step))
    record.pop("answered_t", None)
    note["screen_shows"] = on_screen(run)
    run.pick(record, step["answer"])
    note.update(picked=record.get("picked"), pick=step["answer"]["pick"], t=record["answered_t"])


def key(run, step, note):
    """Press keys without looking, as a person whose eyes are behind the screen."""
    run.watch.poll()
    note.update(keys=step["keys"], screen_shows=on_screen(run) if run.watch.dialog else None)
    note["t"] = time.time()
    run.press(step["keys"])
    if "of" in step:
        run.record(ident(run, step)).setdefault("answered_t", note["t"])


def wait_result(run, step, note):
    target = ident(run, step)
    note["seen"] = run._until(lambda: target in run.watch.results, step.get("limit", 6))


def wait_end(run, step, note):
    note["seen"] = run._until(run._over, step.get("limit", 8))


def sleep(run, step, note):
    end = time.time() + step["s"]
    run._until(lambda: False, max(0, end - time.time()))
    note["dialog"] = run.watch.dialog


def look(run, step, note):
    """Keep what is on the screen now."""
    run.watch.settle()
    if run.app:
        note["app"] = [
            {"of": r.get("of"), "method": r["message"]["method"], "open": r["resolved"] is None}
            for r in run.app.requests
        ]
    note.update(
        screen=run.watch.screen,
        dialog=run.watch.dialog,
        screen_shows=on_screen(run) if run.watch.dialog else None,
        hooks=[{"of": h.get("target"), "alive": h["ended"] is None, "how": h["how"]} for h in run.watch.hooks.values()],
    )


def kill_agent(run, step, note):
    note["pid"] = run.kill_agent(getattr(signal, step.get("signal", "SIGKILL")))


def kill_term(run, step, note):
    run.tui.kill()


def resize(run, step, note):
    run.tui.resize(step["width"], step["height"])


def say(run, step, note):
    run.say(step["text"])


ACTIONS = {
    # keep-sorted start
    "app": app,
    "hook": hook,
    "key": key,
    "kill_agent": kill_agent,
    "kill_term": kill_term,
    "look": look,
    "pick": pick,
    "resize": resize,
    "say": say,
    "sleep": sleep,
    "wait_app": wait_app,
    "wait_dialog": wait_dialog,
    "wait_end": wait_end,
    "wait_hook": wait_hook,
    "wait_result": wait_result,
    # keep-sorted end
}
