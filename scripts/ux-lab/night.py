"""One night: rounds of successive halving, then a last round on fresh seeds.

The state is a folder, so that a night can run on one machine or as shards:

    night.json               designs, rounds, rankings, notes
    round-1/shard-*.jsonl    what each shard ran, and what it did not
    round-1/records.jsonl    the merged records

Every design of a round meets the same settings (task, device, person, seed),
and so does the baseline program. Designs are ranked on the seeds of the rank
rounds only. The last round runs the finalists on seeds that no ranking ever
used, and only that round is reported as their result.
"""
import json
from math import gcd
from pathlib import Path

import genome
import jobs as work
import stats

BASELINE = '2c5fd08'
AGAIN = 'again'
#: Seeds of night n: n*1000+1.. rank, n*1000+501.. report.
SEEDS_A_NIGHT, REPORT_SEEDS_FROM = 1000, 500
#: Runs of the same setting that must give the same record.
REPEATS = 3
FINALISTS = 12


def read(path):
    return json.loads(Path(path).read_text(encoding='utf-8'))


def write(path, value):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    partial = path.with_suffix('.partial')
    partial.write_text(json.dumps(value, ensure_ascii=False, indent=1) + '\n', encoding='utf-8')
    partial.replace(path)


def lines(path):
    with Path(path).open(encoding='utf-8') as file:
        return [json.loads(line) for line in file if line.strip()]


def pairs(devices, persons):
    """Every device with every person, so that neighbours differ in both."""
    found, seen = [], set()
    at = 0
    while len(found) < len(devices) * len(persons):
        for shift in range(len(persons)):
            pair = devices[at % len(devices)], persons[(at + shift) % len(persons)]
            if pair not in seen:
                break
        if pair in seen:  # this device met everybody
            at += 1
            continue
        seen.add(pair)
        found.append(pair)
        at += 1
    return found


def settings_for(tasks, devices, persons, seeds, start=0):
    """Each seed runs every task once. The device and the person rotate, so
    that a task meets all of them within as many seeds as there are pairs."""
    both = pairs(devices, persons)
    step = next(n for n in range(5, 5 + 2 * len(both) + 2) if gcd(n, len(both)) == 1)
    return [[task, *both[(index + (start + turn) * step) % len(both)], seed]
            for turn, seed in enumerate(seeds) for index, task in enumerate(tasks)]


def first_settings(tasks, devices, persons, base, turns=1):
    """Two tasks on two devices, `turns` times: each time with new seeds, and
    with the next person for each pair, so that one slip sends no design home."""
    pairs_of_them = [(device, task) for device in devices[:2] for task in tasks[:2]]
    return [[task, device, persons[(index + turn) % len(persons)], base + 1 + turn * len(pairs_of_them) + index]
            for turn in range(turns) for index, (device, task) in enumerate(pairs_of_them)]


def plan(space_file, defaults, weights, night, count, named, previous, commit, sizes=None, seeds=(2, 6, 24, 48)):
    """The night's designs and its first round. `seeds`: of the rounds after
    the first, and the more that the best-ranked design gets in the last."""
    space = genome.Space(space_file, defaults)
    notes = []
    if space.absent:
        notes.append('fields of space.json this lab does not have: ' + ', '.join(space.absent))
    if space.unsearched:
        notes.append('fields of the lab that space.json gives no values for, so never changed: '
                     + ', '.join(space.unsearched))
    designs = genome.propose(space, count, named, previous, stats.seeded('designs', night), notes)
    controls = [key for key, entry in designs.items() if entry['role'] == 'control']
    tasks = [task for task in weights if weights[task] > 0]
    first = [task for task in space_file.get('first_round', []) if task in tasks]
    first += [task for task in sorted(tasks, key=lambda task: -weights[task]) if task not in first]
    total = len(designs)
    sizes = sizes or [max(total // 4, FINALISTS), max(total // 16, FINALISTS), min(FINALISTS, total)]
    base = night * SEEDS_A_NIGHT
    return {
        'schema': 1, 'night': night, 'commit': commit, 'baseline': BASELINE, 'asked': count,
        'defaults': space.defaults, 'space': space_file, 'weights': weights, 'devices': space_file['devices'],
        'persons': space_file['persons'], 'sizes': sizes, 'seeds': list(seeds),
        'always': [genome.design_id({}), *controls], 'designs': designs, 'notes': notes,
        'rounds': [{'number': 1, 'kind': 'rank', 'designs': list(designs),
                    'settings': first_settings(first, space_file['devices'], space_file['persons'], base,
                                               space_file.get('first_turns', 1))}],
    }


def round_of(night, number):
    for entry in night['rounds']:
        if entry['number'] == number:
            return entry
    raise ValueError(f'round {number} is not planned yet: merge round {number - 1} first')


def jobs_of(night, number):
    """The baseline first, then setting by setting: a night cut short has
    finished whole settings with every design on them."""
    entry = round_of(night, number)
    today = genome.design_id({})
    deep = entry.get('deep', {'settings': [], 'designs': []})
    made = [work.job('baseline', BASELINE, None, setting) for setting in [*entry['settings'], *deep['settings']]]
    for part in (entry, deep):
        for index, setting in enumerate(part['settings']):
            for key in part['designs']:
                made.append(work.job('lab', key, night['designs'][key]['design'], setting))
            if index < part.get('repeats', 0):
                made.append(work.job('lab', AGAIN, night['designs'][today]['design'], setting))
    return made


def compact(record):
    """What the ranking and the report need: the steps become seconds by kind."""
    kept = {name: value for name, value in record.items() if name not in ('steps', 'design')}
    by_kind = {}
    for step in record.get('steps', []):
        by_kind[step[0]] = by_kind.get(step[0], 0.0) + step[1]
    if by_kind:
        kept['spent'] = {kind: round(seconds, 2) for kind, seconds in by_kind.items()}
    return kept


def run_shard(folder, number, runner, index=1, count=1):
    """Runs one shard of a round and writes its lines as they come. A shard
    started again goes on where it stopped."""
    folder = Path(folder)
    planned = work.shard_of(jobs_of(read(folder / 'night.json'), number), index, count)
    path = folder / f'round-{number}' / f'shard-{index:03}.jsonl'
    path.parent.mkdir(parents=True, exist_ok=True)
    had = set()
    if path.exists():
        whole = [line for line in path.read_text(encoding='utf-8').split('\n')[:-1]]
        kept = [line for line in whole if 'shard' not in json.loads(line)]
        path.write_text(''.join(line + '\n' for line in kept), encoding='utf-8')
        had = {work.key_of(json.loads(line)) for line in kept}
    left = [one for one in planned if work.key_of(one) not in had]
    with path.open('a', encoding='utf-8') as file:
        def take(record):
            file.write(json.dumps(compact(record), ensure_ascii=False) + '\n')
            file.flush()
        not_run = runner.run(left, take)
        summary = {'shard': index, 'of': count, 'planned': len(planned), 'not_run': not_run}
        file.write(json.dumps(summary) + '\n')
    return summary


def gather(folder, night, number):
    """The records of a round by key, and notes on what is missing."""
    records, shards, notes = {}, {}, []
    for path in sorted((Path(folder) / f'round-{number}').glob('shard-*.jsonl')):
        for line in lines(path):
            if 'shard' in line:
                shards[line['shard']] = line
            else:
                records[work.key_of(line)] = line
    of = max((shard['of'] for shard in shards.values()), default=0)
    silent = [str(index) for index in range(1, of + 1) if index not in shards]
    if silent or not shards:
        notes.append(f'round {number}: no word from shard ' + (', '.join(silent) or 'any'))
    planned = [work.key_of(one) for one in jobs_of(night, number)]
    missing = [key for key in planned if key not in records]
    if missing:
        notes.append(f'round {number}: {len(missing)} of {len(planned)} runs were not run, the time was over')
    wanted = set(planned)
    records = {key: record for key, record in records.items() if key in wanted}
    path = Path(folder) / f'round-{number}' / 'records.jsonl'
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(''.join(json.dumps(records[key], ensure_ascii=False) + '\n'
                            for key in planned if key in records), encoding='utf-8')
    return records, notes, {'planned': len(planned), 'run': len(records), 'not_run': len(missing),
                            'failed': sum('failed' in record for record in records.values())}


def comparable(entry, records):
    """The settings and the designs that were run in full on each other.

    A setting counts when the baseline has it and nine in ten of the designs
    do; a design counts when it has all of these settings.
    """
    def has(key, setting):
        return ('lab', key, *setting) in records

    based = [tuple(setting) for setting in entry['settings']
             if 'failed' not in records.get(('baseline', BASELINE, *setting), {'failed': ''})]
    coverage = {setting: sum(has(key, setting) for key in entry['designs']) for setting in based}
    most = max(coverage.values(), default=0)
    used = [setting for setting in based if most and coverage[setting] >= 0.9 * most]
    whole = [key for key in entry['designs'] if used and all(has(key, setting) for setting in used)]
    return used, whole


def rows_of(key, used, records):
    """The runs of a design against the baseline's, for `stats.Sample`."""
    return [(setting[0], setting[3], stats.compare(records[('lab', key, *setting)],
                                                   records[('baseline', BASELINE, *setting)]))
            for setting in used]


def load(folder, night, kind):
    """Records and compared settings of all merged rounds of a kind."""
    records, used = {}, []
    for entry in night['rounds']:
        if entry['kind'] == kind and 'used' in entry:
            path = Path(folder) / f'round-{entry["number"]}' / 'records.jsonl'
            records.update((work.key_of(record), record) for record in lines(path))
            used += [tuple(setting) for setting in entry['used']]
    return records, used


def merge(folder, number):
    """Combines the shards of a round, ranks, and plans the next round.
    Returns the night; the last round's ranking is made by `report.py`."""
    folder = Path(folder)
    night = read(folder / 'night.json')
    entry = round_of(night, number)
    night['rounds'] = [one for one in night['rounds'] if one['number'] <= number]
    records, notes, counts = gather(folder, night, number)
    used, whole = comparable(entry, records)
    if len(used) < len(entry['settings']):
        notes.append(f'round {number}: compared on {len(used)} of {len(entry["settings"])} settings')
    if number == 1 and min(len({setting[0] for setting in used}), len({setting[1] for setting in used})) < 2:
        notes.append('round 1: fewer than two tasks or two devices were run in full')
    entry.update(used=[list(setting) for setting in used], counts=counts, notes=notes,
                 partly=[key for key in entry['designs'] if key not in set(whole)])
    if not used:
        night['stopped'] = f'round {number} has no setting that both the baseline and the designs ran'
    elif entry['kind'] == 'rank':
        rank(folder, night, entry, whole)
    if used and 'deep' in entry:
        more, both = comparable(entry['deep'], records)
        if set(both) != set(entry['deep']['designs']):
            more = []
        if len(more) < len(entry['deep']['settings']):
            notes.append(f'round {number}: the best design has {len(more)} of {len(entry["deep"]["settings"])} '
                         'further settings')
        entry['deep']['used'] = [list(setting) for setting in more]
    write(folder / 'night.json', night)
    return night


def rank(folder, night, entry, whole):
    """Orders the designs on all rank rounds so far; the best go on."""
    records, used = load(folder, night, 'rank')
    # This round's records are on disk already, its settings in `entry`. A
    # design that always goes on may have missed a part of an earlier round.
    whole = [key for key in whole if all(('lab', key, *setting) in records for setting in used)]
    weights = stats.doable(night['weights'], records.values())
    ranking = []
    for key in whole:
        sample = stats.Sample(rows_of(key, used, records), weights)
        ranking.append({'id': key, 'score': round(stats.score(sample.mean), 5),
                        **{name: round(value, 5) for name, value in zip(stats.METRICS, sample.mean)}})
    ranking.sort(key=lambda one: (-one['score'], one['id']))
    entry['ranking'] = ranking
    number, always = entry['number'], night['always']
    place = {key: index for index, key in enumerate(entry['designs'])}
    last = number == len(night['sizes'])
    size = night['sizes'][number - 1]
    rng = stats.seeded('veto', night['night'], number)
    chosen, out = [], []
    for one in ranking:
        if len(chosen) == size:
            break
        key = one['id']
        if key in always:
            continue
        # A design shown to cause more errors or misses is out, however fast.
        sample = stats.Sample(rows_of(key, used, records), weights)
        means = dict(zip(stats.METRICS, sample.mean))
        veto = stats.judge(sample, rng, 400)['early_veto'] if max(means['errors'], means['missed']) > 0 else []
        if veto:
            out.append({'id': key, 'why': veto})
        else:
            chosen.append(key)
    entry['vetoed'] = out
    base = night['night'] * SEEDS_A_NIGHT
    tasks = [task for task in night['weights'] if night['weights'][task] > 0]
    count = night['seeds'][number - 1]
    deep = None
    if last:
        seeds = range(base + REPORT_SEEDS_FROM + 1, base + REPORT_SEEDS_FROM + 1 + count)
        parts = []
        if chosen:
            space = genome.Space(night['space'], night['defaults'])
            for field, design in space.without_each(night['designs'][chosen[0]]['design']).items():
                key = genome.design_id(design)
                parts.append([field, key])
                night['designs'].setdefault(key, {'design': design, 'name': None, 'role': 'part',
                                                  'origin': f'{chosen[0]} without {field}'})
        going = list(dict.fromkeys([*always, *chosen, *(key for _, key in parts)]))
        following = {'number': number + 1, 'kind': 'report', 'designs': going, 'finalists': chosen,
                     'parts': parts, 'repeats': REPEATS}
        start = 0
        if chosen and len(night['seeds']) > number and night['seeds'][number]:
            # Errors are rare: "no more of them" takes many more runs than time.
            deep = range(seeds.stop, seeds.stop + night['seeds'][number])
            following['deep'] = {'designs': [genome.design_id({}), chosen[0]],
                                 'settings': settings_for(tasks, night['devices'], night['persons'], deep, count)}
    else:
        done = sum(night['seeds'][:number - 1])
        # The first round used one seed for each of its settings.
        seeds = range(base + 101 + done, base + 101 + done + count)
        following = {'number': number + 1, 'kind': 'rank',
                     'designs': [*always, *sorted(chosen, key=place.get)]}
        start = done
    following['settings'] = settings_for(tasks, night['devices'], night['persons'], seeds, start)
    if max(deep or seeds) >= base + (SEEDS_A_NIGHT if last else REPORT_SEEDS_FROM):
        raise ValueError('more seeds than a night has; seeds must never be ranked and reported')
    night['rounds'].append(following)
