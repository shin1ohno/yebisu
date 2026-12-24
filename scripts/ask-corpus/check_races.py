"""Which answers reached a call they were not meant for? Judged from what the CLI then did.

Usage: check_races.py RUNS_DIR...     Prints one line per suspicious call, then a table per version.
"""

import collections
import sys

from outcomes import ALLOWED, REFUSED, sessions

DECIDED = {**{name: "allow" for name in ALLOWED}, **{name: "deny" for name in REFUSED}}
MEANING = {
    "yes": "allow",
    "always": "allow",
    "yes_msg": "allow",
    "ask": "allow",
    "keys": "allow",
    "no": "deny",
    "no_msg": "deny",
    "esc": "deny",
}


def meant(act):
    """allow, deny, or None for an answer that decides nothing."""
    if act["do"] == "pick":
        return MEANING.get(act.get("pick"))
    if act["do"] == "hook":
        return (act.get("answer") or {}).get("do")
    if act["do"] == "app":
        return {"accept": "allow", "acceptForSession": "allow", "decline": "deny", "cancel": "deny"}.get(
            act.get("decision")
        )
    if act["do"] == "key":
        keys = act.get("keys") or []
        return "deny" if "Escape" in keys else "allow" if keys and keys[0] in ("1", "y") else None
    return None


def judge(records, summary):
    """[(call id, verdict, detail)] of one race."""
    acts, out = summary.get("acts") or [], []
    name = lambda ident: ident.split("_", 1)[1].replace("_", ".")
    for record in records:
        call, effect = name(record["call_id"]), record["effect"]
        got = DECIDED.get(effect["outcome"])
        aimed = [a for a in acts if a.get("of") == call and meant(a) and not a.get("missing")]
        before = [a for a in aimed if a["t"] <= effect.get("result_t", float("inf")) + 0.05]
        if got is None:
            verdict = "open" if not aimed else "undecided"
        elif not before:
            others = [
                a
                for a in acts
                if a.get("of") and a.get("of") != call and meant(a) and a["t"] <= effect.get("result_t", 0)
            ]
            cause = others[-1] if others else {}
            stale = any((a.get("answer") or {}).get("interrupt") and a.get("of") != call for a in acts)
            verdict = (
                "WRONG_BY_STALE_HOOK"
                if got == "deny" and stale
                else "cancelled_with_sibling"
                if got == "deny" and cause and meant(cause) == "deny"
                else "rule"
                if "always" in summary["session"]
                else "WRONG"
            )
        elif (
            got == "deny"
            and "deny" not in {meant(a) for a in aimed}
            and any((a.get("answer") or {}).get("interrupt") and a.get("of") != call for a in acts)
        ):
            verdict = "WRONG_BY_STALE_HOOK"
        elif got in {meant(a) for a in before}:
            verdict = "ok"
        else:
            verdict = "WRONG"
        wrong = [
            a
            for a in acts
            if a["do"] in ("key", "pick")
            and meant(a) == got
            and a.get("screen_shows") == record["call_id"]
            and a.get("of") != call
        ]
        if not wrong:  # the dialog opened between the look and the key
            wrong = [
                a
                for a in acts
                if a["do"] == "key"
                and meant(a) == got
                and a.get("of") != call
                and -0.6 < a["t"] - effect.get("result_t", 0) < 0
            ]
        if verdict == "WRONG" and wrong:
            verdict = "WRONG_BY_KEY"
        out.append(
            (
                call,
                verdict,
                f"{effect['outcome']} aimed={[(a['do'], meant(a), a.get('alive')) for a in aimed]}"
                + (f" key meant for {wrong[0]['of']}" if wrong else ""),
            )
        )
    return out


def main():
    table = collections.defaultdict(collections.Counter)
    for _, summary, _, records in sessions(sys.argv[1:]):
        for call, verdict, detail in judge(records, summary):
            table[(summary["agent"], summary["version"])][verdict] += 1
            if verdict.startswith("WRONG"):
                print(verdict, summary["session"], call, detail)
    for key, counts in sorted(table.items()):
        print(*key, dict(counts))


if __name__ == "__main__":
    main()
