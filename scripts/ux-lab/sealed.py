#!/usr/bin/env python3
"""The sealed runs: tasks that no designer has seen (docs/ux-lab.md).

  sealed.py make --folder PRIVATE --situations PRIVATE.py --lab-from REV
      the set: fleets, tasks, seeds, a secret, and what 2c5fd08 does in them
  sealed.py run  --folder PRIVATE --commit REV [--design JSON] [--last HASH]
      builds the commit's product into the trusted lab, runs it, prints totals
  sealed.py log  --folder PRIVATE                  the runs so far, checked
  sealed.py seal --folder PRIVATE --to FILE --key KEY [--new-key]
  sealed.py open --from FILE --folder PRIVATE --key KEY

Only a separate session runs this, from a checkout of the trusted lab. What
`run` and `log` print on standard output may be passed on; what they say on
standard error, and every file in PRIVATE, may not.
"""
import argparse
import fcntl
import hashlib
import hmac
import importlib.util
import json
import os
from pathlib import Path
import random
import secrets
import shutil
import subprocess
import sys
import tempfile
import threading

import genome
import jail
import jobs as work
import lab as labs
import night as nights
import situations
import stats
import submission
import vault
from vault import Refused

#: The least a set must have.
KINDS, SEEDS = 12, 5
#: What it should have: errors are rare, and "no more of them" takes many runs.
ENOUGH = 20
#: Runs of the baseline that are tried again before a submission runs.
REPEATS = 3
#: No number of an answer is higher: three times 2c5fd08's time, or three errors
#: in each run, is lost by far, and how far would only be room for a message.
TOLD = 3.0
#: What counts of a record, and the most that a lab can mean by it.
COUNTS, MANY, DAY = ('taps', 'keys', 'scrolls', 'missed'), 1000, 86400
ABOUT = ('program', 'id', *work.SETTING, 'wall', 'retried')
#: The open task that each kind of goal is weighed like. The weight of a goal
#: is shared by its situations, so that their number does not change it.
LIKE = {'answer': 'clear-ten', 'catch_up': 'morning', 'find': 'find-back', 'compare': 'compare', 'start': 'start-agent',
        'prompt': 'prompt-ja', 'copy': 'copy-line', 'link': 'open-link', 'recover': 'recover'}


def say(*words):
    print(*words, file=sys.stderr, flush=True)


# ---- the lab processes

class Pipes:
    """Texts that can be read once and are nowhere on the disk. They are all
    in before the program starts: under its clock nothing outside of the lab
    happens, so it would not wait for the rest."""

    def __init__(self, texts):
        self.names, self.reads = [], []
        for text in texts:
            data = text.encode()
            read, write = os.pipe()
            jail.give(read)
            self.reads.append(read)
            self.names.append(f'/dev/fd/{read}')
            with os.fdopen(write, 'wb') as file:
                if fcntl.fcntl(write, fcntl.F_SETPIPE_SZ, max(len(data), 1)) < len(data):
                    raise Refused(f'a task of {len(data)} bytes does not fit into a pipe')
                file.write(data)

    def close(self):
        """Our ends, once the program has its own."""
        for read in self.reads:
            os.close(read)


def start(folder, variables, pipes, test='ux_lab::tests::lab'):
    """A lab process in the room of jail.py, its output on a pipe."""
    room = tempfile.mkdtemp(prefix='ux-')
    try:
        process = labs.start_jailed(folder, variables, room, test, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                    stderr=subprocess.STDOUT, pass_fds=pipes.reads, start_new_session=True)
    finally:
        pipes.close()
    threading.Thread(target=lambda: (process.wait(), os.rmdir(room)), daemon=True).start()
    return process


class Runner(work.Runner):
    """Runs jobs in the room. The tasks go in through pipes, so there is no
    file of the set to find, and each job has a name drawn for this process
    alone: a printed record without that name is no record."""

    def __init__(self, programs, folder, **options):
        super().__init__(programs, **options)
        self.folder = folder

    def process(self, jobs, record, retried):
        names = [secrets.token_hex(8) for _ in jobs]
        shown = [{**one, 'task': name} for one, name in zip(jobs, names)]
        back = dict(zip(names, jobs))
        tasks = Pipes([(self.folder / 'setups' / one['setup']).read_text(encoding='utf-8') for one in jobs])
        lines = ''.join(json.dumps({
            'design': one['design'], 'name': '-', 'task': one['task'], 'device': one['full_device'],
            'person': one['person'], 'seed': one['seed'], 'setup': setup}) + '\n' for one, setup in zip(shown, tasks.names))
        listing = Pipes([lines])
        tasks.reads += listing.reads
        process = start(self.programs[jobs[0]['program']], {'YEBISU_UX_JOBS': listing.names[0]}, tasks)
        return self.read(process, shown, lambda one, result: record(back[one['task']], result), retried)


def describe(folder, design=None, task=None):
    """What a lab says of a design (None: it takes it), or a task it makes."""
    pipes = Pipes([] if design is None else [genome.canonical(design) + '\n'])
    variables = {'YEBISU_UX_DESIGNS': pipes.names[0]} if design is not None else {'YEBISU_UX_SETUP': task}
    process = start(folder, variables, pipes, 'ux_lab::describe::describe')
    output = process.communicate()[0].decode('utf-8', 'replace').splitlines()
    word = 'REFUSED ' if design is not None else 'SETUP '
    found = [json.loads(line.split(word, 1)[1]) for line in output if word in line]
    if process.returncode or not any('DESIGN ' in line for line in output) or (task and not found):
        raise Refused('the lab does not describe itself:\n' + '\n'.join(output)[-2000:])
    return found[0] if found else None


def program(commit, trusted, seed_from=None):
    """The lab of a commit's product, built once in the room of jail.py."""
    name = f'{commit[:12]}-{labs.stamp_of(trusted)}'
    base = labs.WORK / name
    if (base / 'lab').exists():
        return base
    if seed_from and not (base / 'build').exists():
        base.mkdir(parents=True, exist_ok=True)
        labs.run('cp', '-a', seed_from / 'build', base / 'build')
    say(f'building {commit[:12]} ...')
    done = subprocess.run([sys.executable, str(labs.HERE / 'lab.py'), 'build', '--fast', '--jail', '--commit', commit,
                           '--lab-from', trusted, '--name', name], capture_output=True, text=True,
                          env=dict(os.environ, YEBISU_UX_WORK=str(labs.WORK)))
    shutil.rmtree(base / 'export', ignore_errors=True)
    if seed_from:  # the next build must start from the baseline's folder, not from this one
        shutil.rmtree(base / 'build', ignore_errors=True)
    if done.returncode:
        raise Refused('the commit does not build in the trusted lab. Nothing was counted.\n' + done.stderr[-6000:])
    return base


def commit_of(revision):
    try:
        return labs.commit_of(revision)
    except subprocess.CalledProcessError:
        raise Refused(f'this repository has no commit {revision}; fetch it first') from None


def trusted_checkout(commit):
    """This program, and what it starts outside of the room, must themselves be
    those of the trusted commit."""
    where = 'scripts'
    changed = submission.git('diff', '--name-only', commit, '--', where)
    strange = submission.git('ls-files', '--others', '--exclude-standard', '--', where)
    if changed or strange:
        raise Refused(f'{where} of this checkout is not that of {commit[:12]}: ' + ' '.join((changed + strange).split()))


def room_holds(hidden):
    with tempfile.TemporaryDirectory(prefix='ux-') as folder:
        if why := jail.check(folder, hidden):
            raise Refused(why)


# ---- the set

def draw(secret, *what):
    """A number below 2^53 that only the secret gives."""
    return int.from_bytes(hmac.new(secret.encode(), ':'.join(map(str, what)).encode(), 'sha256').digest()[:8]) >> 11


def load(path):
    spec = importlib.util.spec_from_file_location('private_situations', path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def known(setup, public):
    """The share of this situation's words that stand in the public files."""
    words = {seat.title for seat in situations.Situation(setup, None).seats() if seat.app}
    for seat in situations.Situation(setup, None).seats():
        for step in seat.agent['plan']:
            words.update(line.strip() for line in step.get('screen', []) if len(line.strip()) > 12)
    return sum(json.dumps(word, ensure_ascii=False)[1:-1] in public or word in public for word in words) / max(len(words), 1)


def settings(value):
    """Every situation with every fleet of it, met by `people` pairs of a
    device and a person in turn. The seed of the person comes from the secret."""
    turns = [(seed, turn) for seed in range(1, value['seeds'] + 1) for turn in range(value['people'])]
    planned = nights.settings_for(list(value['kinds']), list(value['devices']), value['persons'], range(len(turns)))
    return [[kind, device, person, draw(value['secret'], 'person', kind, at), *turns[at]]
            for kind, device, person, at in planned]


def jobs_of(value, program_name, key, design):
    return [{**work.job(program_name, key, design, setting[:4]), 'full_device': value['devices'][setting[1]],
             'setup': value['files'][f'{setting[0]}:{setting[4]}']} for setting in value['settings']]


def weights_of(value):
    """Each kind's share of the weight its goal has in the open score."""
    likes = value['kinds']
    return {kind: value['open_weights'].get(like, 1.0) / list(likes.values()).count(like) for kind, like in likes.items()}


def like(setup):
    goal = setup['goal']
    return 'notice-one' if goal['goal'] == 'answer' and goal['count'] == 1 else LIKE[goal['goal']]


def write_situations(module, value, folder):
    """Every situation from its own chance; `folder` is the baseline's lab."""
    made, files, numbers = {}, {}, list(range(1, len(module.KINDS) * value['seeds'] + 1))
    random.Random(draw(value['secret'], 'names')).shuffle(numbers)
    for kind, build in module.KINDS.items():
        for seed in range(1, value['seeds'] + 1):
            rng = random.Random(draw(value['secret'], 'fleet', kind, seed))
            setup = build(rng, lambda task, rng=rng: describe(folder, task=f'{task}:{rng.getrandbits(53)}')).setup
            if wrong := situations.problems(setup):
                raise Refused(f'{kind}, seed {seed}: ' + '; '.join(wrong))
            name = f's{numbers.pop():03}.json'
            made[name], files[f'{kind}:{seed}'] = setup, name
            if value['kinds'].setdefault(kind, like(setup)) != like(setup):
                raise Refused(f'{kind}: its seeds do not have the same goal')
    value['files'] = files
    return made


def table(value, records, public, made):
    """For the private session alone: does the simulated user cope?"""
    say(f'{"situation":<26}{"like":<13}{"done":>6}{"seconds":>9}{"touches":>9}{"errors":>8}{"missed":>8}{"public words":>14}')
    for kind, goal in value['kinds'].items():
        mine = [record for record in records if record['task'] == kind]
        words = [known(made[value['files'][f'{kind}:{seed}']], public) for seed in range(1, value['seeds'] + 1)]
        mean = [sum(map(what, mine)) / len(mine) for what in
                (stats.finished, stats.seconds, stats.touches, stats.errors, lambda one: one.get('missed', 0))]
        say(f'{kind:<26}{goal:<13}{mean[0]:>6.0%}{mean[1]:>9.1f}{mean[2]:>9.1f}{mean[3]:>8.2f}{mean[4]:>8.2f}'
            f'{sum(words) / len(words):>14.0%}')


def make(arguments):
    folder, source = vault.outside_repositories(arguments.folder), Path(arguments.situations).resolve()
    example = labs.HERE / 'example_situations.py'
    if not arguments.throwaway:
        vault.outside_repositories(source)
        if source.read_bytes() == example.read_bytes():
            raise Refused(f'{example.name} is public: write other situations, or say --throwaway')
    if folder.exists() and any(folder.iterdir()):
        raise Refused(f'{folder} is not empty')
    before = vault.Vault(arguments.continues) if arguments.continues else None
    if before:
        before.check()
        before.settle()
    trusted = commit_of(arguments.lab_from)
    trusted_checkout(trusted)
    room_holds(source)
    module = load(source)
    if len(module.KINDS) < KINDS or arguments.seeds < SEEDS:
        raise Refused(f'a set has at least {KINDS} kinds of situations and {SEEDS} seeds of each')
    space = nights.read(labs.HERE / 'space.json')
    devices = getattr(module, 'DEVICES', space['devices'])
    value = {
        'schema': 1, 'made': vault.now(), 'lab': trusted, 'secret': secrets.token_hex(32), 'throwaway': arguments.throwaway,
        'seeds': arguments.seeds, 'people': arguments.people, 'kinds': {}, 'open_weights': space['tasks'],
        'devices': {one if isinstance(one, str) else one['name']: one for one in devices},
        'persons': getattr(module, 'PERSONS', space['persons'])}
    base = program(commit_of(nights.BASELINE), trusted)
    made = write_situations(module, value, base)
    value['settings'] = settings(value)
    say(f'{len(value["kinds"])} situations x {value["seeds"]} seeds x {value["people"]} people: '
        f'{len(value["settings"])} runs of {nights.BASELINE} ...')
    with tempfile.TemporaryDirectory(prefix='ux-') as at:
        (Path(at) / 'setups').mkdir()
        for name, setup in made.items():
            (Path(at) / 'setups' / name).write_text(vault.canonical(setup), encoding='utf-8')
        records = run_all(arguments, {'baseline': base}, Path(at), jobs_of(value, 'baseline', nights.BASELINE, None))
    public = ''.join(path.read_text(encoding='utf-8') for path in
                     [*labs.HERE.glob('*.py'), *(labs.ROOT / labs.APP / 'src/ux_lab').rglob('*.rs')])
    table(value, records, public, made)
    if broken := [record for record in records if 'failed' in record]:
        raise Refused(f'{len(broken)} runs of the baseline broke, the first one: {broken[0]["task"]}: {broken[0]["failed"]}')
    if sum(map(stats.finished, records)) * 2 < len(records):
        raise Refused('the simulated user fails in half of the runs of the baseline: nothing can be compared')
    if missing := {kind for kind in value['kinds'] if not any(stats.finished(one) for one in records if one['task'] == kind)}:
        say('nobody finishes these; they count only if a design makes them possible: ' + ', '.join(sorted(missing)))
    made_vault = vault.Vault.create(folder, value, made, records, source.read_text(encoding='utf-8'), before)
    print(json.dumps(made_vault.entries()[-1], indent=1))
    say(f'{folder} holds the set. Seal it now, and keep the key somewhere else.')


# ---- a run

def checked(record):
    """What counts of a record. One that no lab writes is a failed run: its
    numbers would otherwise decide, or carry, whatever their writer likes."""
    about = {name: record[name] for name in ABOUT if name in record}
    if 'failed' in record:
        return {**about, 'done': False, 'failed': record['failed']}
    counts, errors = {name: record.get(name) for name in COUNTS}, record.get('errors')
    seconds, idle = record.get('seconds'), record.get('idle_seconds', 0)
    if (type(record.get('done')) is bool and type(errors) is dict and {type(seconds), type(idle)} <= {int, float}
            and 0 <= idle <= seconds <= DAY
            and all(type(count) is int and 0 <= count <= MANY for count in (*counts.values(), *errors.values()))):
        return {**about, 'done': record['done'], 'seconds': seconds, 'idle_seconds': idle, **counts, 'errors': errors}
    return {**about, 'done': False, 'failed': 'a record that no lab writes'}


def run_all(arguments, programs, folder, jobs, keep=lambda record: None):
    """The records in the order of the jobs."""
    found, at = {}, {work.key_of(one): index for index, one in enumerate(jobs)}

    def take(record):
        record = checked(record)
        keep(record)
        found[at[work.key_of(record)]] = record
        if len(found) % 20 == 0 or len(found) == len(jobs):
            say(f'  {len(found)} of {len(jobs)} runs')
    lost = Runner(programs, folder, workers=arguments.workers, batch=arguments.batch, job_seconds=arguments.job_seconds).run(jobs, take)
    if lost:
        raise RuntimeError(f'{lost} runs did not take place')
    return [found[index] for index in range(len(jobs))]


def same(one, other):
    """One run made twice. A lost link can end a frame sooner or later (0.05 s
    of 98 s, once in 26 runs); all else repeats, or the machine is another."""
    return (all(one.get(name) == other.get(name) for name in ('done', 'taps', 'keys', 'scrolls', 'errors', 'missed'))
            and abs(one.get('seconds', 0) - other.get('seconds', 0)) <= 0.01 * other.get('seconds', 0))


def ratio(part):
    """Two digits: more would tell of single runs and not of the design."""
    return {name: stats.math.exp(part[key]) if key == 'value' or not stats.math.isinf(part[key]) else None
            for name, key in (('ratio', 'value'), ('low', 'low'), ('high', 'high'))}


def rounded(value):
    if isinstance(value, dict):
        return {name: rounded(one) for name, one in value.items()}
    return round(min(value, TOLD), 2) if isinstance(value, float) else value


def totals(value, base, records, chance):
    """All that a run gives back."""
    weights = stats.doable(weights_of(value), [*base, *records])
    clusters = [setting[4] for setting in value['settings']]
    rows = [(old['task'], cluster, stats.compare(new, old)) for old, new, cluster in zip(base, records, clusters)]
    judged = stats.judge(stats.Sample(rows, weights), random.Random(chance))

    def rate(side, count):
        rows = [(record['task'], cluster, (float(count(record)),) * len(stats.METRICS)) for record, cluster in zip(side, clusters)]
        return stats.Sample(rows, weights).mean[0]
    goal = {'time': judged['goal']['time'], 'touches': judged['goal']['taps'], 'errors': judged['goal']['errors']}
    if all(goal.values()):
        verdict = 'the goal is shown'
    elif judged['worse'] or judged['veto']:
        verdict = 'worse'
    elif judged['better']:
        verdict = 'better, but the goal is not shown'
    else:
        verdict = 'no difference shown'
    return rounded({
        'runs_each': len(records), 'time': ratio(judged['time']), 'touches': ratio(judged['taps']),
        **{name: {'before': rate(base, count), 'after': rate(records, count)} for name, count in
           (('errors', stats.errors), ('missed', lambda one: one.get('missed', 0)))},
        'goal': goal, 'goal_shown': all(goal.values()), 'verdict': verdict})


def answer(entry, entries, throwaway):
    """A line of the log as the design side gets it."""
    told = {'run': vault.Vault.count(entries[:entry['number'] + 1]), 'of': vault.MOST, 'commit': entry['commit'],
            'design': entry['design'], 'against': nights.BASELINE, 'totals': entry['totals'], 'log': entry['hash']}
    return {'throwaway': 'the set is public, this says nothing', **told} if throwaway else told


def design_of(text):
    """The fields to set, None for the commit's own app."""
    if text is None:
        return None
    try:
        value = json.loads(Path(text).read_text(encoding='utf-8') if Path(text).is_file() else text)
    except (OSError, json.JSONDecodeError) as error:
        raise Refused(f'--design is neither a design nor a file with one: {error}') from None
    if isinstance(value, dict) and 'design' in value:
        value = value['design']  # a file of designs/
    if not isinstance(value, dict):
        raise Refused('a design is a JSON object of fields')
    return value or None


def run(arguments):
    private = vault.Vault(vault.outside_repositories(arguments.folder))
    with private.held():
        private.check()
        entries, value = private.settle(), private.value
        if arguments.last and arguments.last != entries[-1]['hash']:
            raise Refused('the log does not end with that hash: this copy of the set is older or newer than the last answer')
        design = design_of(arguments.design)
        commit = commit_of(arguments.commit)
        named = hashlib.sha256(genome.canonical(design or {}).encode()).hexdigest()
        for entry in entries:
            if (entry['kind'], entry.get('commit'), entry.get('design')) == ('run', commit, named) and entry['totals']:
                say('this was run already; the same runs would give the same records')
                return print(json.dumps(answer(entry, entries, value['throwaway']), indent=1))
        if private.count(entries) >= vault.MOST:
            raise Refused(f'{vault.MOST} runs were made on this set, and there is no other: more would only teach it')
        trusted_checkout(value['lab'])
        room_holds(private.folder)
        submission.check(value['lab'], commit, arguments.read)
        base = program(commit_of(nights.BASELINE), value['lab'])
        mine = program(commit, value['lab'], base)
        if design and (refused := describe(mine, design)):
            raise Refused(f'the commit does not know this design, nothing was counted: {refused["why"]}')
        old = [json.loads(line) for line in (private.folder / 'baseline.jsonl').read_text(encoding='utf-8').splitlines()]
        again = random.SystemRandom().sample(range(len(old)), REPEATS)
        planned = jobs_of(value, 'baseline', nights.BASELINE, None)
        for index, record in zip(again, run_all(arguments, {'baseline': base}, private.folder, [planned[at] for at in again])):
            if not same(record, old[index]):
                raise Refused(f'{nights.BASELINE} does not repeat its own records on this machine, nothing was counted')
        records = record_run(arguments, private, entries, commit, named, mine, jobs_of(value, 'mine', named, design))
        chance = draw(value['secret'], 'bounds', commit, named)
        entry = private.append({'kind': 'run', 'commit': commit, 'design': named, 'totals': totals(value, old, records, chance)})
        print(json.dumps(answer(entry, private.entries(), value['throwaway']), indent=1))
        say('Seal the folder again: the sealed copy does not know of this run.')


def record_run(arguments, private, entries, commit, named, mine, jobs):
    """Runs the submission. From the first record on it counts, however it ends."""
    with (private.begin(entries, commit, named) / 'records.jsonl').open('a', encoding='utf-8') as file:
        def keep(record):
            file.write(vault.canonical(record) + '\n')
            file.flush()
            os.fsync(file.fileno())
        return run_all(arguments, {'mine': mine}, private.folder, jobs, keep)


# ---- the other commands

def show_log(arguments):
    private = vault.Vault(arguments.folder)
    with private.held():
        private.check()
        for entry in private.settle():
            print(json.dumps(entry))
    say(f'the chain holds; {private.count(private.entries())} of {vault.MOST} runs are used')


def seal(arguments):
    private, target, key = vault.Vault(arguments.folder), Path(arguments.to).resolve(), Path(arguments.key).resolve()
    if key.parent == target.parent or key.is_relative_to(private.folder) or target.is_relative_to(private.folder):
        raise Refused('the key, the sealed file and the set belong in three places')
    with private.held():
        private.check()
        private.settle()
        if arguments.new_key:
            vault.new_key(key)
        vault.seal(private.folder, target, key)
        print(json.dumps({'sealed': str(target), 'log': private.entries()[-1]['hash']}))


def unseal(arguments):
    private = vault.unseal(getattr(arguments, 'from'), vault.outside_repositories(arguments.folder), arguments.key)
    entries = private.check()
    print(json.dumps({'folder': str(private.folder), 'runs': private.count(entries), 'log': entries[-1]['hash']}))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(required=True)

    def command(name, action, runs=False):
        made = commands.add_parser(name)
        made.set_defaults(action=action)
        made.add_argument('--folder', required=True, help='the private folder, outside of every repository')
        if runs:
            made.add_argument('--workers', type=int, help='lab processes at once (default: the cores)')
            made.add_argument('--batch', type=int, default=6, help='jobs a lab process gets')
            made.add_argument('--job-seconds', type=float, default=900, help='a job that takes longer has failed')
        return made

    made = command('make', make, runs=True)
    made.add_argument('--situations', required=True, help='a private file with KINDS (example_situations.py shows how)')
    made.add_argument('--lab-from', required=True, metavar='REV', help='the commit whose lab is trusted from now on')
    made.add_argument('--seeds', type=int, default=ENOUGH, help=f'fleets of each kind of situation, {SEEDS} or more')
    made.add_argument('--people', type=int, default=2, help='pairs of a device and a person that meet each fleet')
    made.add_argument('--continues', metavar='PRIVATE', help='an older set whose log and used runs go on in this one')
    made.add_argument('--throwaway', action='store_true', help='for a rehearsal: the situations may be public')
    made = command('run', run, runs=True)
    made.add_argument('--commit', required=True, metavar='REV')
    made.add_argument('--design', help='JSON, or a file of designs/; default: the design of the commit')
    made.add_argument('--last', metavar='HASH', help='`log` of the last answer: refuses an older copy of the set')
    made.add_argument('--read', metavar='DIGEST', help='the listed lines of the commit were read')
    command('log', show_log)
    made = command('seal', seal)
    made.add_argument('--to', required=True)
    made.add_argument('--key', required=True, help='a file, kept elsewhere')
    made.add_argument('--new-key', action='store_true', help='write a new key to that file first')
    made = command('open', unseal)
    made.add_argument('--from', required=True)
    made.add_argument('--key', required=True)
    arguments = parser.parse_args()
    try:
        arguments.action(arguments)
    except Refused as why:
        sys.exit(f'refused: {why}')


if __name__ == '__main__':
    main()
