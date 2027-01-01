#!/usr/bin/env python3
"""A night of the UX lab: a thousand whole-app designs, few of which last.

  tournament.py night   --lab DIR --baseline-lab DIR --folder DIR [--designs 1000] [--minutes M]
      every step below on this machine
  tournament.py plan    --lab DIR --baseline-lab DIR --folder DIR [--designs 1000] [--previous best.json]
  tournament.py run     --lab DIR --baseline-lab DIR --folder DIR --round R [--shard i/n] [--minutes M]
  tournament.py merge   --folder DIR --round R        combine the shards, rank, plan the next round
  tournament.py report  --folder DIR                  report.json, report.md, best.json
  tournament.py compare --before-lab DIR --after-lab DIR --folder DIR [--seeds 6]
      the same tasks on two commits, for the pull request

DIR of a lab is what `lab.py build` made (it prints DIR/lab). See
docs/ux-lab.md for the rules and night.py, stats.py and report.py for how
they are kept.
"""
import argparse
import datetime
import json
from pathlib import Path
import subprocess
import sys
import tempfile

import genome
import jobs as work
import lab as labs
import night as nights
import report
import stats

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
#: Night 1 is the day after this one; seeds never come back.
BEFORE_FIRST = datetime.date(2026, 12, 23)
#: Written by the tasks; space.json has the same names until then.
WEIGHTS = ROOT / 'crates/yebisu/src/ux_lab/tasks/weights.json'


def describe(folder, designs=()):
    """What a lab says of its designs: `Design::default()` as JSON (None for a
    commit without designs), and the `designs` it refuses, each with why."""
    with tempfile.TemporaryDirectory(prefix='ux-describe-') as at:
        path = Path(at) / 'designs.jsonl'
        path.write_text(''.join(genome.canonical(design) + '\n' for design in designs), encoding='utf-8')
        process = labs.start(Path(folder).resolve(), {'YEBISU_UX_DESIGNS': str(path)}, test='ux_lab::describe::describe',
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
        output = process.communicate()[0].decode('utf-8', 'replace')
    found = {kind: [json.loads(text) for text in
                    (line.split(f'{kind} ', 1)[1] for line in output.splitlines() if f'{kind} ' in line)]
             for kind in ('DESIGN', 'REFUSED')}
    if process.returncode or len(found['DESIGN']) != 1:
        sys.exit(f'{folder}: the lab does not describe its designs:\n{output[-2000:]}')
    return found['DESIGN'][0], found['REFUSED']


def space_of(folder, space_file):
    """`space.json` with only the values this lab knows, and notes on the rest."""
    defaults, _ = describe(folder)
    if defaults is None:
        sys.exit('the lab under test has no designs')
    single = {genome.canonical({field: value}): (field, value) for field, entry in space_file['fields'].items()
              if field in defaults for value in entry['values']}
    _, refused = describe(folder, [json.loads(text) for text in single])
    fields, notes = dict(space_file['fields']), []
    for one in refused:
        field, value = single[one['design']]
        fields[field] = {**fields[field], 'values': [other for other in fields[field]['values'] if other != value]}
        notes.append(f'{field} = {json.dumps(value)} was not tried: {one["why"]}')
    return {**space_file, 'fields': fields}, defaults, notes


def check(folder, designs):
    _, refused = describe(folder, designs)
    if refused:
        sys.exit('the lab refuses designs:\n' + '\n'.join(f'  {one}' for one in refused[:20]))


def weights_of(space_file):
    if WEIGHTS.exists():
        return nights.read(WEIGHTS)
    return space_file['tasks']


def head_commit():
    result = subprocess.run(['git', 'rev-parse', '--short=8', 'HEAD'], cwd=ROOT, capture_output=True, text=True)
    return result.stdout.strip() or 'unknown'


def runner(arguments, programs):
    return work.Runner(programs, arguments.workers, arguments.batch, arguments.job_seconds, arguments.minutes,
                       arguments.repeats)


def programs_of(arguments):
    return {'lab': arguments.lab, 'baseline': arguments.baseline_lab}


def rehearse(programs, tasks, devices, persons, seed):
    """One run of every name on every program: a task, device or person that
    a lab does not know stops here, not after a night of failures."""
    count = max(len(tasks), len(devices), len(persons))
    settings = [(tasks[i % len(tasks)], devices[i % len(devices)], persons[i % len(persons)], seed)
                for i in range(count)]
    # The lab draws its default design; the baseline has none to choose.
    planned = [work.job(program, 'rehearsal', None, setting) for program in programs for setting in settings]
    records = []
    lost = work.Runner(programs, batch=1).run(planned, records.append)
    bad = [f'  {one["program"]}, {"/".join(map(str, work.setting_of(one)))}: {one["failed"]}'
           for one in records if 'failed' in one]
    if bad or lost:
        sys.exit('the rehearsal failed, no night was planned:\n' + '\n'.join(sorted(bad)[:20]))
    ends = sum(stats.finished(one) for one in records)
    wall = sum(one['wall'] for one in records) / len(records)
    print(f'rehearsal: {len(records)} runs, {ends} reached the goal, {wall:.1f} s each', flush=True)


def plan(arguments):
    folder = Path(arguments.folder)
    if (folder / 'night.json').exists():
        sys.exit(f'{folder} holds a night already')
    space_file, defaults, notes = space_of(arguments.lab, nights.read(arguments.space))
    weights = weights_of(space_file)
    number = arguments.night if arguments.night is not None else (datetime.date.today() - BEFORE_FIRST).days
    previous = nights.read(arguments.previous)['designs'] if arguments.previous and Path(arguments.previous).exists() else []
    night = nights.plan(space_file, defaults, weights, number, arguments.designs, genome.load_named(arguments.named),
                        previous, head_commit(), arguments.sizes, arguments.seeds)
    night['notes'] += notes
    check(arguments.lab, [entry['design'] for entry in night['designs'].values()])
    if not arguments.no_rehearsal:
        rehearse(programs_of(arguments), list(weights), space_file['devices'], space_file['persons'],
                 number * nights.SEEDS_A_NIGHT)
    nights.write(folder / 'night.json', night)
    print(f'night {number}: {len(night["designs"])} designs, {len(nights.jobs_of(night, 1))} runs in round 1')
    for note in night['notes']:
        print('note:', note)


def over(arguments):
    """A night that stopped early has no further rounds; its report says why."""
    state = nights.read(Path(arguments.folder) / 'night.json')
    if 'stopped' in state:
        print('nothing to do, the night stopped:', state['stopped'])
    return state if 'stopped' in state else None


def run(arguments):
    if over(arguments):
        return
    index, count = arguments.shard
    summary = nights.run_shard(arguments.folder, arguments.round, runner(arguments, programs_of(arguments)), index, count)
    print(f'round {arguments.round}, shard {index}/{count}: {summary["planned"] - summary["not_run"]} of '
          f'{summary["planned"]} runs done', flush=True)


def merge(arguments):
    stopped = over(arguments)
    if stopped:
        return stopped
    night = nights.merge(arguments.folder, arguments.round)
    entry = nights.round_of(night, arguments.round)
    counts = entry['counts']
    print(f'round {arguments.round}: {counts["run"]} runs, {counts["failed"]} failed, {counts["not_run"]} not run')
    for note in entry['notes']:
        print('note:', note)
    if 'stopped' in night:
        print('stopped:', night['stopped'])
    elif night['rounds'][-1] is not entry:
        after = night['rounds'][-1]
        print(f'round {after["number"]}: {len(after["designs"])} designs, {len(after["settings"])} settings')
    return night


def make_report(arguments):
    value = report.make(arguments.folder)
    # A void night teaches the next one nothing.
    if value['kind'] == 'night' and not value['void']:
        nights.write(Path(arguments.folder) / 'best.json', {
            'night': value['night'], 'commit': value['commit'], 'winner': value['winner'],
            'designs': [one['design'] for one in value['ranking']]})
    print(f'{Path(arguments.folder) / "report.md"}')
    if value['void']:
        print('void: ' + '; '.join(value['void']))
    elif value['kind'] == 'night':
        print(f'winner: {value["winner"]}', *value['why_no_winner'], sep='; ')


def night(arguments):
    """All rounds here. The time is shared so that every round gets some."""
    plan(arguments)
    left = arguments.minutes
    shares = (0.35, 0.3, 0.4, 1.0)  # of what is left
    number = 1
    while True:
        limits = argparse.Namespace(**vars(arguments))
        limits.minutes = None if left is None else left * shares[min(number, len(shares)) - 1]
        limits.round, limits.shard = number, (1, 1)
        begun = datetime.datetime.now()
        run(limits)
        if left is not None:
            left -= (datetime.datetime.now() - begun).total_seconds() / 60
        state = merge(limits)
        if 'stopped' in state or state['rounds'][-1]['number'] == number:
            break
        number += 1
    make_report(arguments)


def compare(arguments):
    """Two commits on the same settings: one round, nothing is chosen."""
    folder = Path(arguments.folder)
    if (folder / 'night.json').exists():
        sys.exit(f'{folder} holds a comparison already')
    space_file = nights.read(arguments.space)
    weights = weights_of(space_file)
    programs = {'baseline': arguments.before_lab, 'lab': arguments.after_lab}
    design, key = None, genome.design_id({})
    if arguments.design:
        space_file, defaults, _ = space_of(arguments.after_lab, space_file)
        design = genome.Space(space_file, defaults).clean(json.loads(arguments.design))
        check(arguments.after_lab, [design])
        key = genome.design_id(design)
    # Seeds of night 0: no tournament ever ranks on them.
    settings = nights.settings_for(list(weights), space_file['devices'], space_file['persons'],
                                   range(1, arguments.seeds + 1))
    if not arguments.no_rehearsal:
        rehearse(programs, list(weights), space_file['devices'], space_file['persons'], 0)
    today = genome.design_id({})
    entry = {'design': None, 'name': 'today', 'origin': 'default', 'role': 'today'}
    designs = {today: entry, key: {**entry, 'design': design, 'name': arguments.after}}
    nights.write(folder / 'night.json', {
        'schema': 1, 'kind': 'compare', 'night': 0, 'commit': arguments.after, 'baseline': arguments.before,
        'after': key, 'weights': weights, 'notes': [], 'designs': designs,
        'rounds': [{'number': 1, 'kind': 'report', 'designs': [key], 'settings': settings}]})
    arguments.round, arguments.shard = 1, (1, 1)
    summary = nights.run_shard(folder, 1, runner(arguments, programs))
    print(f'{summary["planned"] - summary["not_run"]} of {summary["planned"]} runs done')
    nights.merge(folder, 1)
    make_report(arguments)


def shard(text):
    index, _, count = text.partition('/')
    index, count = int(index), int(count)
    if not 1 <= index <= count:
        raise argparse.ArgumentTypeError('i/n with 1 <= i <= n')
    return index, count


def numbers(text):
    return [int(part) for part in text.split(',')]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(required=True)

    def command(name, action, labs_too=True, runs=False, plans=False):
        made = commands.add_parser(name)
        made.set_defaults(action=action)
        made.add_argument('--folder', required=True, help='where the night is kept')
        if labs_too:
            made.add_argument('--lab', required=True, help='the lab whose designs are tried')
            made.add_argument('--baseline-lab', required=True, help='the lab of commit 2c5fd08')
        if runs:
            made.add_argument('--minutes', type=float, help='stop then; what was not run is reported')
            made.add_argument('--workers', type=int, help='lab processes at once (default: the cores)')
            made.add_argument('--batch', type=int, default=8, help='jobs a lab process gets')
            made.add_argument('--job-seconds', type=float, default=600, help='a job that takes longer has failed')
            made.add_argument('--repeats', type=float, default=0.0,
                              help='the share of questions that several agents ask in the same words (clear-ten)')
        if plans:
            made.add_argument('--space', default=HERE / 'space.json')
            made.add_argument('--no-rehearsal', action='store_true')
        return made

    for name, action, runs in (('plan', plan, False), ('night', night, True)):
        made = command(name, action, runs=runs, plans=True)
        made.add_argument('--designs', type=int, default=1000)
        made.add_argument('--night', type=int, help='default: days since the first; decides all seeds')
        made.add_argument('--named', default=HERE / 'designs')
        made.add_argument('--previous', help='best.json of the last night')
        made.add_argument('--sizes', type=numbers, help='designs that go on after each rank round, e.g. 250,60,12')
        made.add_argument('--seeds', type=numbers, default=(2, 6, 24, 48),
                          help='seeds of the rounds after the first, and the more the best design gets')
    made = command('run', run, runs=True)
    made.add_argument('--round', type=int, required=True)
    made.add_argument('--shard', type=shard, default=(1, 1), metavar='i/n')
    made = command('merge', merge, labs_too=False)
    made.add_argument('--round', type=int, required=True)
    command('report', make_report, labs_too=False)
    made = command('compare', compare, labs_too=False, runs=True, plans=True)
    made.add_argument('--before-lab', required=True)
    made.add_argument('--after-lab', required=True)
    made.add_argument('--before', required=True, help='its commit, for the report')
    made.add_argument('--after', required=True)
    made.add_argument('--design', help='JSON; default: the default design of the commit')
    made.add_argument('--seeds', type=int, default=6)
    arguments = parser.parse_args()
    arguments.action(arguments)


if __name__ == '__main__':
    main()
