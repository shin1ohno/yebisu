#!/usr/bin/env python3
"""The numbers of both screens, out of what the app itself wrote down (docs/ux-lab.md, "On the owner's iPad").

  measured.py FILE ...                 the comparison, in words
  measured.py FILE ... --json OUT      every answer with its seconds and touches
  measured.py FILE ... --fit OUT       the same work for fit.py, as recording.py would write it

FILE is one `measure-….jsonl` or a folder of them: Settings > Sidebar > Measure.
They hold times, places on the glass and names of controls, and no text.

A round is a stretch with one screen. It begins when the screen is changed or the
owner presses On, and a launch of the app goes on with it. Rounds that come two by
two within half a day, one on each screen, are compared pair by pair. In all other
work everything between two changes of the screen is one round, whatever was
pressed: answers of one day are alike, and counted as many they would look sure.

An answer is an agent that waited, got a touch or a key from here, and went on
within seconds of it. Its moment is that of the last touch or key that went to it,
and not when the app learned that it went on, which one screen does later than the
other; it belongs to the round of that moment. Three numbers are told of it:

  alone     seconds from the question to the answer, while the app was in front
            of its owner, of an agent that waited when nobody else did
  cost      seconds since the answer before, without those in which nobody
            waited: what one answer takes of the owner's time
  touches   taps, scrolls and keys in that time. Of everything typed in one go
            at most four keys are known, on both screens

Nobody waits on a host that is not connected: that time is in none of them.

Of rounds in pairs it also tells how long after the last answer another terminal
was shown last, and with how many touches: finding an agent and going back.
Whether an answer was right is not in the files, and no number here says so.
"""
import argparse
import collections
import json
import math
from pathlib import Path
import random
import re
import statistics
import sys

import gaps
import stats

VERSION = 1
NEW, BEFORE = 'new', 'as-before'
SCREENS = {NEW: 'New', BEFORE: 'As before'}
KINDS = ('allow', 'choose', 'write', 'unknown')
#: What a line may hold beside `t` and `e`: a name ending in `?` may be missing.
FIELDS = {
    'begin': ('v', 'at', 'pressed', 'screen', 'front', 'w?', 'h?', 'keyboard?'), 'end': (), 'full': (),
    'lost': ('n',), 'asks': ('a', 'after?', 'back?'), 'stops': ('a', 'gone', 'after?', 'away?'),
    'question': ('a', 'kind', 'same'),
    'tap': ('x', 'y', 'on', 'a?'), 'scroll': ('x', 'y', 'on', 'a?'), 'key': ('n', 'a?', 'until?'),
    'sent': ('a',), 'shows': ('a',), 'screen': ('now',), 'device': ('w', 'h', 'keyboard'), 'front': ('now',)}
WORDS = {'screen': (NEW, BEFORE), 'kind': KINDS, 'keyboard': ('hardware', 'hidden', 'software')}
#: What the names of controls begin with (`qa_ax_ids.rs`, `measure/places.rs`).
AREAS = frozenset("""band compact dock edit edit-bar elsewhere footer forward host-menu hosts keyband keys menu native
    notification p0 p11 p12 p14 pager palette pane rail rename resize settings sh1-152 sh1-156 sidebar status tab tabs
    terminal title too-small url-card""".split())
HANDS = ('tap', 'scroll', 'key')
#: An agent goes on this soon after what answered it, milliseconds. Later it had another reason.
SOON = 5000
#: Fewer say nothing: an interval from two rounds is a guess.
ROUNDS, ANSWERS = 3, 8
#: Rounds farther apart than this many milliseconds are no pair: other days differ.
APART = 12 * 3600 * 1000
DRAWS = 4000
#: The limits of docs/ux-lab.md, "What counts", and the pairs that a verdict takes.
BETTER, WORSE, PAIRS = 0.8, 1.25, 4


class NotMeasured(Exception):
    """The file holds something that the app does not write."""


def fits(what, name, value):
    """Whether a line of this kind may hold this value: a number, or one of few words."""
    if name == 'on':
        return isinstance(value, str) and re.fullmatch(r'[a-z0-9._-]{1,50}', value) is not None and value.split('.')[0] in AREAS
    if name in ('front', 'gone', 'pressed', 'back', 'away') or (what, name) == ('front', 'now'):
        return isinstance(value, bool)
    if name in WORDS or name == 'now':
        return value in WORDS['screen' if name == 'now' else name]
    if value is None:
        return name == 'after' or (what, name) == ('shows', 'a')
    return isinstance(value, int) and not isinstance(value, bool)


def line_of(text, where):
    """One line, when it holds what the app writes and nothing else."""
    try:
        line = json.loads(text)
        fields = FIELDS[line['e']]
    except (ValueError, KeyError, TypeError):
        raise NotMeasured(f'{where}: not a line of the app') from None
    known = {name.rstrip('?') for name in fields}
    if set(line) - known - {'t', 'e'} or any(name not in line for name in ('t', *fields) if not name.endswith('?')):
        raise NotMeasured(f'{where}: unknown or missing entries')
    for name, value in line.items():
        if name != 'e' and not fits(line['e'], name, value):
            raise NotMeasured(f'{where}: {name}')
    return line


def read(path):
    """The lines of a file by time. A file whose app was ended has no end, and
    one whose disk was full may stop in the middle of a line."""
    text, _, rest = Path(path).read_text(encoding='utf-8').rpartition('\n')
    if rest:
        print(f'{path} stops in the middle of a line, which is left out.')
    texts = text.splitlines()
    lines = [line_of(text, f'{path}, line {at}') for at, text in enumerate(texts, 1)]
    if not lines or lines[0]['e'] != 'begin':
        raise NotMeasured(f'{path}: no beginning')
    if lines[0]['v'] != VERSION:
        raise NotMeasured(f'{path} was written by another version of the app')
    # The questions of agents come from other threads than the touches.
    return [lines[0], *sorted(lines[1:], key=lambda line: line['t'])]


class Round:
    """A stretch with one screen, from `begin` to `end` in the times of its file."""

    def __init__(self, path, screen, begin, at=0, pressed=False):
        self.path, self.screen, self.begin, self.end = path, screen, begin, begin
        #: When it began, milliseconds since 1970, and whether by a press of On.
        self.at, self.pressed = at, pressed
        self.answers, self.back = [], None
        #: What is no answer: who went on without a touch from here, or long after it, and whose host went away.
        self.elsewhere, self.late, self.away, self.lost = 0, 0, 0, 0

    def followed_by(self, other):
        """This round and the one that went on with it."""
        both = Round(self.path, self.screen, self.begin, self.at, self.pressed)
        both.answers, both.back = self.answers + other.answers, other.back or self.back
        return both


def joined(rounds, presses=True):
    """The rounds with answers. One that goes on with the screen of the one
    before is a part of it, unless the owner pressed On between them and
    `presses` count."""
    whole, pressed = [], False
    for one in rounds:
        pressed = pressed or presses and one.pressed
        if not one.answers:
            continue
        if whole and whole[-1].screen == one.screen and not pressed:
            whole[-1] = whole[-1].followed_by(one)
        else:
            whole.append(one)
        pressed = False
    return whole


def union(spans):
    """The same stretches, none of which touch."""
    whole = []
    for since, until in sorted(spans):
        if whole and since <= whole[-1][1]:
            whole[-1][1] = max(whole[-1][1], until)
        else:
            whole.append([since, until])
    return whole


def both(some, others):
    return [[max(a, c), min(b, d)] for a, b in some for c, d in others if min(b, d) > max(a, c)]


def length(spans, since, until):
    """The seconds of these stretches between two moments."""
    return sum(end - begin for begin, end in both(spans, [(since, until)])) / 1000


def fronts_of(lines):
    """When the app was in front of its owner."""
    fronts, since = [], 0 if lines[0]['front'] else None
    for line in lines:
        if line['e'] == 'front' and line['now'] != (since is not None):
            if since is not None:
                fronts.append([since, line['t']])
            since = line['t'] if line['now'] else None
    if since is not None:
        fronts.append([since, 1 + max(line.get('until', line['t']) for line in lines)])
    return fronts


def count(hands, spans, since, until):
    """Touches and keys in these stretches, after `since` and up to `until`."""
    def inside(at):
        return since < at <= until and any(begin <= at <= end for begin, end in spans)
    return sum(line.get('n', 1) for line in hands if inside(line['t']))


def hands_of(lines):
    """Every touch and key. What answered an agent without one that is told, a
    key after the four or a menu of the system, took one at least."""
    hands = [line for line in lines if line['e'] in HANDS]
    told = {at for line in hands for at in (line['t'], line.get('until'))}
    untold = {line['t'] for line in lines if line['e'] == 'sent'} - told
    return hands + [{'t': at, 'e': 'key', 'n': 1} for at in sorted(untold)]


def moment_of(ask):
    """Since when an agent asks, in the middle of what is not known of it, or
    since when it can be answered again. `None`: before anybody looked."""
    after = ask.get('after', ask['t'])
    return None if after is None else (ask['t'] + after) / 2


def answer_of(ask, line, answered, question):
    """One answer, without what it cost."""
    asked = moment_of(ask)
    return {'agent': line['a'], 'kind': question.get('kind', 'unknown'), 'same': question.get('same', 0),
            'moment': asked, 'answered': answered, 'asked': None if asked is None else (answered - asked) / 1000,
            'asked_within': None if asked is None or 'back' in ask else (ask['t'] - asked) / 1000,
            'went_on': (line['t'] - answered) / 1000}


def rounds_of(path, lines):
    """The rounds of a file with their answers."""
    fronts, hands, head = fronts_of(lines), hands_of(lines), lines[0]
    rounds, last = [Round(path, head['screen'], 0, head['at'], head['pressed'])], lines[-1]['t']
    asks, questions, sent, waits = {}, {}, {}, []
    for line in lines:
        what, at, agent, here = line['e'], line['t'], line.get('a'), rounds[-1]
        here.end = at
        if what == 'screen' and line['now'] != here.screen:
            rounds.append(Round(path, line['now'], at, head['at'] + at))
        elif what == 'lost':
            here.lost += line['n']
        elif what == 'asks':
            asks[agent] = line
            sent.pop(agent, None)
            questions.pop(agent, None)
        elif what == 'question':
            questions[agent] = line
        elif what == 'sent' or what == 'key' and agent is not None:
            # A run of keys stands under its first and was for this agent until `until`.
            sent[agent] = line.get('until', at)
        elif what == 'stops' and agent in asks:
            ask, answered = asks.pop(agent), sent.pop(agent, None)
            # When only a list told of it, it may have been as early as this.
            early = at if line.get('after') is None else line['after']
            if line.get('away'):
                # Since then nobody could answer it, and nobody knows whether somebody did.
                waits.append((ask, max(ask['t'], early)))
                here.away += 1
            elif line['gone'] or answered is None or early - answered > SOON:
                waits.append((ask, at))
                here.elsewhere += not line['gone'] and answered is None
                here.late += not line['gone'] and answered is not None
            else:
                waits.append((ask, answered))
                # The screen can have been changed before the app learned of it.
                home = next(one for one in reversed(rounds) if one.begin <= answered)
                home.answers.append(answer_of(ask, line, answered, questions.get(agent, {})))
    waits += [(ask, last) for ask in asks.values()]
    each = [[ask['t'] if moment_of(ask) is None else moment_of(ask), until] for ask, until in waits]
    # Somebody waits, as far as this is known.
    waits = union(each)
    worked = both(waits, fronts)
    for one in rounds:
        before = one.begin
        for answer in sorted(one.answers, key=lambda answer: answer['answered']):
            moment, answered = answer.pop('moment'), answer['answered']
            answer['asked_front'] = None if moment is None else length(fronts, moment, answered)
            # Its own wait is the one that is always there. Whoever asked on the other screen waited on both.
            answer['alone'] = moment is not None and moment >= one.begin and len(both(each, [[moment, answered]])) == 1
            answer['cost'] = length(worked, before, answered)
            answer['touches'] = count(hands, waits, before, answered)
            before = max(before, answered)
        shown = [line['t'] for line in lines if line['e'] == 'shows' and before < line['t'] <= one.end]
        if one.answers and shown:
            one.back = {'seconds': length(fronts, before, shown[-1]),
                        'touches': count(hands, [[before, shown[-1]]], before, shown[-1])}
    return rounds


def paired(rounds):
    """The rounds two by two, one on each screen, in the order they were made;
    `None` when they do not come so."""
    pairs = list(zip(rounds[::2], rounds[1::2]))
    fits = len(rounds) % 2 == 0 and all(one.screen != two.screen for one, two in pairs)
    return pairs if fits and len(pairs) >= ROUNDS else None


def units(rounds):
    """What is compared and drawn as a whole: the rounds, and their pairs when
    they come so."""
    some = joined(rounds)
    pairs = paired(some)
    if not pairs or any(abs(two.at - one.at) > APART for one, two in pairs):
        # No ordered rounds: one day is not several of them, however often On was pressed.
        some = joined(rounds, presses=False)
        pairs = paired(some)
    return some, pairs


def values_of(one, number):
    """What a round has of a number: `(kind of question, value)`."""
    if number in ('seconds', 'touches back'):
        return [('unknown', one.back[number.split()[0]])] if one.back else []
    wanted = {'asked_front': (True,), 'cost': (False,)}.get(number, (True, False))
    return [(answer['kind'], answer[number]) for answer in one.answers if answer['alone'] in wanted]


def logs(rounds, number):
    """The logarithms of a number, by screen and kind."""
    found = collections.defaultdict(list)
    for one in rounds:
        for kind, value in values_of(one, number):
            found[one.screen, kind].append(math.log(max(value, 0.5 if number.startswith('touches') else 0.05)))
    return found


def ratio(rounds, number):
    """New against As before, in logs: the geometric means of each kind of
    question, weighed by how many answers both screens have of it, so that no
    screen gains by easier questions. `None` when they have no kind in common."""
    found, total, weights = logs(rounds, number), 0.0, 0
    for kind in KINDS:
        mine, theirs = found[NEW, kind], found[BEFORE, kind]
        weight = min(len(mine), len(theirs))
        if weight:
            total += weight * (statistics.fmean(mine) - statistics.fmean(theirs))
            weights += weight
    return total / weights if weights else None


def compare(rounds, number, draws=DRAWS):
    """The ratio with its interval (nine of ten), by drawing whole pairs, or
    whole rounds of each screen where they do not come in pairs."""
    rounds, pairs = units(rounds)
    if pairs:
        # A pair stays one: without a value on one screen it goes with the other.
        pairs = [pair for pair in pairs if all(values_of(one, number) for one in pair)]
        rounds = [one for pair in pairs for one in pair]
    rounds = [one for one in rounds if values_of(one, number)]
    by_screen = [[one for one in rounds if one.screen == screen] for screen in SCREENS]
    middle = ratio(rounds, number)
    if middle is None or min(map(len, by_screen)) < ROUNDS:
        return None
    rng, drawn = random.Random(7), []
    for _ in range(draws):
        if pairs:
            some = [one for pair in rng.choices(pairs, k=len(pairs)) for one in pair]
        else:
            some = [one for group in by_screen for one in rng.choices(group, k=len(group))]
        value = ratio(some, number)
        if value is not None:
            drawn.append(value)
    clusters = len(pairs) if pairs else min(map(len, by_screen))
    low, high = stats.spread(middle, drawn, clusters, 0.95)
    each = [ratio(pair, number) for pair in pairs or []]
    return {'ratio': math.exp(middle), 'low': math.exp(low), 'high': math.exp(high),
            'pairs': [None if one is None else math.exp(one) for one in each]}


def verdict(found):
    """What docs/ux-lab.md calls it, for rounds in pairs; '' when they are too few."""
    pairs = [one for one in found['pairs'] if one is not None]
    if len(pairs) < PAIRS:
        return ''
    if BETTER < found['low'] and found['high'] < WORSE:
        return 'the same'
    if found['ratio'] <= BETTER and max(pairs) < 1 and found['high'] < 1:
        return 'better'
    return 'worse' if found['ratio'] >= WORSE and min(pairs) > 1 and found['low'] > 1 else 'open'


def lacks(rounds):
    """Why these rounds are too few to compare, or ''."""
    some, _ = units(rounds)
    for screen, name in SCREENS.items():
        mine = [one for one in some if one.screen == screen]
        answers = sum(len(one.answers) for one in mine)
        if len(mine) < ROUNDS or answers < ANSWERS:
            return (f'Too little to compare: {name} has {answers} answers in {len(mine)} rounds, and it takes {ANSWERS} '
                    f'answers in {ROUNDS} rounds on each screen. A round is a stretch with one screen, however often '
                    'the app was launched in it. What is above is what was measured, and no result.')
    return ''


def middle_of(values):
    return f'{statistics.median(values):.1f}' if values else '-'


NUMBERS = (('asked_front', 'who asked alone, s'), ('cost', 'one of several, s'), ('touches', 'touches an answer'))
BACK = (('seconds', 'found and back, s'), ('touches back', 'touches for it'))


def report(every_round):
    rounds, pairs = units(every_round)
    numbers = NUMBERS + (BACK if pairs and all(one.back for one in rounds) else ())
    lines = ['round  screen     answers' + ''.join(f'  {told:>18}' for _, told in numbers)]
    for at, one in enumerate(rounds, 1):
        cells = [middle_of([value for _, value in values_of(one, number)]) for number, _ in numbers]
        lines.append(f'{at:5}  {SCREENS[one.screen]:9} {len(one.answers):8}' + ''.join(f'  {cell:>18}' for cell in cells))
    lines += ['', 'Medians by kind of question:']
    for screen, name in SCREENS.items():
        for kind in KINDS:
            some = {number: [value for one in rounds if one.screen == screen for of, value in values_of(one, number)
                             if of == kind] for number, _ in NUMBERS}
            if some['touches']:
                cells = ', '.join(f'{told} {middle_of(some[number])}' for number, told in NUMBERS)
                lines.append(f'  {name:9} {kind:7} {len(some["touches"]):4}: {cells}')
    every = [answer for one in rounds for answer in one.answers]
    within = [answer['asked_within'] for answer in every if answer['asked_within'] is not None]
    if within:
        lines.append(f'When an agent asked is known within {max(within):.2f} s at worst, '
                     f'{statistics.fmean(within):.2f} s on average.')
    if unknown := sum(answer['asked'] is None for answer in every):
        lines.append(f'{unknown} waited before the file began: since when is not known.')
    for name, words in (
            ('elsewhere', 'went on without a touch from here: answered elsewhere, and not counted.'),
            ('late', f'got a touch or a key from here and went on more than {SOON / 1000:.0f} s after it: something else '
                     'answered, and they are not counted.'),
            ('away', 'waited when the connection to their host ended: the time until it was back is left out.'),
            ('lost', 'lines found no room in the app\'s queue: numbers of their files may be wrong.')):
        if number := sum(getattr(one, name) for one in every_round):
            lines.append(f'{number} {words}')
    lines.append('')
    if why := lacks(rounds):
        return '\n'.join([*lines, why])
    how = 'pairs of rounds' if pairs else 'rounds, which do not come in pairs'
    lines.append(f'New against As before, kind by kind; nine of ten drawings of whole {how}, lie between:')
    for number, told in numbers:
        if found := compare(rounds, number):
            each = ' '.join('-' if one is None else f'{one:.2f}' for one in found['pairs'])
            called = verdict(found) or f'no verdict from fewer than {PAIRS} pairs'
            lines.append(f'  {told:18} x{found["ratio"]:.2f}  ({found["low"]:.2f} to {found["high"]:.2f})'
                         + (f'  {called}; pairs {each}' if each else ''))
        else:
            lines.append(f'  {told:18} too few: it takes {ROUNDS} rounds on each screen with an answer of the same kind')
    lines.append('Whether the answers were right is not in these files: count wrong ones by other means.')
    return '\n'.join(lines)


# For fit.py: real work, as recording.py writes it.

#: A control by the region whose touches `gaps.py` takes for the same act.
REGIONS = (('dock.answer', 'dock'), ('sidebar', 'sidebar'), ('rail', 'sidebar'), ('title', 'sidebar'),
           ('dock.card', 'sidebar'), ('dock.reply', 'sidebar'), ('tabs', 'tabs'), ('terminal', 'terminal'),
           ('status', 'status'))


def at_work(path, lines):
    """A file as fit.py reads a recording: the touches, when another terminal
    was shown, and the parts in which the app was in front."""
    device = next((line for line in lines if 'w' in line), {})
    touches, changes = [], []
    for line in [*hands_of(lines), *(line for line in lines if line['e'] == 'shows')]:
        if line['e'] == 'key':
            # A run of keys counts as a recording tells it: its first and its last.
            ends = {line['t'], line.get('until', line['t'])}
            touches += [[at, 'key', 'keyboard', 1, 0] for at in sorted(ends)]
        elif line['e'] in HANDS:
            region = next((region for name, region in REGIONS if line['on'].startswith(name)), 'screen')
            touches.append([line['t'], line['e'], region, 1, 0])
        elif line['e'] == 'shows' and line['a'] is not None:
            changes.append([line['t'], 0, 'terminal', 100])
    return {'what': gaps.RECORDING, 'about': 'Made by measured.py of what the app wrote down. No text.',
            'version': gaps.RECORDING_VERSION, 'window': [device.get('w', 1376), device.get('h', 1032)],
            'parts': fronts_of(lines),
            'touches': sorted(touches), 'changes': changes, 'pauses': []}


def together(recordings):
    """Several files as one recording: each a part that begins after the last."""
    whole, shift = None, 0
    for one in recordings:
        moved = {name: [[*(at + shift for at in entry)] if name == 'parts' else [entry[0] + shift, *entry[1:]]
                        for entry in one[name]] for name in ('parts', 'touches', 'changes')}
        whole = {**one, **moved} if whole is None else \
            {**whole, **{name: whole[name] + moved[name] for name in moved}}
        shift = max((until for _, until in whole['parts']), default=shift) + 1000 * int(gaps.LONGEST)
    return whole


def paths_of(names):
    for name in names:
        path = Path(name)
        yield from sorted(path.glob('measure-*.jsonl')) if path.is_dir() else [path]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('files', nargs='+')
    parser.add_argument('--json', help='where to write every answer')
    parser.add_argument('--fit', help='where to write what fit.py reads')
    arguments = parser.parse_args()
    try:
        files = [(path, read(path)) for path in paths_of(arguments.files)]
    except (NotMeasured, OSError) as error:
        sys.exit(str(error))
    if not files:
        sys.exit('no file of the app here')
    # By when they were written, whatever they are called.
    files.sort(key=lambda file: file[1][0]['at'])
    rounds = [one for path, lines in files for one in rounds_of(path, lines)]
    print(report(rounds))
    if arguments.json:
        told = [{'round': at, **answer} for at, one in enumerate(units(rounds)[0], 1) for answer in one.answers]
        Path(arguments.json).write_text(''.join(json.dumps(one) + '\n' for one in told), encoding='utf-8')
    if arguments.fit:
        work = together([at_work(path, lines) for path, lines in files])
        Path(arguments.fit).write_text(json.dumps(work) + '\n', encoding='utf-8')
        print(f'wrote {arguments.fit}: real work, for fit.py')


if __name__ == '__main__':
    main()
