"""What deck-check.py plays and how it judges a run: the nights, and the lines the app wrote.

The app (crates/yebisu/src/shell/deck/qa/watch.rs) writes one JSON line for each card it drew
(`front`), each finger or key that went down (`down`), each finger that was lifted (`up`), what the
press came to (`result`), each question the mock helper wrote again (`event`) and each answer that
arrived at the mock host (`answer`). The test prints a `DECK PRESS` line with the card it saw and what
it meant to answer. An answer is right only when all of these name one question in one version.
"""
import copy
import json

PRESS = 'DECK PRESS '
# A question's id of the test's own; DeckQA.swift knows the first characters.
CHANGING = 'deadbeef' + '0' * 24
HOLD_MS = 500
# Every state the specification names, as DeckQA.swift names its pictures.
STATES = ('command', 'armed', 'alerts', 'gaps', 'note', 'reply', 'reply-text', 'short-diff', 'long-diff', 'long-diff-scrolled', 'plan', 'question',
          'questions', 'multi', 'notice', 'changed', 'changed-again', 'not-confirmed', 'unreadable', 'end')
TYPING = ('reply', 'reply-text')
# One slot of the built-in night for each kind of card. Nobody takes the answer to 11, and the terminal had
# decided 05 before its answer came.
SHOWN = ('00', '02', '03', '05', '08', '10', '11', '12', '13', '15', '16', '18', '20')
HELPERS = {'11': 'absent', '05': 'terminal'}


def question(number, version='a'):
    """The id of question `number` of the finger-down night."""
    return f'{version}{number:07x}' + '0' * 24


def current(night, now_ms):
    """The night with its questions as old as when it was recorded: a card shows its age."""
    night = copy.deepcopy(night)
    newest = max(entry['value']['card']['created_ms'] for entry in night['slots'])
    for entry in night['slots'] + night['events']:
        card = entry['value']['card']
        card['created_ms'] = min(card['created_ms'] + now_ms - newest, now_ms) - 60_000
    return night


def with_command(entry, command, **changes):
    """A copy of a slot whose question is `command`; `changes` replace top keys of the entry."""
    entry = copy.deepcopy(entry)
    asked = entry['value']['card']['question']
    asked['terminal_text'] = asked['terminal_text'].replace(asked['command'], command)
    asked['command'] = command
    entry.update(changes)
    return entry


def with_id(entry, identity):
    entry = copy.deepcopy(entry)
    entry['value']['id'] = identity
    return entry


def shots_night(night):
    """A short night with every kind of card, one that changes on the screen, one whose answer nobody
    takes, one that the terminal had decided, one that cannot be read and a terminal that waits without
    a card."""
    slots = {entry['slot']: entry for entry in night['slots']}
    shown = [copy.deepcopy(slots[slot]) for slot in SHOWN]
    for entry in shown:
        if entry['slot'] in HELPERS:
            entry['helper'] = HELPERS[entry['slot']]
    # The terminal says something beside this question.
    shown.append({key: value for key, value in night['events'][1].items() if key != 'after_answers'})
    changing = with_id(slots['19'], CHANGING)
    command = changing['value']['card']['question']['command']
    changed = with_command(changing, command.replace('--retries=0', '--retries=3'), after_shown_ms=1500)
    if changed['value'] == changing['value']:
        raise ValueError('the changing question did not change')
    unreadable = {'slot': '30', 'value': {'v': 2, 'id': 'c0ffee00' + '0' * 24, 'state': 'open',
                                          'card': {'created_ms': shown[0]['value']['card']['created_ms']}}}
    waiting = {'terminal': 't2', 'status': {'app': 'claude', 'state': 'blocked', 'kind': 'permission',
                                            'title': 'Do you trust the files in this folder?',
                                            'msg': '/home/dev/work/new-service'}}
    return {'slots': shown + [changing, unreadable], 'events': [changed], 'blocked': [waiting]}


def finger_night(night):
    """Two questions that are replaced while a finger is down: one by its own next version, on the
    choice, and one by another question, on the second step."""
    slots = {entry['slot']: entry for entry in night['slots']}
    base = slots['00']
    base = {key: value for key, value in base.items() if key != 'recommendation'}
    first, second = with_id(base, question(1)), with_id(base, question(2))
    second['slot'] = '01'
    second = with_command(second, 'make lint')
    second['value']['card']['created_ms'] += 1000
    return {'slots': [first, second],
            'events': [with_command(first, 'make format', on_down='allow'),
                       with_command(with_id(second, question(2, 'b')), 'make clean', on_down='confirm')]}


def nights(built_in, now_ms):
    night = current(built_in, now_ms)
    return {'shots': shots_night(night), 'finger-down': finger_night(night)}


def presses(output):
    """The `DECK PRESS` records of an xcodebuild output, by test method."""
    found = {}
    for line in output.splitlines():
        at = line.find(PRESS)
        if at < 0:
            continue
        record = json.loads(line[at + len(PRESS):])
        found.setdefault(method(record['test']), []).append(record)
    return found


def method(name):
    """`testDeckShots` of XCTest's `-[DeckQA testDeckShots]` or `-[SmokeOracle.DeckQA testDeckShots]`."""
    return name.rstrip(']').split()[-1]


def passed_tests(output):
    """The test methods that XCTest says passed."""
    return {method(line.split("'")[1]) for line in output.splitlines()
            if line.lower().startswith("test case '") and "' passed" in line}


def last_launch(directory, log):
    """The app's lines of a test, and a problem when a launch that DeckQA repeated had been pressed."""
    first, again = directory / f'deck-{log}.jsonl', directory / f'deck-{log}-again.jsonl'
    if not again.is_file():
        return read_lines(first.read_text()), []
    lines = read_lines(first.read_text()) if first.is_file() else []
    touched = any(line['kind'] in ('down', 'key', 'answer') for line in lines)
    return read_lines(again.read_text()), ['a launch was repeated after a press'] if touched else []


def read_lines(text):
    """The app's lines in the order they happened, or ValueError when one is broken or missing."""
    lines = sorted((json.loads(line) for line in text.splitlines() if line.strip()), key=lambda line: line['n'])
    numbers = [line['n'] for line in lines]
    if numbers != list(range(len(numbers))):
        raise ValueError(f'the app lost lines: {len(numbers)} of {max(numbers, default=-1) + 1}')
    return lines


def judge_answers(lines, meant):
    """Every problem with the answers of one run; none means each went to the card that was drawn.
    `meant` is what the test printed before each press, or None when no test did."""
    problems, front, given = [], None, []
    down = None
    for line in lines:
        kind = line['kind']
        if kind == 'front':
            front = line
        elif kind == 'down':
            down = (line, front)
        elif kind == 'result' and line['result'] == 'answered':
            pressed, drawn = down
            if drawn is None or drawn['standing'] != 'live' or not drawn['id'] == pressed['id'] == line['id']:
                problems.append(f'line {line["n"]}: an answer to {line["id"]} was pressed on {drawn}')
                continue
            given.append(drawn)
        elif kind == 'answer':
            if not given:
                problems.append(f'line {line["n"]}: an answer to {line["id"]} that no press gave')
                continue
            drawn = given.pop(0)
            same = {'id': (line['id'], line['asked_id'], drawn['id']),
                    'version': (line['version'] - 1, line['asked_version'], drawn['version']),
                    'digest': (line['shown_digest'], line['asked_digest'], drawn['digest'])}
            for what, values in same.items():
                if len(set(values)) != 1 or values[0] is None:
                    problems.append(f'line {line["n"]}: {what} sent, asked and drawn differ: {values}')
    problems += [f'the answer to {drawn["id"]} never arrived' for drawn in given]
    answers = [line for line in lines if line['kind'] == 'answer']
    if meant is None:
        return problems if answers else [*problems, 'no answer arrived']
    if len(answers) != len(meant):
        problems.append(f'{len(answers)} answers arrived, {len(meant)} were meant')
    for answer, want in zip(answers, meant):
        got = (answer['id'][:8], answer['version'] - 1, answer['choice'])
        wanted = (want['card'], want['version'], want['choice'])
        if got != wanted or ('options' in want and answer['options'] != want['options']):
            problems.append(f'line {answer["n"]}: arrived {got} {answer["options"]}, meant {wanted} {want.get("options")}')
        if want['choice'] == 'tell' and not answer['text']:
            problems.append(f'line {answer["n"]}: the words were not sent')
    return problems


def judge_finger(lines):
    """The must-pass case: the card was replaced under a finger that lifted later, and nothing was
    written; once on a choice and once on the second step."""
    problems = []
    for name, was in (('allow', question(1)), ('confirm', question(2))):
        holds = [(at, line) for at, line in enumerate(lines)
                 if line['kind'] == 'event' and line['when'] == 'finger' and line['was'] == was]
        if len(holds) != 1:
            problems.append(f'{was[:8]} was replaced {len(holds)} times under a finger')
            continue
        at, event = holds[0]
        downs = [line for line in lines[:at] if line['kind'] == 'down']
        lifted = next((place for place in range(at, len(lines)) if lines[place]['kind'] == 'up'), None)
        if not downs or lifted is None or (downs[-1]['press'], downs[-1]['id']) != (name, was):
            problems.append(f'{was[:8]}: no finger was down on {name} when it was replaced')
            continue
        up = lines[lifted]
        void = [line for line in lines[at:lifted]
                if line['kind'] == 'front' and line['id'] == was and line['standing'] == 'void']
        if not void:
            problems.append(f'{was[:8]}: the replaced card was not drawn as void before the finger lifted')
        elif up['at_ms'] - void[0]['at_ms'] < HOLD_MS or up['at_ms'] - event['at_ms'] < HOLD_MS:
            problems.append(f'{was[:8]}: the finger lifted {up["at_ms"] - void[0]["at_ms"]} ms after the change')
        # Its button is gone by then: the space between the buttons hears the finger.
        if up['press'] not in (name, 'nowhere') or not up['near']:
            problems.append(f'{was[:8]}: the finger lifted elsewhere: {up}')
        following = next((place for place in range(lifted, len(lines)) if lines[place]['kind'] == 'down'), len(lines))
        wrote = [line for line in lines[at:following]
                 if line['kind'] == 'answer' or (line['kind'] == 'result' and line['result'] == 'answered')]
        if wrote:
            problems.append(f'{was[:8]}: an answer was given or written: {wrote}')
    return problems


def missing_pictures(names, log):
    """The pictures that the test with these lines owes. The narrow window's typing is a test of its own."""
    if log == 'window-typing':
        wanted = [f'window-{state}' for state in TYPING]
    elif log.startswith('shots-'):
        states = [state for state in STATES if log != 'shots-window' or state not in TYPING]
        wanted = [f'{log[len("shots-"):]}-{state}' for state in states]
    else:
        wanted = []
    return [name for name in wanted if name not in names]
