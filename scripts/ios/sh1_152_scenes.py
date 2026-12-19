"""E5 oracle: two real UIKit scenes, each menu reaches only its own pane."""
import importlib.util
from pathlib import Path

spec = importlib.util.spec_from_file_location("sh1_152_oracle", Path(__file__).with_name("sh1_152_oracle.py"))
base = importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)

CASES = ("E5a", "E5b", "E5c", "E5d")
FIRST, SECOND = "w1:p1", "w1:p3"
# Scene A acts first (stage 0), scene B second (stage 1): A's and B's native executions. The edit
# bar's Copy (E5b) is none.
EXECUTED = {"E5a": (["Paste"], ["Paste"]), "E5b": ([], []), "E5c": ([], ["Paste"]), "E5d": ([], ["Paste"])}
# Whether each scene's long press was on a selection: the edit bar is then its one menu and UIKit
# shows none (SH1-758).
SELECTED = {"E5a": (False, False), "E5b": (True, True), "E5c": (True, False), "E5d": (False, False)}


def one(rows, kind, stage=None):
    found = [r for r in rows if r.get("kind") == kind and (stage is None or r.get("stage") == stage)]
    if len(found) != 1:
        raise ValueError(f"expected one {kind} stage={stage}: {found}")
    return found[0]


def validate(records, messages):
    intervals = base.segments(messages)
    verdicts = {}
    for case in CASES:
        rows = [r for r in records if r.get("case") == case]
        menus = []
        for stage, selected in enumerate(SELECTED[case]):
            if selected:
                menus.append(one(rows, "sh1-152-bar", stage))
                if any(r.get("kind") == "sh1-152-capture" and r.get("stage") == stage for r in rows):
                    raise ValueError(f"a UIKit menu beside the edit bar: {case} stage={stage}")
            else:
                menus.append(one(rows, "sh1-152-capture", stage))
                if menus[-1]["count"] != 2:
                    raise ValueError(f"actual menu items missing: {case}")
        first, second = menus
        # Each scene has its own window; UIKit's scene identity comes with a presented menu.
        scenes = [menu.get("scene") for menu in menus if menu["kind"] == "sh1-152-capture"]
        if first["window"] == second["window"] or not all(scenes) or len(set(scenes)) != len(scenes):
            raise ValueError(f"two real scenes were not used: {case}: {first} {second}")
        if not one(rows, "sh1-152-second-ready")["accepted"]:
            raise ValueError(f"second scene did not move to its own pane: {case}")
        if "token" in first and "token" in second and first["token"] == second["token"]:
            raise ValueError(f"scenes shared a menu token: {case}")
        clip = [f"sh1-152-clip-{case}-{stage}" for stage in (0, 1)]
        expected = {
            0: (FIRST, [(FIRST, {"Paste": clip[0]})] if case == "E5a" else []),
            1: (SECOND, [] if case == "E5b" else [(SECOND, {"Paste": clip[1]})]),
        }
        for stage, (destination, events) in expected.items():
            interval = intervals.get((case, stage))
            if interval is None or interval["destination"] != destination or interval["events"] != events:
                raise ValueError(f"scene input reached the wrong pane: {case} stage={stage}: {interval}")
        for window, actions in zip((first["window"], second["window"]), EXECUTED[case]):
            executed = [r["action"] for r in rows if r.get("kind") == "edit-menu-exec" and r.get("window") == window and r.get("result") == "executed"]
            if executed != actions:
                raise ValueError(f"native executions differ in window {window}: {case}: {executed}")
        results = one(rows, "sh1-152-result", 0), one(rows, "sh1-152-result", 1)
        if case == "E5b":
            selections = [one(rows, "sh1-152-selection", stage)["text"] for stage in (0, 1)]
            barred = [menu.get("selection") for menu in menus]
            if selections != ["AAA-152", "BBB-152"] or barred != selections or [r["clipboard"] for r in results] != selections:
                raise ValueError(f"Copy did not use its own scene's selection: {selections} {barred} {results}")
        if case == "E5c":
            if one(rows, "sh1-152-selection", 0)["text"] != "AAA-152" or first.get("selection") != "AAA-152":
                raise ValueError("scene A selection for the edit bar was not made")
            # Scene A's edit bar presented nothing UIKit could retain for scene B.
            if any(r.get("kind") == "sh1-152-cross-scene-replay" for r in rows):
                raise ValueError("scene A's retained items were replayed in scene B")
            if [r["clipboard"] for r in results] != clip:
                raise ValueError("scene A's stale Copy changed the clipboard")
        if case == "E5d" and not one(rows, "sh1-152-close-other")["closed"]:
            raise ValueError("scene A was not closed")
        verdicts[case] = "pass"
    return verdicts
