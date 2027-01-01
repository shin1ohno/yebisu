"""The only way out: what the examiner prints.

Everything printed is a template of this file filled with numbers and with
words of this file. A phrase, a question, a name, a path or a line of content
cannot leave, because `say` refuses any other text. There are two exceptions,
both for the person at the terminal: `ask` shows the report and the questions,
and `review` the phrases under a mask that the examiner cannot explain.
"""

import json
import string
import sys

VERDICTS = ("pass", "fail", "not enough data", "no goal", "generated")
KINDS = ("plain", "wrapped", "broken", "redrawn", "long")
LANGUAGES = ("japanese", "other")
MISSES = ("not recorded", "declared gap", "extraction", "search", "wrong moment", "overmasked", "refused")
FAILURES = ("reconnect", "core_restart", "reboot", "disk_full", "recorder_down")
BY_HAND = ("reconnect",)  # what `watch` cannot see
ABOUT = {
    "results": ("merged", "merged_count", "opened_count", "committed"),
    "failures": ("failed", "failed_count", "checks_failed"),
    "open": ("waiting", "waiting_count", "at_work", "task_waits", "task_state"),
    "recording": ("outage",),
}
QUESTIONS = tuple(kind for kinds in ABOUT.values() for kind in kinds)
SHAPES = ("github", "anthropic", "aws", "assigned", "after_japanese", "wrapped", "colored")
LEDGER = ("title", "name", "task", "subject", "summary", "status", "state", "outcome", "result", "phase",
          "updated_at", "updatedAt", "updated", "finished_at", "finishedAt", "completed_at", "completedAt",
          "closed_at", "closedAt", "ended_at", "modified", "timestamp", "time")
UNITS = ("%", "ms", "MB", "", "h", "s")
SAMPLES = ("", "answers", "lines", "phrases", "terminal hours", "bytes", "screens", "captures", "secrets", "pairs", "minutes",
           "chances", "readings", "results", "characters", "terminals", "programs", "failures")

REFUSALS = {
    "no_home": "The examiner needs a directory and the words that open it.",
    "environment": "YEBISU_SEAL_HOME is set: every program of yours can read it. Unset it, also in your shell's profile, and "
                   "type the directory when you are asked.",
    "wrong_words": "These are not the words that this directory was sealed with.",
    "not_sealed": "This directory already holds something that was not sealed. Take a new one.",
    "short_words": "Take words of 12 characters or more.",
    "checkout": "This copy of the examiner lies in a working copy that agents can change. Install one elsewhere, as "
                "docs/night-replay-seal.md says.",
    "not_running": "The recorder is not running, so nobody can say which one is examined.",
    "unidentified": "The recorder that runs here is not the program that --recorder names. Give its own path.",
    "minute": "A person has one minute. --seconds is for tests.",
    "bad_home": "The examiner's directory must be a real directory of yours that nobody else can open (mode 0700).",
    "busy": "Another run of this command is using the examiner's directory.",
    "mark_too_late": "This directory already holds real recordings; generated ones need a directory of their own.",
    "no_recorder": "The recorder's command cannot be started. Give it with --recorder.",
    "recorder_failed": "The recorder's command failed or took too long.",
    "contract": "The recorder's answer does not have the form that docs/night-replay.md promises.",
    "no_core": "No herdr-core session answers here. The examiner never starts one.",
    "no_nights": "No night is left: every night that was set aside is scored, still to come, or older than this recorder.",
    "no_questions": "The independent sources say too little about this night to ask anything.",
    "no_terminal": "This needs a person at a terminal. (`ask` also takes --program.)",
    "recorded_terminal": "This terminal is itself being recorded. Run the examiner in one that is not.",
    "ledger": "The ledger's fields are not known. Name them: --ledger-fields title=...,state=...,time=...",
    "no_phrases": "No finished day of this recorder is left to take phrases from.",
    "one_language": "The days that are left have phrases of one language only; half of them must be Japanese.",
    "nothing_to_compare": "No capture of the examiner's own is ready to compare.",
    "switch": "Turning the recorder off or on did not work.",
    "still_on": "The recorder still recorded after it was turned off, so there is nothing to compare with.",
    "not_on": "The recorder did not record the measuring program, so there is nothing to compare with.",
    "probe": "The measuring program did not run in the core.",
    "bad_time": "A time has the form HH:MM.",
    "not_chosen": "Set nights aside first: run `choose` or `watch`.",
    "stopped": "Stopped.",
    "both": "Give --off and --on together.",
}

LINES = {
    "watch_start": "watching {cores} cores; {nights} nights are set aside; free for the examiner: {left_mb} MB",
    "watch_state": "watched {hours} h: {terminals} terminals, {captured} captured, {screens} screens, {beats} readings, "
                   "{errors} errors of the examiner's own",
    "space": "the examiner's own space is used up: nothing more is captured from here on",
    "unread": "{count} rows of the examiner's own files could not be read: a crash, or somebody changed them",
    "examiner": "the examiner that judged: {digest:012x}",
    "own_link": "the examiner's own connection broke {count} times; that says nothing about the recorder's",
    "chosen_late": "{count} of the scored nights were chosen after they had begun, so somebody may have looked at them",
    "broken_off": "{count} runs of `phrases` were broken off; their phrases are used up and not in this table",
    "watch_failures": "failures seen: {core_restart} core restarts, {reboot} reboots, "
                      "{disk_full} full disks, {recorder_down} times without the recorder",
    "new_period": "the recorder changed: period {period} starts, nothing recorded before it counts for it",
    "chosen": "{new} nights set aside, {total} in all; {before} of them were chosen before they began",
    "generated": "GENERATED DATA: nothing below is a score",
    "questions_made": "{count} questions, {asked} will be asked",
    "question_kind": "  {kind}: {count}",
    "sources": "sources: {repositories} repositories, {commits} commits, {pulls} pull requests, {checks} checks, "
               "{exits} ended programs, {states} states at the end, {tasks} ledger tasks",
    "source_missing": "pull requests could not be read in full for {count} repositories, so they are not counted",
    "ledger_schema": "ledger: {files} files, {tasks} tasks; title in `{title}`, state in `{state}`, time in `{time}`",
    "ledger_given": "ledger: {files} files, {tasks} tasks; fields as given on the command line",
    "ledger_unknown": "ledger: {count} tasks left out, because their state is a word this program does not know",
    "ledger_untimed": "ledger: {count} tasks left out, because their time cannot be read",
    "asked": "{right} of {count} right in {seconds} s",
    "asked_late": "{late} were not answered in time and count as wrong",
    "evidence": "{opened} of {rows} report lines opened their evidence",
    "no_evidence": "the report could not be examined: its lines count as not opened",
    "no_report": "the recorder gave no report: every question counts as wrong",
    "report_hides": "the report leaves out {gaps} gaps and {failures} failures; {unlike} of its rows are not in its text",
    "rerun": "this is a rerun: period {period} of the recorder, with a night no earlier period was scored on",
    "phrases_run": "{count} phrases: {found} found, {masked} masked by rule, {missed} missed",
    "miss": "  {reason}: {count}",
    "strange": "{count} results did not have the words that were searched",
    "review": "{count} phrases lie under a mask that the examiner cannot explain. Answer y when one is a secret, n when not:",
    "reviewed": "{count} of them are secrets",
    "brief": "{count} phrases stood for less than a second and were not used",
    "compared": "{captures} captures, {megabytes} MB: {missing} bytes missing without a gap, {declared} in declared gaps, "
                "{recovered} recovered from history, {masked} masked, {overmasked} masked without a secret, {different} different, "
                "{extra} that no terminal printed, {pending} not stored yet; {refused} terminals refused, {unread} captures of "
                "ours not readable",
    "roster": "{seen} terminals existed: the recorder does not know {absent}; {left_out} are left out by order, {away} lived while "
              "it was not running",
    "screens": "{count} screens: {equal} equal, {masked} equal but for masked text, {declared} in declared gaps, "
               "{different} different, {absent} of terminals that were not recorded, {moving} were changing, {blank} blank, "
               "{refused} refused",
    "plants": "{count} planted secrets: {leaked} could be read again",
    "plant_shape": "  {shape}: {count}",
    "loaded": "{pairs} pairs: with the recorder {percent} % ({low} to {high})",
    "load_sizes": "{resized} size changes and {signals} SIGWINCH in {runs} runs",
    "noted": "noted: {kind}. It counts when the recording shows an interruption within ten minutes",
    "measured_paused": "the recorder was only paused; for a verdict stop it: --off and --on",
    "need": "for a claim of {goal} % the examiner needs {count} without a single miss; there are {have}",
    "error": "internal error {error} in {module} line {line}",
    "contract_at": "  in the answer to `{command}`",
}

COMMANDS = ("terminals", "report", "search", "screen", "export", "status", "pause", "resume")

# Rows of the score: what each one says, and its reasons.
ROWS = {
    "person": "Questions a person answered right within a minute",
    "person_results": "  about what was done",
    "person_failures": "  about what failed",
    "person_open": "  about what waits or is not finished",
    "person_recording": "  about missing recordings",
    "program": "Questions a program answered right (stand-in for a person)",
    "evidence": "Report lines that open their evidence",
    "told": "  lines about events that only the recorder saw",
    "honest": "Gaps, failures and rows that the report does not mention",
    "phrases": "Phrases found, and shown on the moment that opens",
    "phrases_japanese": "  of these, Japanese",
    "phrases_other": "  of these, other languages",
    "phrases_plain": "  in one row",
    "phrases_wrapped": "  across a wrapped line",
    "phrases_broken": "  across rows the program broke",
    "phrases_redrawn": "  drawn by a full-screen program",
    "phrases_long": "  in the middle of a long output",
    "phrases_all": "  counting masked phrases as misses",
    "masked": "Phrases with a secret in them, masked",
    "strange": "Search results without the words that were searched",
    "first": "  phrases among the first 20 results",
    "gaps": "Gaps nobody reported, in seven days of a terminal",
    "roster": "  terminals that the recorder does not know",
    "short": "  short programs without their output or a gap",
    "short_declared": "  short programs with a gap instead of their output",
    "probe": "  numbered lines missing without a declared gap (can only fail)",
    "tried_reconnect": "  broken connections with output compared around them",
    "tried_core_restart": "  core restarts with output compared around them",
    "tried_reboot": "  reboots with output compared around them",
    "tried_disk_full": "  full disks with output compared around them",
    "declared": "Time that the recorder calls incomplete although nothing failed",
    "declared_bytes": "Output lost in declared gaps although nothing failed",
    "explained": "  output lost around failures, or left out by order",
    "slower": "A program's time with the recorder",
    "flat_out": "  printing flat out (known cost of any viewer)",
    "core_cpu": "  the core's extra processor time",
    "sizes": "Terminals that changed size because of the recorder",
    "stall": "  longest stop of a printing program in a minute, 99 of 100 below",
    "recorder_cpu": "The recorder's share of one processor",
    "recorder_memory": "The recorder's memory",
    "bytes": "Bytes that differ from the independent capture",
    "extra": "Bytes recorded that no terminal printed",
    "recovered": "  bytes read again from the history after an interruption",
    "overmasked": "Bytes masked where the examiner sees no secret",
    "screens": "Screens equal to the core's own",
    "moving": "  screens that changed too fast to compare",
    "screens_masked": "  characters masked on them where the examiner sees no secret",
    "moment": "Error of the recorded moment, 99 of 100 below",
    "secrets": "Planted secrets that could be read again",
}
REASONS = {
    "": "",
    "more": "needs {need}, has {have}",
    "none": "nothing measured yet",
    "half": "half of the phrases must be Japanese",
    "kinds": "a kind of phrase is missing or has fewer than {need}",
    "too_masked": "{percent} % were masked: too many to call this a search score",
    "hours": "watched {have} of {need} h",
    "failures": "not every failure was tried with output compared around it: reconnect {reconnect}, core restart {core_restart}, "
                "reboot {reboot}, full disk {disk_full}",
    "untried": "{count} happened, none with output of {need} terminals compared shortly before and after",
    "by_hand": "noted by hand, and an interruption is in the recording",
    "stretches": "{count} stretches without a declared gap, or with too small a one",
    "absent": "{count} terminals are missing",
    "refused": "{count} terminals could not be read",
    "short_lost": "{count} short programs are missing or incomplete without a word",
    "unread": "{count} captures of the examiner's own cannot be read; it has to be put right first",
    "terminal_hours": "compared {have} of {need} terminal hours; `watch --share` takes more terminals",
    "compared_terminals": "output of {have} terminals compared, needs {need}",
    "unexplained": "{count} declared gaps in which nothing failed and nothing was printed",
    "abandoned": "{nights} nights; {abandoned} were begun and not finished, and count as wrong",
    "about": "too few questions about failures ({failures}) or open work ({open}); each needs {need}",
    "told_most": "{percent} % of the lines rest on the recorder's word alone",
    "report_bad": "{dropped} rows dropped for want of evidence, {malformed} unreadable, {nights} nights without evidence",
    "report_hides": "{gaps} gaps, {failures} failures, {unlike} rows that the text does not have",
    "clusters_few": "needs {need} terminals and {days} days, has {terminals} and {have}",
    "too_moving": "{percent} % of the screens changed too fast",
    "too_declared": "{percent} % of the screens lay in declared gaps",
    "paused_only": "the recorder was only paused and may still have listened: measure with --off and --on",
    "furthest": "the largest error was {count} ms",
    "duplicates": "other terminals may rightly come first when they show the same words",
    "probe_lost": "{count} numbered lines are missing without a declared gap",
    "no_captures": "no independent capture was compared",
    "small_effect": "a small effect is real, but below the limit",
    "wide": "the interval is too wide: more pairs",
    "terminals": "the budget is for {need} terminals; {have} were open",
    "terminals_nights": "{nights} nights",
    "too_slow": "{count} answers came after more than a minute and count as wrong",
    "clusters": "from {terminals} terminals, {days} days",
    "contract_cost": "docs/night-replay.md gives this cost",
    "damaged": "{count} recordings have missing numbers or a wrong digest",
}
HEADINGS = {
    "title": "yebisu-seal: period {period} of the recorder, {hours} h watched",
    "earlier": "{count} earlier periods, {failed} of them failed a goal; their numbers are not in this table",
    "columns": ("what", "value", "goal", "sample", "95% interval", "verdict"),
    "all_pass": "Every goal is proven.",
    "some_fail": "At least one goal is refuted.",
    "undecided": "No goal is refuted, but not every goal is proven.",
    "not_judged": "Nothing is judged: the data is generated.",
}

_WORDS = frozenset(
    tuple(ABOUT) + VERDICTS + SAMPLES + KINDS + LANGUAGES + MISSES + FAILURES + QUESTIONS + SHAPES + LEDGER + UNITS + COMMANDS
    + tuple(ROWS) + tuple(REASONS) + tuple(HEADINGS) + tuple(REFUSALS)
)


class Refusal(Exception):
    """Something the person can put right; `reason` is a key of REFUSALS."""

    def __init__(self, reason, command=None):
        super().__init__(reason)
        self.reason, self.command = reason, command


class NotAScore(Exception):
    """A value that is neither a number nor a word of this file."""


def allowed(value):
    if value is None or isinstance(value, (bool, int, float)) or (isinstance(value, str) and value in _WORDS):
        return value
    raise NotAScore


def filled(template, values):
    return template.format(**{name: "-" if allowed(value) is None else value for name, value in values.items()})


def checked(value):
    """A JSON value of numbers and known words only; keys are ours."""
    if isinstance(value, dict):
        return {allowed_key(name): checked(item) for name, item in value.items()}
    if isinstance(value, (list, tuple)):
        return [checked(item) for item in value]
    return allowed(value)


_KEYS = frozenset((
    "generated", "period", "hours", "earlier", "rows", "id", "goal", "unit", "value", "sample", "of", "low", "high", "verdict",
    "would_be", "reason", "numbers", "result", "misses", "failed", "broken_off", "chosen_late", "examiner", "unread",
)) | {field for text in REASONS.values() for _, field, _, _ in string.Formatter().parse(text) if field}


def allowed_key(name):
    if name in _KEYS or name in _WORDS:
        return name
    raise NotAScore


def say(line, **values):
    print(filled(LINES[line], values), flush=True)


def say_json(value):
    print(json.dumps(checked(value)), flush=True)


def refuse(refusal):
    print("yebisu-seal: " + REFUSALS[refusal.reason], file=sys.stderr)
    if refusal.command:
        print(filled(LINES["contract_at"], {"command": refusal.command}), file=sys.stderr)
