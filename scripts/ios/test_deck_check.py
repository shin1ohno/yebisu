"""deck-check.py and deck_oracle.py: the nights they make, and that each wrong answer fails the run."""
import contextlib
import copy
import importlib.util
import io
import json
from pathlib import Path
import re
import subprocess
import tempfile
import unittest
import unittest.mock

HERE = Path(__file__).resolve().parent
SPEC = importlib.util.spec_from_file_location('deck_check', HERE / 'deck-check.py')
CHECK = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(CHECK)
ORACLE = CHECK.deck_oracle
SWIFT = (HERE / 'smoke-qa/Tests/DeckQA.swift').read_text()
NIGHT = json.loads(CHECK.NIGHT.read_text())
NOW = 1_800_000_000_000
FIRST, SECOND = ORACLE.question(1), ORACLE.question(2)


def numbered(lines):
    return [{**line, 'n': n, 'at_ms': line.get('at_ms', 10 * n)} for n, line in enumerate(lines)]


def front(identity, version=1, standing='live', **fields):
    digest = identity and f'd{identity[:8]}{version}'
    return {'kind': 'front', 'id': identity, 'version': version, 'digest': digest, 'standing': standing, **fields}


def answer(identity, version=1, choice='allow', **fields):
    digest = f'd{identity[:8]}{version}'
    return {'kind': 'answer', 'id': identity, 'version': version + 1, 'shown_digest': digest, 'choice': choice, 'options': None,
            'text': 0, 'asked_id': identity, 'asked_version': version, 'asked_digest': digest, **fields}


def down(identity, press='allow', **fields):
    return {'kind': 'down', 'by': 'touch', 'press': press, 'id': identity, **fields}


def result(identity, press='allow', came='answered'):
    return {'kind': 'result', 'press': press, 'id': identity, 'result': came}


def meant(identity, version=1, choice='allow', **fields):
    return {'card': identity[:8], 'version': version, 'choice': choice, **fields}


class AnswerTests(unittest.TestCase):
    # One plain answer, one with two steps, and the first card's answer arriving after the second was pressed.
    LINES = [front(FIRST), down(FIRST), {'kind': 'up', 'press': 'allow', 'near': True}, result(FIRST), front(SECOND),
             down(SECOND, 'always'), result(SECOND, 'always', 'armed'), down(SECOND, 'confirm'), result(SECOND, 'confirm'),
             answer(FIRST), front(None, None, 'end'), answer(SECOND, choice='always')]
    MEANT = [meant(FIRST), meant(SECOND, choice='always')]

    def judge(self, change=None, lines=None, wanted=None):
        lines = copy.deepcopy(numbered(self.LINES if lines is None else lines))
        if change:
            change(lines)
        return ORACLE.judge_answers(lines, self.MEANT if wanted is None else wanted)

    def test_right_answers_have_no_problem(self):
        self.assertEqual(self.judge(), [])

    def test_an_answer_to_another_question_is_caught(self):
        self.assertTrue(self.judge(lambda lines: lines[9].update(id=SECOND)))

    def test_an_answer_with_the_words_of_another_version_is_caught(self):
        for key in ('shown_digest', 'asked_digest', 'asked_version', 'asked_id', 'version'):
            with self.subTest(key=key):
                self.assertTrue(self.judge(lambda lines: lines[9].update({key: 'other' if 'version' not in key else 9})))

    def test_an_answer_from_a_card_that_was_not_live_is_caught(self):
        self.assertTrue(self.judge(lambda lines: lines[0].update(standing='void')))
        self.assertTrue(self.judge(lambda lines: lines[0].update(id=SECOND)))

    def test_an_answer_that_no_press_gave_and_one_that_never_arrived_are_caught(self):
        self.assertIn('that no press gave', ' '.join(self.judge(lines=[*self.LINES, answer(FIRST)])))
        self.assertIn('never arrived', ' '.join(self.judge(lines=self.LINES[:-1])))

    def test_an_answer_the_test_did_not_mean_is_caught(self):
        self.assertTrue(self.judge(wanted=[self.MEANT[0], meant(SECOND)]))
        self.assertTrue(self.judge(wanted=[self.MEANT[0], {**self.MEANT[1], 'version': 2}]))
        self.assertTrue(self.judge(wanted=[self.MEANT[0], {**self.MEANT[1], 'options': [[1]]}]))
        self.assertTrue(self.judge(wanted=self.MEANT[:1]))

    def test_a_run_without_a_test_is_judged_by_what_was_drawn(self):
        self.assertEqual(ORACLE.judge_answers(numbered(self.LINES), None), [])
        self.assertEqual(ORACLE.judge_answers(numbered(self.LINES[:3]), None), ['no answer arrived'])
        wrong = copy.deepcopy(numbered(self.LINES))
        wrong[9].update(shown_digest='other')
        self.assertTrue(ORACLE.judge_answers(wrong, None))

    def test_words_that_were_not_sent_are_caught(self):
        lines = [front(FIRST), down(FIRST, 'text'), result(FIRST, 'text'), answer(FIRST, choice='tell')]
        wanted = [meant(FIRST, choice='tell')]
        self.assertEqual(self.judge(lines=[*lines[:3], {**lines[3], 'text': 12}], wanted=wanted), [])
        self.assertTrue(self.judge(lines=lines, wanted=wanted))

    def test_a_lost_line_is_caught(self):
        text = '\n'.join(json.dumps(line) for line in reversed(numbered(self.LINES)))
        self.assertEqual([line['n'] for line in ORACLE.read_lines(text)], list(range(len(self.LINES))))
        with self.assertRaisesRegex(ValueError, 'lost lines'):
            ORACLE.read_lines('\n'.join(text.splitlines()[:4] + text.splitlines()[5:]))


class FingerTests(unittest.TestCase):
    def lines(self):
        lines = []
        for start, press, was in ((0, 'allow', FIRST), (5000, 'confirm', SECOND)):
            lines += [front(was, at_ms=start), down(was, press, at_ms=start + 600),
                      {'kind': 'event', 'when': 'finger', 'was': was, 'id': 'x', 'at_ms': start + 620},
                      front(was, standing='void', at_ms=start + 680),
                      {'kind': 'up', 'press': press, 'near': True, 'at_ms': start + 2100}, result(was, press, 'stale')]
        return numbered(lines)

    def judge(self, change=None):
        lines = self.lines()
        if change:
            change(lines)
        return ORACLE.judge_finger(lines)

    def test_nothing_written_passes(self):
        self.assertEqual(self.judge(), [])

    def test_a_written_answer_is_caught(self):
        self.assertTrue(self.judge(lambda lines: lines[5].update(result='answered')))
        self.assertTrue(self.judge(lambda lines: lines.insert(5, {**answer(FIRST), 'n': 99, 'at_ms': 1})))

    def test_a_case_that_proves_nothing_is_caught(self):
        self.assertTrue(self.judge(lambda lines: lines[4].update(at_ms=1100)), 'lifted 420 ms after the change')
        self.assertTrue(self.judge(lambda lines: lines[3].update(standing='live')), 'the change was never drawn')
        self.assertTrue(self.judge(lambda lines: lines[2].update(when='answers')), 'no finger was down')
        self.assertTrue(self.judge(lambda lines: lines[1].update(press='stop')), 'the finger was on another button')
        self.assertTrue(self.judge(lambda lines: lines[4].update(near=False)), 'the finger moved away')


class NightTests(unittest.TestCase):
    NIGHTS = ORACLE.nights(NIGHT, NOW)

    def test_the_short_night_has_every_kind_of_card(self):
        night = self.NIGHTS['shots']
        cards = [entry['value']['card'] for entry in night['slots']]
        questions = [card['question'] for card in cards if 'question' in card]
        changed = [sum(line[0] != ' ' for file in one['files'] for hunk in file['hunks'] for line in hunk['lines'])
                   for one in questions]
        self.assertTrue(any(0 < count <= 24 for count in changed) and any(count > 24 for count in changed))
        self.assertIn('plan', [one['kind'] for one in questions])
        asks = [one['asks'] for one in questions if one['asks']]
        self.assertTrue(any(len(ask) > 1 for ask in asks) and any(ask[0]['multi'] for ask in asks))
        self.assertTrue(any(len(ask) == 1 and not ask[0]['multi'] for ask in asks))
        # Two commands with a lasting choice for the armed and the reply picture, beside the one that changes and the
        # one whose answer nobody takes.
        lasting = [card for card in cards if 'question' in card and card['question']['command']
                   and any(choice['key'] == 'always' for choice in card['choices'])]
        self.assertGreaterEqual(len(lasting), 4)
        self.assertEqual([entry['slot'] for entry in night['slots'] if 'helper' in entry], sorted(ORACLE.HELPERS, key=ORACLE.SHOWN.index))
        self.assertEqual(len({entry['slot'] for entry in night['slots']}), len(night['slots']))
        self.assertEqual(night['blocked'][0]['status']['state'], 'blocked')

    def test_the_changing_question_keeps_its_id_and_changes_its_words(self):
        night = self.NIGHTS['shots']
        old = next(entry for entry in night['slots'] if entry['value']['id'] == ORACLE.CHANGING)
        (new,) = night['events']
        self.assertEqual((new['slot'], new['value']['id'], new['after_shown_ms']), (old['slot'], old['value']['id'], 1500))
        self.assertNotEqual(new['value']['card']['question']['command'], old['value']['card']['question']['command'])
        self.assertIn(f'changing = "{ORACLE.CHANGING[:8]}"', SWIFT)

    def test_the_finger_night_replaces_a_choice_and_a_second_step(self):
        night = self.NIGHTS['finger-down']
        self.assertEqual([entry['value']['id'] for entry in night['slots']], [FIRST, SECOND])
        self.assertEqual([(entry['slot'], entry['on_down'], entry['value']['id'][:1]) for entry in night['events']],
                         [('00', 'allow', 'a'), ('01', 'confirm', 'b')])
        self.assertEqual(len({entry['value']['card']['question']['command'] for entry in night['slots'] + night['events']}), 4)
        for identity in (FIRST, SECOND):
            self.assertIn(f'"{identity[:8]}"', SWIFT)

    def test_a_card_is_no_older_than_when_it_was_recorded(self):
        created = [entry['value']['card']['created_ms'] for entry in self.NIGHTS['shots']['slots']]
        self.assertTrue(all(NOW - 3_600_000 < one < NOW for one in created), created)
        self.assertLess(max(entry['value']['card']['created_ms'] for entry in NIGHT['slots']), NOW - 1_000_000_000, 'the file is untouched')


class KeyTests(unittest.TestCase):
    """deck_keys.answer against a deck that is only its lines."""

    def answer(self, replies):
        """Presses on a deck where each key adds `replies[key]`, one list for each time it is pressed."""
        lines, pressed = [front(FIRST)], []

        def press(name):
            pressed.append(name)
            lines.extend(replies[name].pop(0))

        deck = CHECK.deck_keys.Deck('unused')
        deck.lines = lambda: numbered(lines)
        with unittest.mock.patch.object(CHECK.deck_keys.time, 'sleep'), contextlib.redirect_stdout(io.StringIO()):
            used = CHECK.deck_keys.answer(deck, press)
        self.assertEqual(used, pressed)
        return used

    KEY = {'kind': 'key', 'key': 'enter'}

    def test_return_alone_answers_where_one_step_is_enough(self):
        self.assertEqual(self.answer({'return': [[self.KEY, down(FIRST), result(FIRST), front(SECOND)]]}), ['return'])

    def test_the_number_comes_first_where_it_takes_two_steps(self):
        refused, armed = result(FIRST, came='two_steps'), result(FIRST, came='armed')
        self.assertEqual(self.answer({'return': [[self.KEY, refused], [self.KEY, result(FIRST)]], '1': [[self.KEY, armed]]}),
                         ['return', '1', 'return'])

    def test_a_key_that_never_comes_is_named(self):
        with unittest.mock.patch.object(CHECK.deck_keys.time, 'monotonic', side_effect=range(100)):
            with self.assertRaisesRegex(CHECK.deck_keys.NoKeys, 'return never reached the deck'):
                self.answer({'return': [[]]})


    def test_the_device_is_clicked_until_a_key_comes(self):
        for arrives, clicks in ((1, 1), (2, 3), (3, 3)):
            lines, sent = [front(FIRST)], []

            def script(text):
                sent.append(text)
                if text.endswith('key code 48') and sum('key code' in said for said in sent) == arrives:
                    lines.append({'kind': 'key', 'key': 'tab'})
                return 'DeviceHub'
            keys = CHECK.deck_keys
            deck = keys.Deck('unused')
            deck.lines = lambda: numbered(lines)
            with unittest.mock.patch.object(keys, 'script', script), unittest.mock.patch.object(keys.time, 'sleep'), \
                    unittest.mock.patch.object(keys.time, 'monotonic', side_effect=range(100)), \
                    unittest.mock.patch.object(keys.subprocess, 'run'), contextlib.redirect_stdout(io.StringIO()):
                if arrives == 3:
                    with self.assertRaisesRegex(keys.NoKeys, 'in front: DeviceHub'):
                        keys.connect(deck, Path('keys-mac.png'))
                else:
                    keys.connect(deck, Path('keys-mac.png'))
            self.assertEqual(sum('click at' in said for said in sent), clicks)

    def test_the_device_is_shown_in_device_hub_or_else_in_the_simulator_app(self):
        for code, wanted in ((0, ['open', 'devices://device/open?id=A-B']), (1, ['open', '-a', 'Simulator', '--args', '-CurrentDeviceUDID', 'A-B'])):
            calls = []

            def run(command, **_):
                calls.append(command)
                return subprocess.CompletedProcess(command, code if 'DeviceHub' in command else 0, '', '')
            with unittest.mock.patch.object(CHECK.deck_keys.time, 'sleep'), unittest.mock.patch.object(CHECK.deck_keys.subprocess, 'run', run):
                CHECK.deck_keys.show('A-B')
            self.assertEqual(calls, [['open', '-a', 'DeviceHub'], wanted])


class DriverTests(unittest.TestCase):
    def test_a_repeated_launch_is_judged_by_its_own_lines_and_only_before_any_press(self):
        for lines, problems in (([front(FIRST)], []), ([front(FIRST), down(FIRST)], ['a launch was repeated after a press'])):
            with tempfile.TemporaryDirectory() as folder:
                folder = Path(folder)
                write = lambda name, entries: (folder / name).write_text('\n'.join(map(json.dumps, numbered(entries))))
                write('deck-night-touch.jsonl', lines)
                self.assertEqual(ORACLE.last_launch(folder, 'night-touch'), (numbered(lines), []))
                write('deck-night-touch-again.jsonl', [front(SECOND)])
                self.assertEqual(ORACLE.last_launch(folder, 'night-touch'), (numbered([front(SECOND)]), problems))

    def test_each_test_owes_its_own_pictures(self):
        self.assertEqual(ORACLE.missing_pictures(set(), 'night-touch'), [])
        self.assertEqual(ORACLE.missing_pictures(set(), 'window-typing'), ['window-reply', 'window-reply-text'])
        window = ORACLE.missing_pictures({'window-end'}, 'shots-window')
        self.assertEqual(len(window), len(ORACLE.STATES) - 3)
        self.assertNotIn('window-reply', window)
        self.assertEqual(len(ORACLE.missing_pictures(set(), 'shots-compact')), len(ORACLE.STATES))

    def test_every_test_and_picture_of_the_swift_file_is_run_and_judged(self):
        run = {test for _, tests in CHECK.DEVICES.values() for test in tests}
        self.assertEqual(run, set(re.findall(r'func (test\w+)\(', SWIFT)))
        for name in {log for _, tests in CHECK.DEVICES.values() for log in tests.values() if not log.startswith('shots-')}:
            self.assertIn(f'launch("{name}"', SWIFT)
        kinds = set(re.findall(r'"([a-z-]+)"', SWIFT))
        # The kinds of card, as the app names them.
        app = (CHECK.ROOT / 'crates/yebisu/src/shell/deck/qa.rs').read_text().split('fn kind(', 1)[1].split('\n}', 1)[0]
        named = set(re.findall(r'"([a-z-]+)"', app)) - {'diff', 'undelivered'}
        self.assertEqual(named | {'short-diff', 'long-diff', 'not-confirmed'}, set(ORACLE.STATES) - {
            'armed', 'alerts', 'gaps', 'note', 'reply', 'reply-text', 'long-diff-scrolled', 'changed', 'changed-again', 'end'})
        for state in ('armed', 'alerts', 'gaps', 'note', 'reply', 'reply-text', 'long-diff-scrolled', 'changed', 'changed-again', 'not-confirmed', 'end'):
            self.assertIn(state, ORACLE.STATES)
            self.assertIn(state, kinds)

    def test_the_device_is_the_newest_of_the_first_name_that_is_installed(self):
        def entry(name, available=True):
            return {'isAvailable': available, 'name': name, 'deviceTypeIdentifier': 'type.' + name}
        devices = {'com.apple.CoreSimulator.SimRuntime.iOS-26-5': [entry('iPad mini (A17 Pro)'), entry('iPad Pro 11-inch (M5)')],
                   'com.apple.CoreSimulator.SimRuntime.iOS-27-2': [entry('iPad Pro 11-inch (M5)'), entry('iPad mini (A17 Pro)'),
                                                                  entry('iPad Pro 13-inch (M5)', False)],
                   'com.apple.CoreSimulator.SimRuntime.watchOS-27-2': [entry('iPad mini (watch)')]}
        found = CHECK.select(devices, CHECK.DEVICES['ipad-small'][0])
        self.assertEqual(found, ('type.iPad mini (A17 Pro)', 'com.apple.CoreSimulator.SimRuntime.iOS-27-2', 'iPad mini (A17 Pro)'))
        with self.assertRaisesRegex(RuntimeError, 'no available Simulator'):
            CHECK.select(devices, ('iPad Pro 13-inch',))

    def test_the_output_of_xctest_is_read_by_test(self):
        output = "\n".join(["Test Case '-[SmokeOracle.DeckQA testDeckNightTouch]' passed (61.2 seconds).",
                            "Test Case '-[SmokeOracle.DeckQA testDeckNightKeys]' failed (1.0 seconds).",
                            't = 1.0s DECK PRESS ' + json.dumps({**meant(FIRST), 'test': '-[DeckQA testDeckNightTouch]'})])
        self.assertEqual(ORACLE.passed_tests(output), {'testDeckNightTouch'})
        self.assertEqual([one['card'] for one in ORACLE.presses(output)['testDeckNightTouch']], [FIRST[:8]])

    def test_only_its_own_simulator_is_deleted(self):
        source = (HERE / 'deck-check.py').read_text()
        self.assertEqual(re.findall(r"'simctl', '(?:delete|shutdown|erase)', (\w+)", source), ['device', 'device'])
        self.assertIn("device = subprocess.check_output(['xcrun', 'simctl', 'create', f'yebisu deck {label}'", source)


if __name__ == '__main__':
    unittest.main()
