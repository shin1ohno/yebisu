#!/usr/bin/env python3
"""The state of every observation, from the inventory, the proofs, the session
catalog and the session results.

    python3 scripts/device_check/status.py                   # counts
    python3 scripts/device_check/status.py --json FILE       # one record per item
    python3 scripts/device_check/status.py --page FILE       # the same for the public page, redacted
    python3 scripts/device_check/status.py --section dc-ssh/ # the rows of one section, as a table

States
  proven      a machine proves the exact wording: evidence, a deliberate break
              that failed it, and a reviewer who agreed
  passed      the session saw it on a device
  failed      the session saw the opposite on a device
  session     the session asks for it; no result yet
  automatic   the app checks it alone during the session; no result yet
  host        needs the disposable host; no result yet
  planned     needs a hand or the device, but no gesture asks for it yet
  to_prove    a machine can prove it, but the proof or its break is missing
  decision    the wording is out of date; the owner decides
  retired     a later document or an owner decision left nothing to observe
  open        nobody has decided yet what can prove it
"""
import argparse
import json
import re
import sys
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import breaks  # noqa: E402
import inventory  # noqa: E402
import mac_checks  # noqa: E402

ROOT = inventory.ROOT
PROOFS = ROOT / "device-check" / "proofs"
EVIDENCE = ROOT / "device-check" / "evidence"
RESULTS = ROOT / "device-check" / "results"
CATALOG = ROOT / "crates" / "yebisu-check" / "catalog"
STATES = ("proven", "passed", "failed", "session", "automatic", "host", "planned", "to_prove", "decision", "retired", "open")
# What only a real device can show, and the platform it shows it for. A result
# from anywhere else is ignored, and a Mac says nothing about an iPad.
DEVICE = {"device": "ipad", "mac": "mac"}
HANDS = {"hand", "eye", "device_auto", "real_host"}
MACHINE = ("machine_now", "machine_new")
WAITING = {"hand": "session", "eye": "session", "device_auto": "automatic", "real_host": "host"}

# Names that must not leave the repository's own documents, and what replaces them.
REDACTIONS = (
    # No \b: Japanese letters count as word characters, so a name next to one has no boundary.
    (re.compile(r"/Users/[A-Za-z0-9._-]+"), "~"),
    (re.compile(r"/home/[A-Za-z0-9._-]+"), "~"),
    (re.compile(r"~/ManagedProjects/[^\s`'\"]*tools/just"), "just"),
    (re.compile(r"[A-Za-z0-9_]+@(?:[A-Za-z0-9-]+\.)+(?:local|home)(?![A-Za-z0-9])"), "user@host"),
    (re.compile(r"[A-Za-z0-9_]+@\d{1,3}(?:\.\d{1,3}){3}(?!\d)"), "user@address"),
    (re.compile(r"(?:[A-Za-z0-9-]+\.)*home\.local"), "host"),
    (re.compile(r"(?<![\d.])(?!127\.0\.0\.1(?!\d))\d{1,3}(?:\.\d{1,3}){3}(?!\d)"), "address"),
    (re.compile(r"(?:pro-dev|work-pro)"), "host"),
    (re.compile(r"AL9567565U"), "TEAM"),
    (re.compile(r"[0-9A-Fa-f]{8}-(?:[0-9A-Fa-f]{4}-){3}[0-9A-Fa-f]{12}"), "ID"),
    (re.compile(r"com\.shin1ohno\.yebisu"), "the app's bundle identifier"),
    (re.compile(r"shin1ohno"), "owner"),
)
FORBIDDEN = re.compile(
    r"shin1ohno|home\.local|AL9567565U|pro-dev|work-pro|/Users/|/home/"
    r"|(?<![\d.])(?!127\.0\.0\.1(?!\d))\d{1,3}(?:\.\d{1,3}){3}(?!\d)|[0-9A-Fa-f]{8}-(?:[0-9A-Fa-f]{4}-){3}")


class StatusError(Exception):
    pass


def redact(text):
    for pattern, replacement in REDACTIONS:
        text = pattern.sub(replacement, text)
    return text


def evidence(folder=EVIDENCE, broken=breaks.BREAKS):
    """The machine evidence by item. What a record claims is checked against the
    list of breaks: each of them must be about the item and must be caught by a
    test that the evidence names."""
    known, found = {one["id"]: one for one in breaks.load(broken)}, {}
    for path in sorted(folder.glob("*.json")):
        for record in json.loads(path.read_text(encoding="utf-8"))["records"]:
            item, names = record["item"], {one["name"] for one in record["evidence"]}
            if item in found:
                raise StatusError(f"{item} has evidence twice")
            if not record.get("breaks"):
                raise StatusError(f"{item} has evidence but no break")
            for name in record["breaks"]:
                if item not in known.get(name, {}).get("items", []):
                    raise StatusError(f"break {name} does not exist or is not about {item}")
                if not names & set(known[name]["tests"]):
                    raise StatusError(f"no evidence of {item} is a test that break {name} must fail")
            found[item] = {"evidence": record["evidence"], "break": ", ".join(record["breaks"]),
                           "review": record.get("review", {}), "break_result": record.get("break_result", {})}
    return found


def join(proofs, machine):
    """The proof records with their machine evidence. What needs a hand, an eye
    or a real host gets none, however good the test is (rule 1)."""
    for item, found in machine.items():
        route = proofs.get(item, {}).get("route")
        if route not in MACHINE:
            raise StatusError(f"{item} has machine evidence, but its route is {route}")
        proofs[item] = {**proofs[item], **found}
    return proofs


def records(folder=PROOFS):
    """Proof records by item."""
    found = {}
    for path in sorted(folder.glob("*.json")):
        for record in json.loads(path.read_text(encoding="utf-8"))["records"]:
            if record["item"] in found:
                raise StatusError(f"{record['item']} has two proof records")
            found[record["item"]] = record
    return found


def sessions(folder=RESULTS):
    """Session results, oldest first, without those that prove nothing."""
    found = [json.loads(path.read_text(encoding="utf-8")) for path in sorted(folder.glob("*.json"))]
    return [one for one in found if one["build"]["environment"] in DEVICE]


def latest(found):
    """Each item's result by platform. The newest one counts, but one that says
    nothing (the item was skipped or not seen) takes no pass or failure back."""
    results = {}
    for session in found:
        platform = DEVICE[session["build"]["environment"]]
        for result in session["items"]:
            known = results.setdefault(result["item"], {})
            decided = platform in known and known[platform]["status"] in ("pass", "fail")
            if result["status"] in ("pass", "fail") or not decided:
                known[platform] = {**result, "date": session["date"], "build": session["build"]}
    return results


def gestures_of(catalog=CATALOG):
    """Every gesture in the order of the session. `index.json` names the stages,
    each in a file of its own; a file it leaves out would be asked by nobody."""
    stages = json.loads((catalog / "index.json").read_text(encoding="utf-8"))["stages"]
    files = {path.stem for path in catalog.glob("*.json")} - {"index"}
    if files != set(stages) or len(files) != len(stages):
        raise StatusError(f"the catalog's index and its files differ: {sorted(files ^ set(stages)) or stages}")
    return [gesture for stage in stages
            for gesture in json.loads((catalog / f"{stage}.json").read_text(encoding="utf-8"))["gestures"]]


def notes(check):
    """Whether a check, or one inside it, only writes a value down."""
    return check["check"] == "noted" or any(notes(inner) for inner in check.get("checks", []))


def only_records(gestures, known):
    """What `noted` alone settles is an item of the kind `record`: a value that was
    written down says nothing about whether it is right. Whether the checks beside a
    note judge anything is for the crate's own test (tests/rules.rs)."""
    for gesture in gestures:
        for claim in gesture["claims"]:
            if claim["checks"] and all(notes(check) for check in claim["checks"]):
                for item in claim["items"]:
                    if known.get(item, {}).get("kind") != "record":
                        raise StatusError(f"{gesture['id']}: {item} asks for more than a record")


def asked(catalog=CATALOG, mac=(*mac_checks.ITEMS, *mac_checks.OWNERS_MAC)):
    """The gestures that settle each item, and what the Mac settles when the
    results are collected."""
    found = {item: [mac_checks.GESTURE] for item in mac}
    for gesture in gestures_of(catalog):
        for claim in gesture["claims"]:
            for item in claim["items"]:
                found.setdefault(item, [])
                if gesture["id"] not in found[item]:
                    found[item].append(gesture["id"])
    return found


def proven(record):
    """Evidence, a break that failed it, and a reviewer's agreement."""
    return (record["route"] in MACHINE and bool(record.get("evidence"))
            and record.get("review", {}).get("agree") is True
            and record.get("break_result", {}).get("killed") is True)


def follow(item, proofs):
    """The item that `same_as` ends at."""
    seen = {item}
    while proofs.get(item, {}).get("route") == "same_as":
        item = proofs[item]["same_as"]
        if item in seen:
            raise StatusError(f"same_as of {item} runs in a circle")
        seen.add(item)
    return item


def seen_on(item, target, platforms, results):
    """(standing, the result to show): `fail` on any platform the item is about,
    `pass` only when each of them passed, else None."""
    found = [(results.get(item) or results.get(target) or {}).get(platform) for platform in platforms]
    for result in found:
        if result and result["status"] == "fail":
            return "failed", result
    if found and all(result and result["status"] == "pass" for result in found):
        return "passed", found[-1]
    return None, next((result for result in found if result), None)


def state(item, proofs, gestures, results, platforms=("ipad",)):
    """(state, gesture ids, result) of one item. `results` is by item, then by
    platform."""
    target = follow(item, proofs)
    record = proofs.get(target)
    ids = gestures.get(item) or gestures.get(target) or []
    standing, latest = seen_on(item, target, platforms, results)
    if standing:
        return standing, ids, latest
    if record is None:
        return ("session" if ids else "open"), ids, latest
    if proven(record):
        return "proven", ids, latest
    if record["route"] in ("decision", "retired"):
        return record["route"], ids, latest
    if record["route"] in MACHINE:
        return "to_prove", ids, latest
    if ids:
        return WAITING[record["route"]], ids, latest
    return ("host" if record["route"] == "real_host" else "planned"), ids, latest


def sections(gestures, known):
    """What the checks that read the record back are about, by the item they settle:
    `keyboard:s156/` passes on the sequences that one session had, and its item is
    about each of them."""
    found = {}
    for gesture in gestures:
        for claim in gesture["claims"]:
            names = [check["name"].partition(":")[2].split(",") for check in claim["checks"] if check["check"] == "auto"]
            about = [one for of in names if all(one and any(named(one, item) for item in known) for one in of) for one in of]
            for item in claim["items"] if about else []:
                found[item] = list(dict.fromkeys([*found.get(item, []), *about]))
    return found


def named(one, item):
    """The same rule as `review::names` in yebisu-check."""
    return item == one or one.endswith((".", "-", "/")) and item.startswith(one)


# Without a result of its own; what a machine proves or nobody has to see needs none.
UNSETTLED = {"session", "automatic", "host", "planned", "open"}


def complete(merged, about):
    """What is about a whole section says so of the items its session had. What the Mac
    or another session settles may still be missing: then it waits with them."""
    states = {item["id"]: item["state"] for item in merged}
    for item in merged:
        of = about.get(item["id"])
        if not of or item["state"] != "passed":
            continue
        open_ones = [name for name in states if name != item["id"] and name not in about
                     and any(named(one, name) for one in of)
                     and states[name] in UNSETTLED]
        if open_ones:
            item["state"] = "automatic"
            item["why"] = f"no result yet for {', '.join(open_ones[:3])}" + (f" and {len(open_ones) - 3} more" if len(open_ones) > 3 else "")
    return merged


def section(merged, prefix):
    """The rows of one section with their result, for a comment or a document."""
    rows = ["| Item | Result | Date | Where |", "|---|---|---|---|"]
    for item in merged:
        if item["id"].startswith(prefix):
            result = item["result"] or {}
            build = result.get("build", {})
            where = f"{build['model']} {build['os']} {build['commit'][:7]}" if build else ""
            rows.append(f"| {item['id']} | {result.get('status', item['state'])} | {result.get('date', '')[:10]} | {where} |")
    if len(rows) == 2:
        raise StatusError(f"no item begins with {prefix}")
    return "\n".join(rows)


def merge(catalog=CATALOG):
    parts = inventory.load()
    known = inventory.items(parts)
    proofs, gestures = join(records(), evidence()), asked(catalog)
    for name in [*proofs, *gestures]:
        if name not in known:
            raise StatusError(f"{name} is not in the inventory")
    only_records(gestures_of(catalog), known)
    results = latest(sessions())
    merged = []
    for part in parts:
        steps = {step["step_id"]: step for step in part["steps"]}
        for item in part["items"]:
            name = item["id"]
            now, ids, result = state(name, proofs, gestures, results, item["platforms"])
            record = proofs.get(name, {})
            source = proofs.get(follow(name, proofs), {})
            step = steps[item["step_id"]]
            merged.append({
                "id": name, "step": item["step_id"], "section": step["section"],
                "file": part["file"], "line": step["line_start"],
                "ja": item["ja"], "quote": item["quote"], "expected": item["expected"],
                "topics": item["topics"], "conditions": item["conditions"], "kind": item["kind"],
                "platforms": item["platforms"], "state": now, "gestures": ids,
                "why": record.get("why", ""), "same_as": record.get("same_as"),
                "evidence": source.get("evidence", []) if now in ("proven", "to_prove") else [],
                "broken_by": source.get("break", "") if now == "proven" else "",
                "decide": record.get("decide", ""), "result": result})
    import scopes  # It reads the proofs through this module.
    about = {name: about for name, (about, _) in scopes.ABOUT.items()}
    return complete(merged, {**sections(gestures_of(catalog), known), **about})


def recorded(result):
    """What a session wrote down for the item: never a bare pass, or a lost first
    key would read as good."""
    values = [f"{note['name']}: {note['value'] if isinstance(note['value'], str) else json.dumps(note['value'], ensure_ascii=False)}"
              for note in (result or {}).get("notes", [])]
    return f"recorded: {', '.join(values)}" if values else ""


def page(merged):
    """Short keys and no names: what the public page loads."""
    rows = []
    for item in merged:
        quote = item["quote"] if isinstance(item["quote"], str) else " … ".join(item["quote"])
        row = {"i": item["id"], "p": item["step"], "s": item["state"], "j": item["ja"],
               "q": re.sub(r"\s+", " ", quote), "f": f"{item['file']}:{item['line']}",
               "h": item["section"].lstrip("# "), "t": item["topics"]}
        for key, value in (
                ("g", item["gestures"]), ("a", item["same_as"]), ("d", item["decide"]),
                ("b", item["broken_by"]),
                ("e", [f"{one['name']} — {one['shows']}" for one in item["evidence"]]),
                ("w", item["why"] if item["state"] not in ("proven",) else ""),
                ("r", item["result"] and f"{item['result']['date'][:10]} {item['result']['build']['model']} "
                                         f"{item['result']['build']['os']} {item['result']['build']['commit'][:7]}"),
                ("n", recorded(item["result"]))):
            if value:
                row[key] = value
        rows.append(json.loads(redact(json.dumps(row, ensure_ascii=False))))
    text = "[\n" + ",\n".join(json.dumps(row, ensure_ascii=False) for row in rows) + "\n]\n"
    leak = FORBIDDEN.search(text)
    if leak:
        raise StatusError(f"the page would show {text[max(0, leak.start() - 40):leak.end() + 40]!r}")
    return text


def main(arguments):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--json", type=Path)
    parser.add_argument("--page", type=Path)
    parser.add_argument("--section", metavar="PREFIX", help="print the rows of a section, such as dc-ssh/, as a table")
    parser.add_argument("--catalog", type=Path, default=CATALOG)
    options = parser.parse_args(arguments)
    merged = merge(options.catalog)
    if options.section:
        print(section(merged, options.section))
        return 0
    if options.json:
        options.json.write_text(json.dumps(merged, ensure_ascii=False, indent=0) + "\n", encoding="utf-8")
    if options.page:
        options.page.write_text(page(merged), encoding="utf-8")
    counts = Counter(item["state"] for item in merged)
    for name in STATES:
        print(f"{name:10} {counts[name]:5} {100 * counts[name] / len(merged):5.1f}%")
    print(f"{'all':10} {len(merged):5}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
