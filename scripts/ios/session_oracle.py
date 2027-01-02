"""Judge one run of the guided device session in the Simulator (session-check.py).

Two witnesses are compared. The test (SmokeQA+DeviceSession.swift) printed where the session stood at each step:
`qa.state.check`, the card's place and the rows drawn beside it, and the keys it struck. The session's own record
(events.jsonl, results.json; docs/device-session.md) says what yebisu and its practice host saw. A step names the
last event the record had (`seq`), so each step has a place in it.

Every question is one line: PASS, FAIL, or NOT SHOWN when the run did not come far enough to tell. Only PASS is
good. A PASS says that the session works under UIKit in a Simulator and nothing about a real keyboard, a real
input method or any item of the device checks (SCOPE).
"""
from collections import Counter
from dataclasses import dataclass, field
import json
from pathlib import Path

MARK = "DEVICE_SESSION_STEP "
SCOPE = ("Simulator results prove nothing about a real input method or a real hardware keyboard. "
         "No item of the device checks changes its state because of this run.")
PROMPT = "h1/p1 $"
# The gestures whose keys the test struck as the card says, from the first to the last.
TYPED = ("keys.printf", "keys.text", "keys.cat", "keys.escape")
# The rows that the question of a gesture is about.
LOOKS_AT = {
    "keys.printf": lambda row: "printf" in row or row in ("M1-once", PROMPT),
    "keys.text": lambda row: "fresh" in row,
    "keys.cat": lambda row: row in ("neko", PROMPT),
    "keys.escape": lambda row: "NORMAL" in row or "INSERT" in row,
}
# Two places may share an edge.
SLACK = 1.0


@dataclass
class Run:
    """What one run left behind."""
    steps: list = field(default_factory=list)
    events: list = field(default_factory=list)
    results: dict = field(default_factory=dict)
    sessions: int = 0
    # The gestures of the shipped catalog, in order.
    catalog: list = field(default_factory=list)
    commit: str = ""
    # ingest.py on the results: its exit status, what it said, and whether it wrote anything.
    ingest: tuple = (None, "", False)


def steps(stdout):
    """The steps in the output of xcodebuild; a line that was cut is left out."""
    found = []
    for line in stdout.splitlines():
        at = line.find(MARK)
        if at < 0:
            continue
        try:
            record = json.loads(line[at + len(MARK):])
        except ValueError:
            continue
        if isinstance(record, dict) and isinstance(record.get("step"), str):
            found.append(record)
    return found


def events(text):
    """The record's events; a last line without its end was still being written."""
    lines = text.split("\n")
    return [json.loads(line) for line in lines[:-1] if line.strip()]


def catalog(root):
    """The ids of the gestures of the iPad's session, in its order. One whose claims are all for another device is not
    shown there."""
    directory = Path(root) / "crates/yebisu-check/catalog"
    sessions = json.loads((directory / "index.json").read_text(encoding="utf-8"))["sessions"]
    stages = next(one["stages"] for one in sessions if one["for"] == "ipad")
    return [gesture["id"] for stage in stages
            for gesture in json.loads((directory / f"{stage}.json").read_text(encoding="utf-8"))["gestures"]
            if any("ipad" in claim.get("for", ["ipad"]) for claim in gesture["claims"])]


# What the two witnesses say.

def check(step):
    return (step or {}).get("check") or {}


def named(run, name):
    """The last step of this name, or None."""
    return next((step for step in reversed(run.steps) if step["step"] == name), None)


def between(run, first, last):
    """The events from the step `first` to the step `last`; None when the run has not both. A step names the last
    event of the last frame, so what came right before `last` may stand behind it: the step after it ends this."""
    start, end = named(run, first), named(run, last)
    if check(start).get("seq") is None or check(end).get("seq") is None:
        return None
    later = [check(step)["seq"] for step in run.steps[run.steps.index(end):] if check(step).get("seq") is not None]
    return [event for event in run.events if check(start)["seq"] < event["seq"] <= later[min(1, len(later) - 1)]]


def turn(run, gesture):
    """The events of the last time the hand had its turn in `gesture`: a gesture begins anew for each."""
    begun = [at for at, event in enumerate(run.events) if event["k"] == "gesture"]
    mine = [at for at in begun if run.events[at]["id"] == gesture]
    if not mine:
        return []
    end = next((at for at in begun if at > mine[-1]), len(run.events))
    return run.events[mine[-1]:end]


def struck(run, gesture):
    """The keys the test struck in `gesture`. They stand with the step after them."""
    return [key for step in run.steps if step["step"].startswith(gesture + "-") for key in step.get("keys") or []]


# What `typeText` brings in the software keyboard's way, because `typeKey` does not bring these keys to the app.
SOFTWARE = "typed-"
# XCUITest brings Escape to the app in neither way, so its absence says nothing about yebisu.
OUT_OF_REACH = "typed-escape"


def plain(chord):
    """A key's name without Shift: what is printed on it may be called by either name."""
    base = chord.removeprefix("shift-")
    return {"(": "9", ")": "0", "?": "/"}.get(base, base.lower())


def spelled(keys):
    """Struck keys as the text and the named keys that a host gets for them."""
    names = (key.removeprefix(SOFTWARE) for key in keys)
    return "".join(" " if key == "space" else key if len(key) == 1 else f"<{key}>" for key in names)


def received(found):
    """What the practice host got, spelled the same way, and where."""
    text, places = [], set()
    for event in found:
        if event["k"] != "received":
            continue
        places.add("{host}/{pane}".format(**event["at"]))
        what = event["what"]
        if "text" in what:
            text.append({"\n": "<enter>", "\r": "<enter>", "\x1b": "<escape>"}.get(what["text"], what["text"]))
        elif "key" in what:
            if what["key"]["phase"] != "up":
                text.append(spelled([what["key"]["chord"]]))
        else:
            text.append(f"<{next(iter(what), 'nothing')}>")
    return "".join(text), places


def overlap(card, top, bottom):
    """How many points of the rows from top to bottom lie under the card."""
    return min(card[1] + card[3], bottom) - max(card[1], top)


def responder(step):
    return ((step or {}).get("input_mode") or {}).get("text_first_responder")


# The questions. Each answers (True, False or None for "not shown", what was seen).

def start_page(run):
    step = named(run, "start")
    if step is None:
        return None, "the test did not come to the start page"
    page = check(step)
    return page.get("page") == "start" and page.get("ready") is True, f"page {page.get('page')}, ready {page.get('ready')}"


def first_stage(run):
    found = {event["name"]: event for event in turn(run, "start.build") if event["k"] == "auto"}
    if not found:
        return (None if not run.events else False), "no automatic check gave a result"
    said = ", ".join(f"{name} {'ok' if one['ok'] else 'refused'} ({one['detail']})" for name, one in sorted(found.items()))
    claims = [claim for claim in run.results.get("claims", []) if claim["gesture"] == "start.build"]
    decided = bool(claims) and all(claim["status"] in ("pass", "fail") for claim in claims)
    # A Simulator is no device, so `device` has to refuse it; `build` has to know the commit that was built.
    right = (found.get("build", {}).get("ok") is True and found["build"]["detail"] == run.commit
             and found.get("device", {}).get("ok") is False and len(found["device"]["detail"]) > len(" · "))
    return right and decided, said + ("" if decided else "; its claims have no result")


def card_drawn(run):
    bad, seen = [], 0
    for step in run.steps:
        page, view = check(step), step.get("viewport")
        if page.get("page") not in ("setup", "step"):
            continue
        seen += 1
        card = page.get("card")
        if not card or min(card[2:]) <= 0:
            bad.append(f"{step['step']}: no card")
        elif view and (min(card[:2]) < 0 or card[0] + card[2] > view[0] + SLACK or card[1] + card[3] > view[1] + SLACK):
            bad.append(f"{step['step']}: card {card} leaves the window {view}")
    if not seen:
        return None, "no step with a card"
    return not bad, "; ".join(bad[:4]) or f"{seen} steps, each with the card inside the window"


def card_hides_nothing(run):
    bad, looked = [], Counter()
    for step in run.steps:
        page = check(step)
        card, gesture = page.get("card"), page.get("gesture")
        if page.get("page") != "step" or not card:
            continue
        parts = [("the cursor", page["cursor"][1], page["cursor"][1] + page["cursor"][3])] if page.get("cursor") else []
        wanted = LOOKS_AT.get(gesture, lambda row: False)
        rows = [(f"the row {text!r}", top, bottom) for text, top, bottom in page.get("rows") or [] if wanted(text)]
        mode = step.get("input_mode") or {}
        if mode.get("marked"):
            painted = [event for event in run.events if event["k"] == "candidate" and event.get("painted")
                       and event["seq"] <= (page.get("seq") or 0)]
            if painted:
                place = painted[-1]["painted"]
                rows.append(("the clause as the record has it painted", place["y"], place["y"] + place["h"]))
        looked[gesture] += len(rows)
        bad += [f"{step['step']}: the card {card} lies over {what} ({top:.0f} to {bottom:.0f})"
                for what, top, bottom in parts + rows if overlap(card, top, bottom) > SLACK]
    unseen = [gesture for gesture in TYPED if not looked[gesture]]
    if bad:
        return False, "; ".join(bad[:4])
    if unseen:
        return None, f"nothing that the question is about was drawn in {', '.join(unseen)}"
    return True, f"clear of the cursor and of {sum(looked.values())} painted rows and clauses"


def card_keeps_input(run):
    names = [f"keys.printf-card-{part}" for part in ("before", "pill", "after")]
    found = [named(run, name) for name in names]
    while_pressed = between(run, names[0], names[-1])
    if None in found or while_pressed is None:
        return None, "the card's own buttons were not pressed"
    lost = [f"{step['step']}: the terminal's text view is not first responder ({responder(step)})"
            for step in found if responder(step) is not True]
    # A touch on the card says so. Of the focus the record has nothing when all is well.
    answers, after, answered = 0, [], False
    for event in run.events:
        # The next gesture opens its host anew, and the focus moves with it.
        answered = (answered or event["k"] == "answer") and event["k"] != "gesture"
        answers += event["k"] == "answer"
        after += [event] * answered
    lost += [f"event {event['seq']}: {event['k']}" for event in while_pressed
             if event["k"] == "focus" or event["k"] == "touch" and event.get("on") != "card"]
    lost += [f"event {event['seq']}: after an answer nothing takes text" for event in after
             if event["k"] == "focus" and not event["takes_text"]]
    return not lost, "; ".join(lost[:4]) or f"first responder before, during and after; {answers} answers took nothing either"


def hardware_keys(run):
    bad, good = [], []
    for gesture in TYPED:
        every = struck(run, gesture)
        if not every:
            return None, f"no key was struck in {gesture}"
        keys = [plain(key) for key in every if not key.startswith(SOFTWARE)]
        software = {key.removeprefix(SOFTWARE) for key in every if key.startswith(SOFTWARE)}
        found = [event for event in turn(run, gesture) if event["k"] == "key"]
        for phase in ("down", "up"):
            seen = [plain(event["chord"]) for event in found if event["phase"] == phase and event["origin"] == "hardware"]
            if seen != keys:
                at = next((at for at, pair in enumerate(zip(keys, seen)) if pair[0] != pair[1]), min(len(keys), len(seen)))
                bad.append(f"{gesture}: {len(keys)} keys struck, {len(seen)} {phase} from hardware; the first other one is "
                           f"{at + 1}: struck {keys[at:at + 1]}, recorded {seen[at:at + 1]}")
        others = Counter(f"{event['phase']} from {event['origin']}" for event in found
                         if event["phase"] == "repeat" or event["origin"] != "hardware" and event["chord"] not in software)
        if others:
            bad.append(f"{gesture}: also {dict(others)}")
        good.append(f"{gesture} {len(keys)}")
    return not bad, "; ".join(bad) or f"each key once down and once up, from hardware: {', '.join(good)}"


def practice_host(run):
    bad = []
    for gesture in TYPED:
        keys = struck(run, gesture)
        if not keys:
            return None, f"no key was struck in {gesture}"
        got, places = received(turn(run, gesture))
        # An Xcode that does bring it is as right.
        if got not in (spelled(keys), spelled(key for key in keys if key != OUT_OF_REACH)):
            bad.append(f"{gesture}: struck {spelled(keys)!r}, received {got!r}")
        if places - {"h1/p1"}:
            bad.append(f"{gesture}: received at {sorted(places)}")
    lost = [gesture for gesture in TYPED if OUT_OF_REACH in struck(run, gesture)
            and "<escape>" not in received(turn(run, gesture))[0]]
    seen = f"h1/p1 received what was struck in {', '.join(TYPED)}"
    return not bad, "; ".join(bad) or seen + (f"; Escape never came in {', '.join(lost)}, as XCUITest has no way to send it"
                                              if lost else "")


def rotation(run):
    before, wide, after = (named(run, f"rotation-{part}") for part in ("before", "landscape", "after"))
    found = between(run, "rotation-before", "rotation-after")
    if None in (before, wide, after) or found is None:
        return None, "the iPad was not turned"
    sizes = [step.get("viewport") or [0, 0] for step in (before, wide, after)]
    if not (sizes[0][0] < sizes[0][1] and sizes[1][0] > sizes[1][1]):
        return None, f"the Simulator did not turn: {sizes}"
    shapes = [event["width"] > event["height"] for event in found if event["k"] == "geometry"]
    told = True in shapes and shapes[-1] is False
    return told and sizes[2] == sizes[0], f"windows {sizes}; the record has {len(shapes)} sizes, wide and upright again: {told}"


def home_screen(run):
    found = between(run, "home-before", "home-after")
    if found is None:
        return None, "the test did not come back from the Home Screen"
    phases = [event["phase"] for event in found if event["k"] == "lifecycle"]
    there = "background" in phases and phases[-1] == "active" and phases.index("background") < len(phases) - 1
    launched = [event["pid"] for event in found if event["k"] == "launch"]
    return there and not launched, f"lifecycle {phases}" + (f"; started again as {launched}" if launched else "")


def next_gesture(run):
    begin = named(run, "keys.arrow_held-begin")
    if named(run, "home-after") is None or begin is None:
        return None, "no gesture came after the rotation and the Home Screen"
    found = turn(run, "keys.arrow_held")
    phases = [event["phase"] for event in found
              if event["k"] == "key" and event["chord"] == "up" and event["origin"] == "hardware"]
    got, places = received(found)
    right = check(begin).get("turn") == "open" and phases == ["down", "up"] and got == "<up>" and places == {"h1/p1"}
    return right, f"its turn is {check(begin).get('turn')}; the arrow key was {phases}, h1 received {got!r}"


def relaunch(run):
    before, start, after = (named(run, f"relaunch-{part}") for part in ("before", "start", "after"))
    if before is None or start is None:
        return None, "the app was not started again"
    launches = [event for event in run.events if event["k"] == "launch"]
    pids = [event["pid"] for event in launches]
    # The test replaced a process whose animations XCTest had miscounted.
    fresh = sum(1 for step in run.steps if step["step"].startswith("fresh-") and step["step"].endswith("-start"))
    mine = next((event for event in launches if event["seq"] > (check(before).get("seq") or 0)), None)
    gesture = check(before).get("gesture")
    offered = check(start).get("page") == "start" and check(start).get("unfinished") is True
    same = check(after).get("page") == "setup" and check(after).get("gesture") == gesture
    later = mine is not None and any(
        event["k"] == "gesture" and event["id"] != gesture and event["seq"] > mine["seq"] for event in run.events)
    right = len(pids) == len(set(pids)) == 2 + fresh and offered and same and later and run.sessions == 1
    return right, (f"processes {pids} in {run.sessions} session(s); to go on was offered: {offered}; it went on at {gesture}: "
                   f"{same}; gestures after it: {later}")


def whole_session(run):
    if not run.results:
        return None, "no results.json"
    claims = run.results.get("claims", [])
    missing = [gesture for gesture in run.catalog
               if not any(claim["gesture"] == gesture and claim["attempt"] > 0 for claim in claims)]
    broken = sorted({f"{check(step)['gesture']}: {check(step).get('why')}" for step in run.steps if check(step).get("turn") == "broken"})
    right = run.results.get("finished") is True and not missing and not broken and bool(run.catalog)
    return right, (f"finished {run.results.get('finished')}, {len(run.catalog) - len(missing)} of {len(run.catalog)} gestures"
                   + (f"; not reached: {', '.join(missing)}" if missing else "")
                   + (f"; not arranged: {'; '.join(broken)}" if broken else ""))


def environment(run):
    build = run.results.get("build")
    if not build:
        return None, "no results.json"
    right = build.get("environment") == "simulator" and build.get("commit") == run.commit
    return right, f"{build.get('environment')}, {build.get('model')}, iPadOS {build.get('os')}, commit {str(build.get('commit'))[:12]}"


def ingest_refuses(run):
    status, said, wrote = run.ingest
    if status is None:
        return None, "ingest.py had nothing to read"
    return status != 0 and "prove nothing about a device" in said and not wrote, f"exit {status}: {said.strip()[:200]}"


def whole_record(run):
    if not run.events:
        return None, "no events.jsonl"
    numbers = [event["seq"] for event in run.events]
    gaps = [number for before, number in zip([0] + numbers, numbers) if number != before + 1]
    back = [event["seq"] for before, event in zip(run.events, run.events[1:]) if event["ms"] < before["ms"]]
    lost = sum(event["count"] for event in run.events if event["k"] == "lost")
    stalls = [event["took"] for event in run.events if event["k"] == "stall"]
    return not (gaps or back or lost), (f"{len(numbers)} events, gaps at {gaps[:3]}, clock back at {back[:3]}, {lost} lost; "
                                        f"{len(stalls)} stalls, the longest {max(stalls, default=0)} ms")


def japanese(run):
    step = named(run, "japanese")
    if step is None:
        return None, "the stage for Japanese input was not reached"
    if not step.get("composes"):
        return True, "nothing composed in this Simulator, so the gestures were closed as not possible"
    bad, good = [], []
    for done in [step["step"].removesuffix("-confirmed") for step in run.steps if step["step"].endswith("-confirmed")]:
        found = turn(run, done)
        marks = sum(event["k"] == "mark" for event in found)
        asked = [event for event in found if event["k"] == "candidate"]
        given = "".join(event["text"] for event in found if event["k"] == "commit" and event["accepted"])
        got, _ = received(found)
        # A Return that confirms nothing is a key of its own (ime.pane_switch).
        if not marks or not given or got.replace("<enter>", "") != given:
            bad.append(f"{done}: {marks} marks, committed {given!r}, received {got!r}")
        good.append(f"{done} {marks} marks, {len(asked)} questions about the clause")
    if not good:
        return None, "a letter composed, but no gesture was confirmed"
    return not bad, "; ".join(bad) or "; ".join(dict.fromkeys(good))


QUESTIONS = (
    ("the app reaches the start page", start_page),
    ("the automatic checks of the first stage give results", first_stage),
    ("the card is drawn", card_drawn),
    ("the card hides nothing the gesture looks at", card_hides_nothing),
    ("a tap on the card leaves the text input to the terminal", card_keeps_input),
    ("struck keys are recorded as hardware keys, down and up", hardware_keys),
    ("struck keys arrive at the practice host", practice_host),
    ("rotation is recorded", rotation),
    ("the Home Screen is recorded", home_screen),
    ("the next gesture works after both", next_gesture),
    ("a relaunch in the middle continues", relaunch),
    ("the session goes on to its end", whole_session),
    ("the Simulator's own Japanese input is recorded", japanese),
    ("the record is whole", whole_record),
    ("results.json names the Simulator", environment),
    ("ingest.py refuses the results", ingest_refuses),
)


def verdict(run):
    """[(question, "PASS", "FAIL" or "NOT SHOWN", what was seen)]. A witness without its usual shape fails its
    question and no other."""
    lines = []
    for question, answer in QUESTIONS:
        try:
            right, seen = answer(run)
        except (KeyError, TypeError, ValueError, IndexError, AttributeError) as error:
            right, seen = False, f"unreadable evidence ({type(error).__name__}: {error})"
        lines.append((question, {True: "PASS", False: "FAIL", None: "NOT SHOWN"}[right], seen))
    return lines


def claims(results):
    """One line per attempt for whoever repairs the session: how its claims ended, and why one is wrong."""
    attempts = {}
    for claim in results.get("claims", []):
        attempts.setdefault((claim["gesture"], claim["attempt"]), []).append(claim)
    lines = []
    for (gesture, attempt), found in attempts.items():
        tally = ", ".join(f"{count} {status}" for status, count in sorted(Counter(claim["status"] for claim in found).items()))
        why = dict.fromkeys(f"{claim['say']}: {claim.get('why', '')}" for claim in found if claim["status"] == "fail")
        lines.append(f"{gesture} #{attempt}: {tally}" + "".join(f"\n    {line}" for line in why))
    return lines
