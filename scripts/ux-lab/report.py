"""What a night, or a comparison of two commits, says: JSON for the public
page and Markdown for a pull request, from the same numbers.

Usage: report.py FOLDER     writes FOLDER/report.json and FOLDER/report.md
"""
import datetime
import math
from pathlib import Path
import sys

import genome
import jobs as work
import night as nights
import stats

STAMP = 'Simulated, public timing data; chooses designs, is not the result.'
RESULT = "The result is the owner's own time, taps and mistakes on a real iPad, old build against new."
MODELLED = [
    'the person: noticing, reading, deciding, aiming and slipping, from public timing data',
    'the software keyboard, its row of keys, the input method, the edit menu and the search panel (UIKit)',
    'fonts: Inter stands in for SF, Noto Sans CJK JP for Hiragino',
    'hosts and agents: simulated at the socket, with invented content',
]
REAL = ("The app's own views, layout, hit testing, gestures, input path, connection worker and polls run "
        'unchanged, drawn by GPUI in simulated time.')
SHOWN = 20


def clean(value, digits=4):
    """JSON has no infinity: a bound that does not exist is null."""
    return None if value is None or math.isinf(value) or math.isnan(value) else round(value, digits)


def ratio(part):
    return {'ratio': clean(math.exp(part['value'])),
            **{name: clean(math.exp(part[name])) if not math.isinf(part[name]) else None for name in ('low', 'high')}}


def more(part):
    return {'more': clean(part['value']), 'low': clean(part['low']), 'high': clean(part['high'])}


def told(judged):
    """One judged design in words the page can show."""
    return {'runs': judged['runs'], 'seeds': judged['seeds'], 'score': clean(judged['score']),
            'score_low': clean(judged['score_low']),
            **{name: ratio(judged[name]) for name in stats.RATIOS},
            **{name: more(judged[name]) for name in ('errors', 'missed', 'unfinished')},
            **{name: judged[name] for name in ('better', 'veto', 'worse', 'no_worse', 'goal')}}


def mean(values):
    values = list(values)
    return sum(values) / len(values) if values else 0.0


def side(records):
    return {'seconds': clean(mean(stats.seconds(one) for one in records), 2),
            'taps': clean(mean(stats.touches(one) for one in records), 2),
            'errors': clean(mean(stats.errors(one) for one in records), 3),
            'missed': clean(mean(one.get('missed', 0) for one in records), 3),
            'dead_taps': clean(mean(one.get('errors', {}).get('dead_taps', 0) for one in records), 3),
            'wrong_taps': clean(mean(one.get('errors', {}).get('wrong_taps', 0) for one in records), 3),
            'finished': clean(mean(stats.finished(one) for one in records), 3)}


class Round:
    """The last round of a night, or the only one of a comparison."""

    def __init__(self, night, entry, records):
        self.night, self.records = night, records
        self.weights = stats.doable(night['weights'], records.values())
        #: Tasks the simulated user finishes with no design at all.
        self.undone = [task for task, weight in night['weights'].items() if weight and not self.weights[task]
                       and any(record['task'] == task for record in records.values())]
        self.used = [tuple(setting) for setting in entry['used']]
        deep = entry.get('deep', {})
        self.deep, self.further = set(deep.get('designs', [])), [tuple(one) for one in deep.get('used', [])]
        missing = set(entry.get('partly', []))
        self.keys = [key for key in entry['designs'] if key not in missing]

    def settings(self, *keys):
        """The settings all of these designs were run on."""
        return self.used + (self.further if self.deep.issuperset(keys) else [])

    def rows(self, key, against=None, keep=lambda setting: True):
        """Against the baseline program, or against another design."""
        used = [setting for setting in self.settings(key, *filter(None, [against])) if keep(setting)]
        if against is None:
            return nights.rows_of(key, used, self.records)
        return [(setting[0], setting[3], stats.compare(self.records[('lab', key, *setting)],
                                                       self.records[('lab', against, *setting)]))
                for setting in used]

    def judge(self, key, against=None, keep=lambda setting: True, draws=2000):
        rows = self.rows(key, against, keep)
        rng = stats.seeded('report', self.night['night'], key, against)
        return stats.judge(stats.Sample(rows, self.weights), rng, draws)

    def tasks(self, key):
        """Before and after, task by task."""
        found = []
        for task in dict.fromkeys(setting[0] for setting in self.used):
            settings = [setting for setting in self.settings(key) if setting[0] == task]
            judged = self.judge(key, keep=lambda setting, task=task: setting[0] == task, draws=1000)
            found.append({'task': task, 'weight': self.night['weights'].get(task, 1.0), 'runs': len(settings),
                          'before': side([self.records[('baseline', nights.BASELINE, *one)] for one in settings]),
                          'after': side([self.records[('lab', key, *one)] for one in settings]),
                          **{name: ratio(judged[name]) for name in stats.RATIOS},
                          'measured': task not in self.undone, 'worse': judged['worse']})
        return found

    def both(self, key):
        """The runs of the baseline and of a design on the same settings."""
        settings = self.settings(key)
        return ([self.records[('baseline', nights.BASELINE, *one)] for one in settings],
                [self.records[('lab', key, *one)] for one in settings])

    def parts(self, key, by):
        """The same design for each device or each person alone."""
        at = {'device': 1, 'person': 2}[by]
        return [{by: value, **{name: ratio(judged[name]) for name in stats.RATIOS}, 'errors': more(judged['errors'])}
                for value in dict.fromkeys(setting[at] for setting in self.used)
                for judged in [self.judge(key, keep=lambda setting, value=value: setting[at] == value, draws=1000)]]


def spent(records):
    """Where the time goes: mean seconds of a run by kind of step."""
    total = {}
    for record in records:
        for kind, seconds in record.get('spent', {}).items():
            total[kind] = total.get(kind, 0.0) + seconds
    return {kind: clean(seconds / len(records), 2) for kind, seconds in
            sorted(total.items(), key=lambda pair: -pair[1])}


#: The kinds of questions, as the record of a run names them.
KINDS = {'allow': 'let it do something, or not', 'choose': 'choose between explained ways', 'write': 'write an answer'}


def kinds(before, after):
    """What one answer of each kind costs, mean seconds and touches: a design
    can be quick with one kind and slow with another."""
    def of(records, kind):
        costs = [cost for one in records for cost in one.get('answers', []) if cost['kind'] == kind]
        return {'answers': len(costs), **{name: clean(mean(cost[name] for cost in costs), 2)
                                          for name in ('seconds', 'touches')}}
    found = [{'kind': kind, 'before': of(before, kind), 'after': of(after, kind)} for kind in KINDS]
    return [one for one in found if one['before']['answers'] and one['after']['answers']]


def failures(night, folder):
    """Every design with crashed or timed-out runs, with the first reason."""
    found = {}
    for entry in night['rounds']:
        path = Path(folder) / f'round-{entry["number"]}' / 'records.jsonl'
        for record in nights.lines(path) if path.exists() else []:
            if 'failed' in record or record.get('retried'):
                one = found.setdefault(record['id'], {'id': record['id'], 'failed': 0, 'after_retry': 0, 'why': None})
                one['failed' if 'failed' in record else 'after_retry'] += 1
                one['why'] = one['why'] or record.get('failed')
    return sorted(found.values(), key=lambda one: (-one['failed'], one['id']))


def learnt(folder, night):
    """Which field values help, from the first round: all designs, few settings."""
    entry = night['rounds'][0]
    if entry['kind'] != 'rank' or not entry.get('ranking'):
        return []
    designs = {key: night['designs'][key]['design'] for key in entry['designs']}
    rows = {one['id']: [one[name] for name in stats.METRICS] for one in entry['ranking']}
    space = genome.Space(night['space'], night['defaults'])
    pairs = [(field, value) for field, values in space.values.items()
             for value in values if value != space.defaults[field]]
    told_effects = []
    for one in stats.effects(designs, rows, pairs):
        def bounds(name, turn, one=one):
            part = one[name]
            width = 1.645 * part['error']
            return [clean(turn(part['value'] + by)) for by in (0, -width, width)]
        told_effects.append({
            'field': one['field'], 'value': one['value'], 'instead_of': night['defaults'][one['field']],
            'designs': one['designs'], 'time': bounds('time', math.exp), 'taps': bounds('taps', math.exp),
            'errors': bounds('errors', float), 'missed': bounds('missed', float),
            'clear': [name for name in stats.METRICS if one[name]['clear']]})
    return sorted(told_effects, key=lambda one: (not one['clear'], (one['time'][0] or 1) * (one['taps'][0] or 1)))


def void_reasons(night, last, judged):
    """Why the ranking may not be used. An empty list: it may."""
    reasons = []
    if 'stopped' in night:
        reasons.append(night['stopped'])
    controls = {entry['name']: key for key, entry in night['designs'].items() if entry['role'] == 'control'}
    for name in ('hidden-waiting', 'tiny-targets'):
        key = controls.get(name)
        if key is None or key not in judged:
            reasons.append(f'the control design {name} was not run')
        elif not judged[key]['worse'] or judged[key]['better']:
            reasons.append(f'the control design {name} is not clearly worse than {night["baseline"]}: '
                           'the simulated user does not fail the way a person fails')
    if last is None:
        return [*reasons, 'the last round was not run']
    base = [last.records.get(('baseline', nights.BASELINE, *setting)) for setting in last.used]
    lost = sum(record is None or not stats.finished(record) for record in base)
    if lost * 2 > len(base):
        reasons.append(f'the simulated user did not reach the goal in {lost} of {len(base)} runs of the baseline')
    different = 0
    for (program, key, *setting), record in last.records.items():
        if key == nights.AGAIN:
            twin = last.records.get(('lab', genome.design_id({}), *setting), record)
            different += any(record.get(name) != twin.get(name) for name in ('seconds', 'taps', 'keys', 'errors'))
    if different:
        reasons.append(f'{different} runs gave another record when run again with the same seed')
    return reasons


def build(folder):
    """The whole report of a folder as one JSON value."""
    folder = Path(folder)
    night = nights.read(folder / 'night.json')
    entry = night['rounds'][-1]
    last = None
    if entry['kind'] == 'report' and entry.get('used'):
        last = Round(night, entry, nights.load(folder, night, 'report')[0])
    counts = [dict(one['counts'], round=one['number'], designs=len(one['designs']),
                   settings=len(one['settings']), in_full=len(one['designs']) - len(one['partly']))
              for one in night['rounds'] if 'counts' in one]
    value = {
        'schema': 1, 'kind': night.get('kind', 'night'), 'stamp': STAMP, 'result': RESULT, 'real': REAL,
        'modelled': MODELLED, 'night': night['night'], 'made': datetime.date.today().isoformat(),
        'commit': night['commit'], 'baseline': night['baseline'], 'weights': night['weights'],
        'goal': {'time': 1 / 3, 'taps': 1 / 2, 'errors_margin': stats.MARGIN, 'level': stats.LEVEL},
        'rounds': counts, 'failed': failures(night, folder), 'undone_tasks': last.undone if last else [],
        'notes': [*night['notes'], *(note for one in night['rounds'] for note in one.get('notes', [])),
                  *(['the lab gives no idle_seconds: the seconds of a task include the time before anybody waited']
                    if last and not any('idle_seconds' in one for one in last.records.values()) else [])],
    }
    if value['kind'] == 'compare':
        after = night['after']
        if last is None or after not in last.keys:
            return {**value, 'after': after, 'void': ['the comparison was not run in full']}
        return {**value, 'after': after, 'compared': told(last.judge(after)), 'tasks': last.tasks(after),
                'kinds': kinds(*last.both(after)),
                'devices': last.parts(after, 'device'), 'persons': last.parts(after, 'person'), 'void': []}
    return {**value, **of_night(folder, night, entry, last)}


def of_night(folder, night, entry, last):
    today = genome.design_id({})
    judged = {key: last.judge(key) for key in last.keys} if last else {}
    finalists = [key for key in entry.get('finalists', []) if key in judged]

    def line(key):
        one = night['designs'][key]
        return {'id': key, 'name': one['name'], 'origin': one['origin'], 'design': one['design'],
                'role': one['role'], **told(judged[key])}

    candidate = next(iter(entry.get('finalists', [])), None)
    void = void_reasons(night, last, judged)
    winner, why = None, []
    if candidate is None:
        why = ['no design came through the rank rounds']
    elif candidate not in judged:
        why = ['the best-ranked design was not run in full in the last round']
    else:
        mine, versus = judged[candidate], last.judge(candidate, today) if today in judged else None
        if not mine['better']:
            why.append(f'not shown to be better than {night["baseline"]} on fresh seeds')
        if mine['veto']:
            why.append('more ' + ' and '.join(mine['veto']) + ' than the baseline')
        elif not mine['no_worse']:
            why.append('errors or missed agents not shown to stay within the margin')
        if versus is None or versus['score_low'] <= 0:
            why.append("not shown to be better than today's app of this commit")
        if not void and not why:
            winner = candidate
    first = night['rounds'][0]
    reached = {key: one['number'] for one in night['rounds'] for key in one['designs']}
    value = {
        'asked': night['asked'], 'designs': len(first['designs']),
        'ran': len(first['designs']) - len(first.get('partly', first['designs'])),
        'void': void, 'winner': winner, 'candidate': candidate, 'why_no_winner': [] if winner else why,
        'ranking': [dict(line(key), rank=place) for place, key in enumerate(finalists, start=1)],
        'today': line(today) if today in judged else None,
        'controls': [line(key) for key in judged if night['designs'][key]['role'] == 'control'],
        'vetoed': [one for each in night['rounds'] for one in each.get('vetoed', [])],
        'learnt': learnt(folder, night),
        'all': [[one['id'], clean(math.exp(one['time'])), clean(math.exp(one['taps'])), clean(one['errors']),
                 clean(one['missed']), reached[one['id']]] for one in first.get('ranking', [])],
    }
    if candidate in judged:
        value['tasks'] = last.tasks(candidate)
        value['devices'], value['persons'] = last.parts(candidate, 'device'), last.parts(candidate, 'person')
        value['against_today'] = told(last.judge(candidate, today)) if today in judged else None
        before, after = last.both(candidate)
        value['spent'] = {'before': spent(before), 'after': spent(after)}
        value['kinds'] = kinds(before, after)
        value['parts'] = []
        for field, key in entry.get('parts', []):
            if key in judged:
                without = last.judge(key, candidate)
                needed = without['score_high'] < 0
                value['parts'].append({'without': field, 'value': night['designs'][candidate]['design'].get(field),
                                       'needed': needed, **told(without)})
    return value


def shown(part, digits=2):
    """1.00 (0.95 to 1.05), or what is known of it."""
    low, high = (f'{part[name]:.{digits}f}' if part[name] is not None else '?' for name in ('low', 'high'))
    middle = part.get('ratio', part.get('more'))
    return f'{middle:.{digits}f} ({low} to {high})'


def value_text(value):
    return genome.json.dumps(value, ensure_ascii=False)


def design_text(design):
    return ', '.join(f'{name} = {value_text(value)}' for name, value in sorted(design.items())) or "today's app"


def task_table(value, before, after):
    lines = [f'Each pair is {before} → {after}, the mean of a run.', '',
             '| Task | weight | taps + keys | ratio | seconds | ratio | errors | missed | goal reached |',
             '|---|--:|--:|--:|--:|--:|--:|--:|--:|']
    for one in value['tasks']:
        old, new = one['before'], one['after']
        ratios = [shown(one['taps']), shown(one['time'])] if one['measured'] else ['not measured'] * 2
        lines.append(f'| {one["task"]} | {one["weight"]:g} | {old["taps"]:.1f} → {new["taps"]:.1f} | {ratios[0]} '
                     f'| {old["seconds"]:.1f} → {new["seconds"]:.1f} | {ratios[1]} '
                     f'| {old["errors"]:.2f} → {new["errors"]:.2f} | {old["missed"]:.2f} → {new["missed"]:.2f} '
                     f'| {old["finished"]:.0%} → {new["finished"]:.0%} |')
    if value['undone_tasks']:
        lines += ['', 'Not measured, and in no total, because the simulated user finishes them with no design: '
                  + ', '.join(value['undone_tasks']) + '.']
    if value['kinds']:
        lines += ['', 'One answer, from the answer before it:', '', '| The question wants the owner to | answers | taps + keys '
                  '| seconds |', '|---|--:|--:|--:|']
    for one in value['kinds']:
        old, new = one['before'], one['after']
        lines.append(f'| {KINDS[one["kind"]]} | {old["answers"]} → {new["answers"]} | {old["touches"]:.1f} → '
                     f'{new["touches"]:.1f} | {old["seconds"]:.1f} → {new["seconds"]:.1f} |')
    return lines


def head(value, title):
    return [f'# {title}', '', f'**{value["stamp"]}** {value["result"]}', '']


def foot(value):
    runs = sum(one['run'] for one in value['rounds'])
    lost = sum(one['not_run'] for one in value['rounds'])
    failed = sum(one['failed'] for one in value['rounds'])
    lines = ['', '## How to read this', '',
             'Numbers in brackets are one-sided 90 % bounds, from a bootstrap that draws whole seeds. An error is a '
             'wrong answer, an answer to the wrong agent, input nobody asked for, or a run that did not reach its '
             f'goal. {runs} runs, {failed} failed (they count against their design), {lost} not run.', '',
             value['real'] + ' Modelled, not real:', '']
    lines += [f'- {what}' for what in value['modelled']]
    if value['notes']:
        lines += ['', 'Notes:', '', *(f'- {note}' for note in value['notes'])]
    return [*lines, '']


def total(label, one):
    return (f'| {label} | {shown(one["time"])} | {shown(one["taps"])} | {shown(one["errors"])} '
            f'| {shown(one["missed"])} |')


TOTALS = ['| | time ratio | taps + keys ratio | more errors a run | more missed a run |', '|---|--:|--:|--:|--:|']


def markdown(value):
    if value['kind'] == 'compare':
        before, after = value['baseline'], value['commit']
        lines = head(value, f'Before and after: {before} against {after}')
        if value['void']:
            return '\n'.join([*lines, '**No result:** ' + '; '.join(value['void']), *foot(value)])
        lines += [*TOTALS, total('all tasks, weighted', value['compared']), '', *task_table(value, before, after)]
        return '\n'.join([*lines, *foot(value)])
    lines = head(value, f'UX lab, night {value["night"]} ({value["commit"]} against {value["baseline"]})')
    lines += [f'{value["ran"]} of {value["designs"]} designs met every setting of the first round '
              f'({value["asked"]} asked for).', '']
    if value['void']:
        lines += ['**The ranking of this night is void:**', '', *(f'- {why}' for why in value['void']), '']
    names = {one['id']: one['name'] or one['id'] for one in value['ranking']}
    if value['winner']:
        lines += [f'**Best design: {names[value["winner"]]}**, better than {value["baseline"]} and than '
                  "today's app on seeds that never took part in the ranking.", '']
    elif value['why_no_winner']:
        lines += ['**No design to propose tonight:** ' + '; '.join(value['why_no_winner']) + '.', '']
    if value.get('tasks'):
        best = value['ranking'][0]
        goal = best['goal']
        lines += [f'Design {names[best["id"]]}: {design_text(best["design"])}', '',
                  *TOTALS, total('against ' + value['baseline'], best)]
        if value['against_today']:
            lines.append(total("against today's app", value['against_today']))
        lines += ['', 'The goal, in the lab only: ' + '; '.join(
            f'{label}: {"shown" if goal[name] else "not shown"}' for name, label in
            (('time', 'a third of the time'), ('taps', 'half the taps'),
             ('errors', f'no more errors or missed agents (within {stats.MARGIN} a run)'))) + '.', '',
            *task_table(value, value['baseline'], 'new')]
        lines += ['', '### What the design needs', '']
        lines += ['Each field put back to the default, against the whole design:', '',
                  '| without | time ratio | taps ratio | needed |', '|---|--:|--:|---|']
        lines += [f'| {one["without"]} = {value_text(one["value"])} | {shown(one["time"])} | {shown(one["taps"])} '
                  f'| {"yes" if one["needed"] else "not shown"} |' for one in value['parts']]
    if value['ranking']:
        lines += ['', '## Finalists', '',
                  'In the order of the rank rounds; the numbers are from fresh seeds. Only the first can be proposed: '
                  'the others were looked at together, so their numbers are leads for the next night.', '',
                  '| # | design | time ratio | taps ratio | more errors | more missed | what it is |',
                  '|--:|---|--:|--:|--:|--:|---|']
    for one in [*value['ranking'], *([value['today']] if value['today'] else []), *value['controls']]:
        lines.append(f'| {one.get("rank", "")} | {one["name"] or one["id"]} | {shown(one["time"])} | {shown(one["taps"])} '
                     f'| {shown(one["errors"])} | {shown(one["missed"])} | {design_text(one["design"])} |')
    clear = [one for one in value['learnt'] if one['clear']]
    if value['learnt']:
        lines += ['', '## What was learnt', '',
                  f'Fields that clearly changed something over all designs of the first round '
                  f'({len(value["learnt"]) - len(clear)} other values showed no clear change). '
                  'The first round has two tasks and two devices, so these are leads.', '']
    if clear:
        lines += ['| field | designs | time ratio | taps ratio | more errors | more missed |', '|---|--:|--:|--:|--:|--:|']
    for one in clear[:SHOWN]:
        parts = [{'ratio': one[name][0], 'low': one[name][1], 'high': one[name][2]} for name in
                 ('time', 'taps', 'errors', 'missed')]
        lines.append(f'| {one["field"]} = {value_text(one["value"])} | {one["designs"]} | '
                     + ' | '.join(shown(part) for part in parts) + ' |')
    lines += ['', '## What failed', '']
    lines += [f'- {names.get(one["id"], one["id"])}: {one["failed"]} runs, {one["why"]}'
              for one in value['failed'] if one['failed']][:SHOWN] or ['No run crashed or stood still.']
    if value['vetoed']:
        lines.append(f'- {len(value["vetoed"])} fast designs were taken out for more errors or missed agents: '
                     + ', '.join(one['id'] for one in value['vetoed'][:SHOWN]))
    return '\n'.join([*lines, *foot(value)])


def make(folder):
    value = build(folder)
    nights.write(Path(folder) / 'report.json', value)
    (Path(folder) / 'report.md').write_text(markdown(value), encoding='utf-8')
    return value


if __name__ == '__main__':
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    make(sys.argv[1])
