"""Reading recorded files, with outcomes settled the same way for old and new recordings."""

import glob
import json

from tui import dialog_of, options_of

ALLOWED = ("ran", "ran_with_error", "answered", "plan_approved", "plan_approved_new_context")
REFUSED = ("denied", "denied_with_message", "denied_by_hook", "interrupted", "clarify")


def refusals(record):
    """Messages the hooks of this call refused it with."""
    out = ["これは実行しないでください。"]  # race_specs.DENY; a later answer to the same hook may have replaced it here
    for hook in record.get("hooks", []):
        try:
            decision = json.loads((hook.get("answer") or {}).get("stdout") or "")["hookSpecificOutput"]["decision"]
        except (ValueError, KeyError, TypeError):
            continue
        if decision.get("behavior") == "deny":
            out.append(decision.get("message", ""))
    return out


def settle(record):
    if record.get("screen"):  # read the labels again, so that a better reader improves old recordings too
        record["dialog"] = dialog_of(record["screen"]) or record.get("dialog")
        record["options"] = [
            list(o)
            for o in options_of(
                record["dialog"], record["tool"] not in ("AskUserQuestion", "request_user_input", "proposed_plan")
            )
        ]
    effect = record["effect"]
    text = effect.get("result") or ""
    if effect["outcome"].startswith("ran") or "Failed to create unified exec process" in text:
        said = [m for m in refusals(record) if m and m in text[: len(m) + 60]]
        if "Failed to create unified exec process" in text:
            effect["outcome"] = "ran_with_error"  # allowed, but its folder was gone
        elif said or effect.get("denial_kind"):
            effect["outcome"] = "denied_by_hook"
        elif text.startswith("Script running with cell ID"):
            effect["outcome"] = "yielded"
        elif text.startswith("Permission for this tool use was denied"):
            effect["outcome"] = "denied"
        elif "user cancelled MCP tool call" in text or "user rejected MCP tool call" in text:
            effect["outcome"] = "denied"
        elif "did not answer the questions" in text:
            effect["outcome"] = "answered"
    if text.startswith("Script terminated"):
        effect["outcome"] = "interrupted"
    # A Yes that clears the context starts a new conversation; 2.1.11 files the old call as refused.
    if (
        effect["outcome"] in ("no_result", "denied")
        and record["tool"] == "ExitPlanMode"
        and (record.get("picked") or "").startswith("Yes")
    ):
        effect["outcome"] = "plan_approved_new_context"
    return record


def load(path):
    """(summary, spec, records) of one recorded session."""
    with open(path) as f:
        head, *records = [json.loads(line) for line in f if line.strip()]
    # One dialog in the recordings was filed under the call before it; a plan is never the question of EnterPlanMode.
    kept = [
        r
        for r in map(settle, records)
        if not (r["tool"] == "EnterPlanMode" and "Would you like to proceed" in (r.get("dialog") or ""))
    ]
    return head["summary"], head["spec"], kept


def sessions(folders):
    for folder in folders:
        for path in sorted(glob.glob(f"{folder}/*.jsonl")):
            yield path, *load(path)
