"""What happens between two touches, and how long it should take.

The time from one act (a tap, a key, a scroll) to the next is a sum of parts:
the app answers, the eyes search and read, the mind decides, the finger
travels. Which parts belong to which kind of gap was read off the lab's own
person (`owners.py table`, kept in `gaps.json`), so that a number fitted here
means the same in the lab. The rest of a gap's time is noise.

A run is a record of the comparison page: `touches` holds
`[ms since the start, kind, x, y, name]`, kinds `tap`, `key`, `scroll`,
`asked`, `answered`, `answered-wrong`. `recording.py` writes the same list
for a screen recording, with a region of the app in place of the name.
"""
import hashlib
import json
import math
from pathlib import Path

# What recording.py calls its files.
RECORDING = 'yebisu touch timings'
TABLE = Path(__file__).with_name('gaps.json')
FLEETS = Path(__file__).with_name('web') / 'site/fleets.js'
ACTS = ('tap', 'key', 'scroll')
PARTS = ('wait', 'read', 'search', 'think', 'notice')
PUBLIC = Path(__file__).resolve().parents[2] / 'crates/yebisu/src/ux_lab/person/priors.json'
# Which act a touch on a control is; the start of its name decides (`mind/knows.rs`).
OPENS = ('sidebar-core-agent-', 'sidebar-agent-', 'sidebar-core-space-', 'sidebar-space-', 'rail-item-',
         'search-result-', 'finder-row-', 'finder-space-', 'digest-open-', 'digest-next', 'attention-card-',
         'attention-next', 'attention-words', 'waiting-row-', 'pane-next')
ANSWERS = ('attention-answer-', 'pad-answer-')
# The smaller side of what is touched, points: rows and buttons of the app.
SIZE = {'open': 44.0, 'answer': 40.0, 'key': 60.0, 'scroll': 200.0, 'other': 44.0}
# Gaps the lab's person never made on the page's tasks: written by hand from
# the same parts, and trusted less. Nobody in the lab plays `failed`.
BY_HAND = {
    'failed/start>open': {'wait': 0.3, 'read': 0.0, 'search': 0.7, 'think': 1.0, 'notice': 0.0, 'bits': 3.0},
    'failed/start>scroll': {'wait': 0.3, 'read': 0.0, 'search': 0.9, 'think': 1.0, 'notice': 0.0, 'bits': 3.0},
    'failed/open>open': {'wait': 0.65, 'read': 0.0, 'search': 0.7, 'think': 1.0, 'notice': 0.0, 'bits': 1.7},
    'failed/open>scroll': {'wait': 0.65, 'read': 0.0, 'search': 0.9, 'think': 0.5, 'notice': 0.0, 'bits': 1.0},
    'failed/scroll>open': {'wait': 0.7, 'read': 0.0, 'search': 0.7, 'think': 0.3, 'notice': 0.0, 'bits': 1.7},
    'failed/scroll>scroll': {'wait': 0.7, 'read': 0.0, 'search': 0.9, 'think': 0.0, 'notice': 0.0, 'bits': 0.5},
    'answer>open': {'wait': 0.5, 'read': 0.0, 'search': 0.4, 'think': 0.5, 'notice': 0.0, 'bits': 1.5},
    'asked>open': {'wait': 1.3, 'read': 0.0, 'search': 0.4, 'think': 1.9, 'notice': 2.3, 'bits': 3.0},
    'open>answer': {'wait': 0.6, 'read': 2.1, 'search': 0.4, 'think': 1.0, 'notice': 0.0, 'bits': 2.6},
    'open>other': {'wait': 0.6, 'read': 1.5, 'search': 0.1, 'think': 0.6, 'notice': 0.0, 'bits': 2.6},
    'other>key': {'wait': 0.4, 'read': 0.6, 'search': 0.0, 'think': 0.4, 'notice': 0.0, 'bits': 2.6},
}
HAND_LOG, HAND_SD = -0.08, 0.5
# Longer gaps are not the app's: somebody spoke, or the iPad lay there.
LONGEST = 60.0


class Gap:
    """One gap: seconds, its kind, the finger's way in bits and the app's own
    wait when they are known, and by how many seconds it may be off."""

    def __init__(self, seconds, kind, bits=None, run=None, at=0.0, wait=None, blur=0.0):
        self.seconds, self.kind, self.bits, self.run, self.at = seconds, kind, bits, run, at
        self.wait, self.blur = wait, blur


def act_of(kind, name):
    if kind != 'tap':
        return kind
    if name.startswith(OPENS):
        return 'open'
    return 'answer' if name.startswith(ANSWERS) else 'other'


def bits_between(a, b, act):
    """Fitts' bits of the finger's way; `None` when a place is not known."""
    if None in a or None in b:
        return None
    return math.log2(math.hypot(b[0] - a[0], b[1] - a[1]) / SIZE[act] + 1.0)


def events_of(record):
    """The acts and questions of a run in order. `asked` and `answered` may
    also stand beside the touches, as lists of their own."""
    events = [list(event) for event in record.get('touches', [])]
    for kind in ('asked', 'answered'):
        events += [[one[0], kind, None, None, one[1]] for one in record.get(kind, []) or []]
    return sorted(events, key=lambda event: event[0])


def gaps_of(record):
    """The gaps of one run. The first begins with the task or, when the task
    is to notice an agent, with its question."""
    found, last, last_act, place, idle = [], 0.0, 'start', (None, None), record.get('job') == 'one'
    run = (record.get('job'), record.get('which'), record.get('round'))
    for event in events_of(record):
        ms, kind, x, y = event[:4]
        name = event[4] if len(event) > 4 and event[4] else ''
        if kind == 'asked':
            if idle and ms > last * 1000:
                last, last_act, idle = ms / 1000, 'asked', False
            continue
        if kind not in ACTS:
            continue
        act = act_of(kind, name)
        seconds = ms / 1000 - last
        if not idle and 0.02 < seconds < LONGEST:
            bits = bits_between(place, (x, y), act)
            found.append(Gap(seconds, f'{last_act}>{act}', bits, run, last))
        last, last_act = ms / 1000, act
        if x is not None:
            place = (x, y)
        elif kind == 'key':
            place = (None, None)
    return found


def keys_of(gap):
    """The rows a gap may have, the closest first."""
    job, which, round_ = gap.run or (None, None, None)
    return (f'{job}/{which}/{round_}/{gap.kind}', f'{job}/{which}/{gap.kind}', f'{job}/{gap.kind}', gap.kind)


def load_table(path=TABLE):
    return json.loads(Path(path).read_text(encoding='utf-8'))


def digest_of(path):
    """Which questions the page asks: the table was made for these."""
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()[:16]


def is_stale(table):
    """Whether the page of this checkout asks others than the table knows."""
    return FLEETS.exists() and digest_of(FLEETS) != table['fleets']


def row_for(table, gap):
    """What the gap is made of: for this very round of a task, whose questions
    the page always asks the same, else for the design, for the task, or for
    any; `None` when nobody knows."""
    for key in keys_of(gap):
        if key in table['kinds']:
            return key, table['kinds'][key]
        if key in BY_HAND:
            return key, {**BY_HAND[key], 'taps': 1, 'log': HAND_LOG, 'sd': HAND_SD, 'n': 0}
    return None, None


# The table, from the lab's own runs.

USUAL, USUAL_WEIGHT = 0.25, 10

CONTACT = 0.08  # the finger's rest, inside the time of a tap and after its start
REACTION = 0.23
STEPS = {'read': 'read', 'read further up': 'read', 'search': 'search', 'look': 'search', 'think': 'think',
         'choose': 'think', 'tap': 'hand', 'key': 'hand', 'type': 'hand', 'scroll': 'hand', 'hand': 'hand'}


def parts_of(gap, own, asked):
    """Splits a gap by the steps the lab's person wrote down in it. After a
    question of `notice-one` all is noticing until the person has noticed."""
    parts = dict.fromkeys((*PARTS, 'hand'), 0.0)
    searches, begin, end = 0, gap.at, gap.at + gap.seconds
    until_noticed = 0.0
    if gap.kind.startswith('asked'):
        until_noticed = next((at / 1000 for at, what, _ in own['did'] if what == 'notice' and at / 1000 > asked), 0.0)
        parts['notice'] = max(0.0, until_noticed - begin)
        if parts['notice'] > 10.0:
            return None  # missed, and found when looking around later
        begin = max(begin, until_noticed)
    for at, what, ms in own['did']:
        at, until = at / 1000, (at + ms) / 1000
        shared = min(until, end) - max(at, begin)
        if shared <= 0:
            continue
        part = STEPS.get(what, 'wait')
        if part == 'hand' and at < begin:
            part = 'wait'  # the finger still rests, or the list still rolls
        searches += part == 'search'
        parts[part] += shared
    if until_noticed and own['notice_seconds']:
        # What the app needs until the question is drawn is no noticing.
        seen = min(parts['notice'], own['notice_seconds'][0])
        parts['wait'] += parts['notice'] - seen
        parts['notice'] = seen
    # Every search has a part that no quicker eye shortens (S10).
    fixed = min(parts['search'], 0.3 * searches)
    parts['search'] -= fixed
    parts['wait'] += fixed
    if not gap.kind.endswith('>key'):
        parts['hand'] += CONTACT
        parts['wait'] -= CONTACT
    parts['wait'] += gap.seconds - sum(parts.values())
    return parts


def tabulate(runs, public):
    """`runs` are (page record, the lab's own record) of the typical person."""
    a, b = public['a_s']['value'], public['b_s_per_bit']['value']
    kinds = {}
    for record, own in runs:
        asked = [t[0] / 1000 for t in own['touches'] if t[1] == 'asked' and t[0] > 0]
        asked = asked[0] if asked and record['job'] == 'one' else None
        for gap in gaps_of(record):
            parts = parts_of(gap, own, asked)
            if parts is None:
                continue
            for key in keys_of(gap):
                kinds.setdefault(key, []).append((gap, parts))
    table = {}
    for key, seen in sorted(kinds.items()):
        if len(seen) < 5:
            continue
        mean = {part: sum(parts[part] for _, parts in seen) / len(seen) for part in (*PARTS, 'hand')}
        row = {part: round(mean[part], 3) for part in PARTS}
        row.update(taps=1, bits=round(max(0.0, (mean['hand'] - a) / b), 2))
        logs = sorted(math.log(gap.seconds / seconds(row, gap.bits, a, b)) for gap, _ in seen)
        middle = logs[len(logs) // 2]
        # Four gaps of five lie between the tenths; the rest are the tails.
        tenth = len(logs) // 10
        spread = (logs[-1 - tenth] - logs[tenth]) / 2.563
        # A few gaps that happen to agree do not make a steady kind.
        spread = math.sqrt((len(seen) * spread ** 2 + USUAL_WEIGHT * USUAL ** 2) / (len(seen) + USUAL_WEIGHT))
        table[key] = {**row, 'log': round(middle, 3), 'sd': round(spread, 3), 'n': len(seen)}
    return table


def seconds(row, bits, a, b, eyes=1.0, mental=1.0, notice=1.0):
    """The middle of a gap for a person with these numbers; `eyes` is a speed,
    `mental` and `notice` are times, each against the public person."""
    bits = row['bits'] if bits is None else bits
    return (row['wait'] + (row['read'] + row['search']) / eyes + row['think'] * mental + row['notice'] * notice
            + row['taps'] * (a + b * bits))


# A recording of real work: regions of the app instead of names, and nobody
# knows what was read.

AT_WORK = {'sidebar': 'open', 'keyboard': 'key'}


def gaps_at_work(recording):
    """The gaps between the touches of a recording, and from a change of a row
    of the sidebar to a touch on that row: somebody noticed it."""
    touches, changes, found = recording['touches'], recording['changes'], []
    for begin, end in recording['parts']:
        here = [touch for touch in touches if begin <= touch[0] < end]
        for one, two in zip(here, here[1:]):
            seconds = (two[0] - one[0]) / 1000
            if not 0.02 < seconds < LONGEST:
                continue
            acts = ['scroll' if touch[1] == 'scroll' else AT_WORK.get(touch[4], 'other') for touch in (one, two)]
            blur = math.hypot(one[6], two[6]) / 1000
            bits = bits_between(one[2:4], two[2:4], acts[1]) if max(one[7], two[7]) <= 40 else None
            noticed = noticing(changes, one, two) if acts[1] == 'open' else None
            if noticed is not None:
                found.append(Gap(seconds - noticed, 'asked>open', bits, None, one[0] / 1000, None, blur))
                continue
            wait = answered_after(changes, one, seconds) if acts[0] == 'open' else None
            found.append(Gap(seconds, '>'.join(acts), bits, None, one[0] / 1000, wait, blur))
    return found


def answered_after(changes, touch, seconds):
    """How long the terminal took to show what a tap opened, and the reaction
    to it, when the recording shows it."""
    after = [change[0] + change[1] - touch[0] for change in changes
             if change[2] in ('terminal', 'screen') and 0 <= change[0] - touch[0] < 1500 and change[5] >= 15]
    wait = min(after) / 1000 + REACTION if after else None
    return wait if wait is not None and wait < seconds - 0.2 else None


def noticing(changes, one, two):
    """Seconds after touch `one` at which the row that `two` hit had changed by
    itself; `None` when nothing points to noticing."""
    if two[3] is None:
        return None
    rows = [change for change in changes if change[2] == 'sidebar' and one[0] + 700 < change[0] < two[0] - 400
            and change[3] - 8 <= two[3] <= change[4] + 8 and change[4] - change[3] <= 96]
    return (rows[-1][0] - one[0]) / 1000 if rows else None
