"""Building blocks for the situations of a sealed set (sealed.py `make`).

This file is public, and so is every word in it. A situation is a function
`(rng, base) -> Situation`: `base(task)` gives a new fleet of the lab for one
of its own tasks, from a seed nobody knows, and the function changes hosts,
questions, times and words. What a private file builds with it is the secret.

The questions look as the programs draw them (ux_lab/tasks/questions.rs).
`tells` of a question are the words that must be read before the answer is
known: as the terminal shows them, each in one row of 54 columns.
"""
import copy
import json

WARM_UP = 6.0
#: The longest any task runs, with room.
LONG = 1500.0
HOME = '/home/owner'


def short(folder):
    """`~/src/api`, as the programs write it."""
    return '~' + folder[len(HOME):] if folder.startswith(HOME) else folder


def pieces(text, most=40):
    """A long text as words that surely stand in one row each."""
    rows, row = [], ''
    for word in text.split(' '):
        if row and len(row) + 1 + len(word) > most:
            rows.append(row)
            row = ''
        row = f'{row} {word}'.strip()
    return [*rows, row]


# ---- questions: (question as fleet.rs has it, what the owner means to answer)

def _asked(message, screen, options, want, tells, kind='permission', notes=(), refuses=True):
    question = {'kind': kind, 'msg': message, 'screen': list(screen), 'options': list(options),
                'notes': list(notes), 'no': len(options) if refuses else None, 'want': want, 'text': None}
    return question, {'after_reading': list(tells), 'option': options[want - 1], 'text': None}


def _means(options, means):
    return {'yes': 1, 'always': 2, 'no': len(options)}[means]


def command(app, text, why, prefix, folder, means, tells=None):
    """May it run this? `means` is `yes`, `always` or `no`."""
    folder = short(folder)
    if app == 'codex':
        screen = ['\x1b[1mWould you like to run the following command?\x1b[0m', '',
                  f'Reason: \x1b[3m{why}\x1b[0m', '', f'$ {text}']
        options = ['Yes, proceed (y)', f"Yes, and don't ask again for commands that start with `{prefix}` (p)",
                   'No, and tell Codex what to do differently (esc)']
        message = f'Approval requested: {text[:24]}...'
    elif app == 'gemini':
        screen = [f'\x1b[1m?  Shell\x1b[0m {text} \x1b[2m[in {folder}] ({why})\x1b[0m', '', text, '',
                  f"Allow execution of: '{text.split(' ')[0]}'?", '']
        options = ['Allow once', 'Allow for this session', 'No, suggest changes (esc)']
        message = 'Action required'
    else:
        screen = ['\x1b[1;34mBash command\x1b[0m', '', f'  {text}', f'  \x1b[2m{why}\x1b[0m', '',
                  'Do you want to proceed?']
        options = ['Yes', f"Yes, and don't ask again for {prefix} commands in {folder}",
                   'No, and tell Claude what to do differently (esc)']
        message = 'Claude needs your permission to use Bash'
    return _asked(message, screen, options, _means(options, means), tells or pieces(text))


def edit(app, file, row, old, new, means):
    """May it change this line?"""
    red, green = f'\x1b[31m {row} - {old}\x1b[0m', f'\x1b[32m {row} + {new}\x1b[0m'
    if app == 'codex':
        screen = ['\x1b[1mWould you like to make the following edits?\x1b[0m', '', f'{file} (+1 -1)', red, green]
        options = ['Yes, proceed (y)', "Yes, and don't ask again for these files (a)",
                   'No, and tell Codex what to do differently (esc)']
        message = 'Codex wants to edit 1 file'
    elif app == 'gemini':
        screen = [f'\x1b[1m?  Edit\x1b[0m {file}', '', red, green, '', 'Apply this change?', '']
        options = ['Allow once', 'Allow for this session', 'Modify with external editor', 'No, suggest changes (esc)']
        message = 'Action required'
    else:
        screen = ['\x1b[1;34mEdit file\x1b[0m', file, '', red, green, '',
                  f'Do you want to make this edit to {file.split("/")[-1]}?']
        options = ['Yes', 'Yes, allow all edits during this session (shift+tab)',
                   'No, and tell Claude what to do differently (esc)']
        message = 'Claude needs your permission to use Edit'
    return _asked(message, screen, options, _means(options, means), [file, new])


def choice(head, ask, options, want, tells=None):
    """One of several ways, each `(words, note)`; `want` counts from 1. Claude only."""
    return _asked('Claude Code needs your attention', [f'\x1b[7m ☐ {head} \x1b[0m', '', f'\x1b[1m{ask}\x1b[0m', ''],
                  [*(words for words, _ in options), 'Type something.'], want, tells or pieces(ask, 24)[:1], 'question',
                  [*(note for _, note in options), ''], refuses=False)


def plan(steps, want):
    """A plan that waits for a go: 1 at once, 2 step by step, 3 not yet. Claude only."""
    screen = ['\x1b[1;34mReady to code?\x1b[0m', '', "Here is Claude's plan:", *(f'  - {step}' for step in steps), '',
              'Would you like to proceed?']
    options = ['Yes, and auto-accept edits', 'Yes, and manually approve edits', 'No, keep planning']
    return _asked('Claude Code needs your approval for the plan', screen, options, want, pieces(steps[0])[:1])


def prose(app, ask, answer, tells):
    """A question in the last message; the owner types `answer`. Not Gemini."""
    codex = app == 'codex'
    question = {'kind': 'question', 'msg': 'Codex is waiting for your reply' if codex else 'Claude is waiting for your input',
                'screen': ['', f'{"•" if codex else "●"} {ask}'], 'options': [], 'notes': [], 'no': None, 'want': None,
                'text': answer}
    return question, {'after_reading': list(tells), 'option': None, 'text': answer}


# ---- the fleet

class Seat:
    """One terminal: `place` is its host and address, as the log names it."""

    def __init__(self, host, space, tab, serial, agent):
        self.host, self.space, self.tab, self.agent = host, space, tab, agent
        self.place = [host['name'], f't{serial}']

    app = property(lambda self: self.agent['app'])
    title = property(lambda self: self.agent['title'])
    folder = property(lambda self: self.space['folder'])


class Situation:
    def __init__(self, setup, rng):
        self.setup, self.rng = copy.deepcopy(setup), rng
        self.meant, self.askers = [], []

    @property
    def hosts(self):
        return self.setup['fleet']['hosts']

    def seats(self):
        found = []
        for host in self.hosts:
            agents = [(space, tab, agent) for space in host['spaces'] for tab in space['tabs'] for agent in tab]
            found += [Seat(host, space, tab, serial, agent) for serial, (space, tab, agent) in enumerate(agents, start=1)]
        return found

    def others(self, fits=lambda seat: True):
        """Agents that are not on the screen at the start, in random order."""
        found = [seat for seat in self.seats()[1:] if seat.app and fits(seat)]
        self.rng.shuffle(found)
        return found

    def work(self, agent, seconds):
        """Goes on printing what this agent prints anyway."""
        own = [step['lines'] for step in agent['plan'] if step['do'] == 'work' and step['lines']]
        lines = own[0] if own else agent['past'][-60:]
        count = min(int(seconds / 4), 300) if lines else 0
        return {'do': 'work', 'secs': seconds, 'lines': [lines[at % len(lines)] for at in range(count)]}

    def quiet(self):
        """Nobody asks: whoever did is at work."""
        for seat in self.seats():
            if any(step['do'] == 'ask' for step in seat.agent['plan']):
                seat.agent['plan'] = [self.work(seat.agent, LONG)]
        return self

    def cut(self, hosts):
        """Only the first `hosts` hosts are left."""
        del self.hosts[hosts:]
        return self

    def reword(self, words):
        """Other names for hosts, projects, files and titles, everywhere."""
        text = json.dumps(self.setup, ensure_ascii=False)
        for old, new in words.items():
            text = text.replace(json.dumps(old, ensure_ascii=False)[1:-1], json.dumps(new, ensure_ascii=False)[1:-1])
        self.setup = json.loads(text)
        return self

    def asks(self, seat, case, after=0.0):
        """`seat` asks, `after` seconds from the start of the task (0: it
        waits already), or so long after its last question was answered."""
        question, meant = case
        again = seat.place in self.askers
        begin = seat.agent['plan'][:-1] if again else []
        seconds = after if again or not after else WARM_UP + after
        before = [self.work(seat.agent, seconds)] if seconds else []
        rest = self.work(seat.agent, LONG)
        seat.agent['plan'] = [*begin, *before, {'do': 'ask', **question}, rest]
        self.meant.append(meant)
        if not again:
            self.askers.append(seat.place)
        return self

    def ends(self, seat, message, failed=False):
        seat.agent['plan'] = [{'do': 'fail' if failed else 'done', 'msg': message}]
        return self

    # ---- what the owner sets out to do

    def _with(self, goal, limit, agents, states=(), text=''):
        self.setup.update(goal=goal, limit_seconds=float(limit), warm_up_seconds=WARM_UP,
                          truth={'agents': agents, 'states': [list(one) for one in states], 'text': text})
        return self

    def answer(self, limit, count=None, reading=False):
        """Answers whoever asks; `reading`: the first agent, meanwhile."""
        return self._with({'goal': 'answer', 'count': count or len(self.meant), 'meant': self.meant,
                           'reading': self.seats()[0].title if reading else None}, limit, self.askers)

    def recover(self, down, limit):
        """The host on the screen is away `down` (from, until) of the task."""
        self.hosts[0]['down'] = [[WARM_UP + begin, WARM_UP + end] for begin, end in down]
        return self._with({'goal': 'recover', 'host': self.hosts[0]['name'], 'meant': self.meant}, limit, self.askers)

    def catch_up(self, limit):
        """Tells who finished, failed or waits."""
        names = {'ask': 'waiting', 'done': 'finished', 'fail': 'failed'}
        found = [(seat, names.get(seat.agent['plan'][0]['do'])) for seat in self.seats() if seat.app and seat.agent['plan']]
        found = [(seat, state) for seat, state in found if state]
        return self._with({'goal': 'catch_up', 'states': ['waiting', 'failed', 'finished']}, limit,
                          [seat.place for seat, _ in found], [(seat.title, state) for seat, state in found])

    def find(self, seat, hint, limit=120, back=True):
        """Opens the agent these words belong to, and then the first again."""
        return self._with({'goal': 'find', 'hint': hint, 'back': back}, limit, [seat.place])


def problems(setup):
    """What the lab would not say clearly, or would run and count wrongly."""
    found = []
    seats = Situation(setup, None).seats()
    places = [seat.place for seat in seats]
    names = [host['name'] for host in setup['fleet']['hosts']]
    goal, truth = setup['goal'], setup['truth']
    if len(set(names)) != len(names):
        found.append('two hosts have one name')
    if not seats or not seats[0].app:
        found.append('no agent is on the screen at the start')
    if lost := [place for place in truth['agents'] if list(place) not in places]:
        found.append(f'the truth names terminals that are not there: {lost[:3]}')
    asks = [step for seat in seats for step in seat.agent['plan'] if step['do'] == 'ask']
    if goal['goal'] in ('answer', 'recover'):
        if len(asks) != len(goal['meant']):
            found.append(f'{len(asks)} questions, but {len(goal["meant"])} answers are known')
        if goal.get('count', 1) > len(asks):
            found.append('fewer questions than the goal counts')
        for step in asks:
            if step.get('text') is None and not 1 <= (step.get('want') or 0) <= len(step.get('options', [])):
                found.append(f'a question without a right answer: {step["msg"]}')
    if goal['goal'] == 'catch_up' and not truth['states']:
        found.append('nobody to report on')
    if goal['goal'] in ('find', 'prompt', 'copy', 'link') and len(truth['agents']) != 1:
        found.append('one agent must be meant')
    return found
