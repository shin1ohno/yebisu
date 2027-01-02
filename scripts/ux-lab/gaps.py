"""What happens between two touches, and how long it should take.

The time from one act (a tap, a key, a scroll) to the next is a sum of parts:
the app answers, the eyes search and read, the mind decides, the finger
travels. Which parts belong to which kind of gap was read off the lab's own
person (`owners.py table`, kept in `gaps.json`), so that a number fitted here
means the same in the lab. The rest of a gap's time is noise.

A run is a record of the comparison page: `touches` holds
`[ms since the start, kind, x, y, name]`, kinds `tap`, `key`, `scroll`,
`asked`, `answered`, `answered-wrong`. `round` counts from 0 how often the page
had a result of this task on this design; the questions are those of
`makeFleet(job, round + 1)`, and `fleet` means that number here and in the
table. `recording.py` writes touches with a region of the app and no place.
"""
import hashlib
import json
import math
from pathlib import Path

# What recording.py calls its files.
RECORDING, RECORDING_VERSION = 'yebisu touch timings', 2
TABLE = Path(__file__).with_name('gaps.json')
FLEETS = Path(__file__).with_name('web') / 'site/fleets.js'
ACTS = ('tap', 'key', 'scroll')
# A gap that begins with a question: one that came up, or was there already.
QUESTION = ('asked>', 'ready>')
PARTS = ('wait', 'read', 'search', 'think', 'notice')
LAB = Path(__file__).resolve().parents[2] / 'crates/yebisu/src/ux_lab'
PUBLIC = LAB / 'person/priors.json'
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
# A longer gap is a break: somebody spoke, or the iPad lay there.
LONGEST = 60.0
# A question whose first touch comes this many times later than after noticing
# was not noticed but found when the person looked around: no time to notice.
LATE_BY = 2.5
# The same of a question that nearly nobody in the lab noticed (share, of at
# least so many runs): the screen does not show it before one looks for it.
UNSEEN, UNSEEN_OF = 0.9, 5


class Run:
    """One record: what was asked, the seconds the page showed, and those in
    which the person had nothing left to touch."""

    def __init__(self, job, which, fleet=None, seconds=0.0):
        self.job, self.which, self.fleet, self.seconds = job, which, fleet, seconds
        self.rest, self.other_questions = 0.0, False


class Gap:
    """One gap: seconds, its kind, the finger's way in bits and the app's own
    wait when they are known, and by how many seconds it may be off. `out` says
    why it tells nothing of the person's numbers: `late` or `break`."""

    def __init__(self, seconds, kind, bits=None, run=None, at=0.0, wait=None, blur=0.0):
        self.seconds, self.kind, self.bits, self.run, self.at = seconds, kind, bits, run, at
        self.wait, self.blur, self.out = wait, blur, None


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


def asks_of(record):
    """The agents that asked in a run."""
    return sorted({event[4] for event in events_of(record) if event[1] == 'asked'})


def gaps_of(record, table=None):
    """The gaps of one run. The first begins with the task or, when the task
    is to notice an agent, with its question: `asked>..`. A question that was
    there before the clock started can only be found, not noticed: `ready>..`,
    from the start on. With a table the gaps that tell nothing of the person's
    numbers are marked, and a run whose questions are not the table's gets
    none of the rows made for one round."""
    run = Run(record.get('job'), record.get('which'), seconds=record.get('seconds') or 0.0)
    if isinstance(record.get('round'), int):
        run.fleet = record['round'] + 1
        known = (table or {}).get('asks', {}).get(f'{run.job}/{run.fleet}')
        if known is not None and known != asks_of(record):
            run.fleet, run.other_questions = None, True
    found, last, last_act, place, idle = [], 0.0, 'start', (None, None), run.job == 'one'
    for event in events_of(record):
        ms, kind, x, y = event[:4]
        name = event[4] if len(event) > 4 and event[4] else ''
        if kind == 'asked':
            if idle:
                last, last_act, idle = max(last, ms / 1000), 'asked' if ms > 0 else 'ready', False
            continue
        if kind not in ACTS:
            continue
        act = act_of(kind, name)
        seconds = ms / 1000 - last
        if not idle and seconds > 0.02:
            found.append(Gap(seconds, f'{last_act}>{act}', bits_between(place, (x, y), act), run, last))
        last, last_act = ms / 1000, act
        if x is not None:
            place = (x, y)
        elif kind == 'key':
            place = (None, None)
    run.rest = max(0.0, run.seconds - sum(gap.seconds for gap in found))
    for gap in found:
        gap.out = left_out(table, gap) if table else None
    return found


def left_out(table, gap):
    """Why a gap says nothing of the person's numbers, or `None`."""
    if gap.kind.startswith(QUESTION):
        late, of = late_in(table, gap.run)
        _, row = row_for(table, gap)
        if of >= UNSEEN_OF and late >= UNSEEN * of or row and gap.seconds > LATE_BY * middle(table, row):
            return 'late'
    return 'break' if gap.seconds > LONGEST else None


def late_in(table, run):
    """In how many of the lab's runs of this round, else of this task and
    design, the question was found late: (late, runs)."""
    for key in (f'{run.job}/{run.which}/{run.fleet}', f'{run.job}/{run.which}'):
        if key in table['late']:
            return table['late'][key]
    return 0, 0


def middle(table, row):
    """The seconds of a gap for the person the table was made with."""
    return seconds(row, None, table['a'], table['b']) * math.exp(row['log'])


def keys_of(gap):
    """The rows a gap may have, the closest first."""
    run = gap.run or Run(None, None)
    kind = gap.kind
    return (f'{run.job}/{run.which}/{run.fleet}/{kind}', f'{run.job}/{run.which}/{kind}', f'{run.job}/{kind}', kind)


def load_table(path=TABLE):
    return json.loads(Path(path).read_text(encoding='utf-8'))


def digest_of(*paths):
    """What the table was made with: the page's questions, the lab's person."""
    return hashlib.sha256(b''.join(Path(path).read_bytes() for path in paths)).hexdigest()[:16]


def person_code():
    """The files that decide what the lab's person does, and how fast."""
    return [PUBLIC, *sorted(path for part in ('mind', 'person') for path in (LAB / part).glob('*.rs')
                            if path.name != 'tests.rs')]


def stale(table):
    """What this checkout has changed since the table was made, in words."""
    changed = []
    if FLEETS.exists() and digest_of(FLEETS) != table['fleets']:
        changed.append('the questions of the page')
    if digest_of(*person_code()) != table['person_code']:
        changed.append('the simulated person')
    return ' and '.join(changed)


def row_for(table, gap, foretold=False):
    """What the gap is made of: for this very round of a task, whose questions
    the page always asks the same, else for the design, for the task, or for
    any; `None` when nobody knows. `foretold` takes a question for one that is
    found late when it mostly is in the lab."""
    if foretold and gap.kind.startswith(QUESTION):
        late, of = late_in(table, gap.run)
        key, row = row_for(table, Gap(gap.seconds, 'late>' + gap.kind.split('>')[1], run=gap.run))
        if row and late > of / 2:
            return key, row
    for key in keys_of(gap):
        if key in table['kinds']:
            return key, table['kinds'][key]
        if key in BY_HAND:
            return key, {**BY_HAND[key], 'taps': 1, 'log': HAND_LOG, 'sd': HAND_SD, 'n': 0}
    if gap.kind.startswith('ready>'):
        # As after a question, less what only a question that comes up needs.
        key, row = row_for(table, Gap(gap.seconds, gap.kind.replace('ready', 'asked'), run=gap.run))
        return (key.replace('asked', 'ready'), {**row, 'notice': 0.0, 'n': 0}) if row else (None, None)
    return None, None


# The table, from the lab's own runs.

USUAL, USUAL_WEIGHT = 0.25, 10
# Noticing that takes longer is no noticing: the lab's person missed the
# question and found it when looking around, seconds.
MISSED = 10.0

CONTACT = 0.08  # the finger's rest, inside the time of a tap and after its start
REACTION = 0.23
STEPS = {'read': 'read', 'read further up': 'read', 'search': 'search', 'look': 'search', 'think': 'think',
         'choose': 'think', 'tap': 'hand', 'key': 'hand', 'type': 'hand', 'scroll': 'hand', 'hand': 'hand'}


def parts_of(gap, own, asked):
    """Splits a gap by the steps the lab's person wrote down in it, and says
    whether its question was found late. After a question all is noticing until
    the person has noticed, unless that was late: then it was time gone by."""
    parts = dict.fromkeys((*PARTS, 'hand'), 0.0)
    searches, begin, end = 0, gap.at, gap.at + gap.seconds
    until_noticed, late = 0.0, False
    if gap.kind.startswith('asked'):
        until_noticed = next((at / 1000 for at, what, _ in own['did'] if what == 'notice' and at / 1000 > asked), 0.0)
        parts['notice'] = max(0.0, until_noticed - begin)
        late = parts['notice'] > MISSED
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
    if late:
        parts['wait'], parts['notice'] = parts['wait'] + parts['notice'], 0.0
    elif until_noticed and own['notice_seconds']:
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
    return parts, late


def tabulate(runs, public):
    """The table from `runs`, pairs of page record and the lab's own record of
    the typical person: the kinds of gaps, how many questions were found late,
    and which agents ask in each round."""
    a, b = public['a_s']['value'], public['b_s_per_bit']['value']
    kinds, late, asks = {}, {}, {}
    for record, own in runs:
        asked = [t[0] / 1000 for t in own['touches'] if t[1] == 'asked' and t[0] > 0]
        asked = asked[0] if asked and record['job'] == 'one' else None
        run = None
        for gap in gaps_of(record):
            (parts, missed), run = parts_of(gap, own, asked), gap.run
            if gap.kind.startswith('asked'):
                for key in (f'{run.job}/{run.which}/{run.fleet}', f'{run.job}/{run.which}'):
                    count = late.setdefault(key, [0, 0])
                    count[0], count[1] = count[0] + missed, count[1] + 1
                gap.kind = gap.kind.replace('asked', 'late' if missed else 'asked')
            for key in keys_of(gap):
                kinds.setdefault(key, []).append((gap, parts))
        if run:
            asks[f'{run.job}/{run.fleet}'] = asks_of(record)
    table = {}
    for key, seen in sorted(kinds.items()):
        if len(seen) < 5:
            continue
        mean = {part: sum(parts[part] for _, parts in seen) / len(seen) for part in (*PARTS, 'hand')}
        row = {part: round(mean[part], 3) for part in PARTS}
        row.update(taps=1, bits=round(max(0.0, (mean['hand'] - a) / b), 2))
        logs = sorted(math.log(gap.seconds / seconds(row, gap.bits, a, b)) for gap, _ in seen)
        centre = logs[len(logs) // 2]
        # Four gaps of five lie between the tenths; the rest are the tails.
        tenth = len(logs) // 10
        spread = (logs[-1 - tenth] - logs[tenth]) / 2.563
        # A few gaps that happen to agree do not make a steady kind.
        spread = math.sqrt((len(seen) * spread ** 2 + USUAL_WEIGHT * USUAL ** 2) / (len(seen) + USUAL_WEIGHT))
        table[key] = {**row, 'log': round(centre, 3), 'sd': round(spread, 3), 'n': len(seen)}
    return {'a': a, 'b': b, 'asks': dict(sorted(asks.items())), 'late': dict(sorted(late.items())), 'kinds': table}


def seconds(row, bits, a, b, eyes=1.0, mental=1.0, notice=1.0):
    """The middle of a gap for a person with these numbers; `eyes` is a speed,
    `mental` and `notice` are times, each against the public person."""
    bits = row['bits'] if bits is None else bits
    return (row['wait'] + (row['read'] + row['search']) / eyes + row['think'] * mental + row['notice'] * notice
            + row['taps'] * (a + b * bits))


# A recording of real work: regions of the app instead of names, and nobody
# knows what was read.

# `dock` is told by measured.py alone: a recording does not see those answers.
AT_WORK = {'dock': 'answer', 'keyboard': 'key', 'sidebar': 'open'}


def gaps_at_work(recording):
    """The gaps between the touches of a recording, breaks among them."""
    found = []
    for begin, end in recording['parts']:
        here = [touch for touch in recording['touches'] if begin <= touch[0] < end]
        for one, two in zip(here, here[1:]):
            seconds = (two[0] - one[0]) / 1000
            if seconds <= 0.02:
                continue
            acts = ['scroll' if touch[1] == 'scroll' else AT_WORK.get(touch[2], 'other') for touch in (one, two)]
            wait = answered_after(recording['changes'], one, seconds) if acts[0] == 'open' else None
            blur = math.hypot(one[4], two[4]) / 1000
            found.append(Gap(seconds, '>'.join(acts), None, None, one[0] / 1000, wait, blur))
            found[-1].out = 'break' if seconds > LONGEST else None
    return found


def answered_after(changes, touch, seconds):
    """How long the terminal took to show what a tap opened, and the reaction
    to it, when the recording shows it."""
    after = [change[0] + change[1] - touch[0] for change in changes
             if change[2] in ('terminal', 'screen') and 0 <= change[0] - touch[0] < 1500 and change[3] >= 15]
    wait = min(after) / 1000 + REACTION if after else None
    return wait if wait is not None and wait < seconds - 0.2 else None
