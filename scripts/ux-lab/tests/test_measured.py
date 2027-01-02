"""What the app wrote down, read back: the numbers of answers that are known."""
import contextlib
import io
import json
import math
from pathlib import Path
import random
import re
import sys
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent)]

import gaps  # noqa: E402
import measured  # noqa: E402


START = 1_798_000_000_000
HOUR = 3_600_000


def begin(screen='new', at=START, front=True, pressed=True):
    return {'t': 0, 'e': 'begin', 'v': 1, 'at': at, 'pressed': pressed, 'screen': screen, 'front': front, 'w': 1210,
            'h': 834, 'keyboard': 'software'}


def tap(at, on='sidebar.agent', **more):
    return {'t': at, 'e': 'tap', 'x': 10, 'y': 20, 'on': on, **more}


def asks(at, agent, kind='allow', **more):
    return [{'t': at, 'e': 'asks', 'a': agent, **more},
            {'t': at + 200, 'e': 'question', 'a': agent, 'kind': kind, 'same': 0}]


def stops(at, agent, gone=False, **more):
    return {'t': at, 'e': 'stops', 'a': agent, 'gone': gone, **more}


def dock(at, agent, late=120):
    """An answer on the new screen: a tap, and the agent goes on."""
    return [tap(at, 'dock.answer', a=agent), {'t': at, 'e': 'sent', 'a': agent}, stops(at + late, agent)]


def keys(at, agent, late=900):
    """One on the screen as before: a row, a key, and the next list tells of it."""
    return [tap(at - 1500, a=agent), {'t': at, 'e': 'key', 'n': 1, 'a': agent, 'until': at}, stops(at + late, agent)]


def file_of(*lines, **first):
    flat = [one for line in lines for one in (line if isinstance(line, list) else [line])]
    return [begin(**first), *sorted(flat, key=lambda line: line['t'])]


def answers(lines):
    return [answer for one in measured.rounds_of('file', lines) for answer in one.answers]


class Files(unittest.TestCase):
    def write(self, text):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        path = Path(folder.name) / 'measure-2027-01-02-101500.jsonl'
        path.write_text(text, encoding='utf-8')
        return path

    def test_the_lines_come_by_time(self):
        lines = file_of(asks(1000, 1), dock(4000, 1))
        path = self.write(''.join(json.dumps(line) + '\n' for line in [lines[0], *reversed(lines[1:])]))
        self.assertEqual([line['t'] for line in measured.read(path)], sorted(line['t'] for line in lines))

    def test_nothing_but_what_the_app_writes_is_taken(self):
        good = json.dumps(begin())
        for bad in ('{"t":1,"e":"tap","x":1,"y":2,"on":"dock","title":"deploy"}', '{"t":1,"e":"said"}', 'rm -rf',
                    '{"t":1,"e":"tap","x":1,"y":2,"on":"Allow deploy to production"}', '{"t":1,"e":"sent"}',
                    '{"t":1,"e":"question","a":1,"kind":"deploy","same":0}', '{"t":1,"e":"sent","a":"t7"}',
                    '{"t":1,"e":"sent","a":null}', '{"t":1.5,"e":"sent","a":1}', '[1]', '{"t":true,"e":"end"}'):
            with self.assertRaises(measured.NotMeasured, msg=bad):
                measured.read(self.write(f'{good}\n{bad}\n'))
        for bad in ('', good.replace('"v": 1', '"v": 2') + '\n', '{"t":1,"e":"sent","a":1}\n'):
            with self.assertRaises(measured.NotMeasured, msg=bad):
                measured.read(self.write(bad))

    def test_every_control_of_the_app_is_known(self):
        names = set()
        for path in ('qa_ax_ids.rs', 'measure/places.rs'):
            text = (HERE.parents[2] / 'crates/yebisu/src' / path).read_text(encoding='utf-8')
            names |= set(re.findall(r'const \w+: &str =\s+"(?:qa\.)?([^"]+)"', text))
        self.assertGreater(len(names), 150)
        self.assertEqual({name for name in names if not measured.fits('tap', 'on', name)}, {'state'})

    def test_a_line_that_a_full_disk_cut_off_is_left_out(self):
        good = ''.join(json.dumps(line) + '\n' for line in file_of(asks(1000, 1), dock(4000, 1)))
        for rest in ('{"t":5148,', '{', '{"t":5000,"e":"end"}'):
            path, said = self.write(good + rest), io.StringIO()
            with contextlib.redirect_stdout(said):
                self.assertEqual(len(answers(measured.read(path))), 1)
            self.assertIn('stops in the middle of a line', said.getvalue())
        # In the middle of a file it is not the disk's doing.
        with self.assertRaises(measured.NotMeasured):
            measured.read(self.write('{"t":5148,\n'.join(good.splitlines(keepends=True))))

    def test_a_folder_is_all_its_files(self):
        path = self.write(json.dumps(begin()) + '\n')
        (path.parent / 'notes.txt').write_text('x')
        self.assertEqual(list(measured.paths_of([str(path.parent)])), [path])


class Answers(unittest.TestCase):
    def test_the_moment_is_the_touch_and_not_the_news_of_it(self):
        for late in (100, 1100):
            found, = answers(file_of(asks(1000, 1), keys(9000, 1, late), screen='as-before'))
            self.assertEqual((found['asked'], found['touches'], found['kind']), (8.0, 2, 'allow'))
            self.assertEqual(found['went_on'], late / 1000)

    def test_an_answer_costs_the_time_since_the_one_before(self):
        lines = file_of(asks(1000, 1), asks(1500, 2, 'choose'), dock(4000, 1), tap(5000, 'terminal'), dock(6500, 2),
                        asks(20_000, 3), dock(23_000, 3))
        found = answers(lines)
        self.assertEqual([one['asked'] for one in found], [3.0, 5.0, 3.0])
        # From 6.5 to 20 s nobody waited.
        self.assertEqual([one['cost'] for one in found], [3.0, 2.5, 3.0])
        self.assertEqual([one['touches'] for one in found], [1, 2, 1])
        self.assertEqual([one['alone'] for one in found], [False, False, True])

    def test_time_without_the_owner_does_not_count(self):
        lines = file_of(asks(1000, 1), {'t': 2000, 'e': 'front', 'now': False}, {'t': 62_000, 'e': 'front', 'now': True},
                        dock(65_000, 1))
        found, = answers(lines)
        self.assertEqual((found['asked'], found['asked_front'], found['cost']), (64.0, 4.0, 4.0))

    def test_what_is_not_known_is_told(self):
        lines = file_of(asks(3000, 1, after=2000), asks(500, 2, after=None), dock(5000, 2), dock(6000, 1, late=900))
        two, one = answers(lines)
        self.assertEqual((one['asked'], one['asked_within']), (3.5, 0.5))
        self.assertEqual((two['asked'], two['asked_within'], two['cost']), (None, None, 4.5))

    def test_who_was_answered_elsewhere_or_ended_is_no_answer(self):
        lines = file_of(asks(1000, 1), asks(1000, 2), asks(1000, 3), stops(3000, 1), tap(3500, 'dock.answer', a=2),
                        {'t': 3500, 'e': 'sent', 'a': 2}, stops(3600, 2, gone=True), dock(5000, 3))
        one, = measured.rounds_of('file', lines)
        self.assertEqual(([answer['agent'] for answer in one.answers], one.elsewhere), ([3], 1))

    def test_a_touch_for_an_earlier_question_answers_no_later_one(self):
        lines = file_of(asks(1000, 1), dock(3000, 1), asks(5000, 1), stops(9000, 1))
        one, = measured.rounds_of('file', lines)
        self.assertEqual((len(one.answers), one.elsewhere), (1, 1))

    def test_a_key_long_before_it_went_on_is_no_answer(self):
        # The arrow down at 4 s; the question is answered at its own machine a minute later.
        lines = file_of(asks(1000, 1), tap(3000, a=1), {'t': 4000, 'e': 'key', 'n': 1, 'a': 1, 'until': 4000},
                        stops(66_000, 1), asks(70_000, 2), dock(73_000, 2))
        one, = measured.rounds_of('file', lines)
        self.assertEqual(([answer['agent'] for answer in one.answers], one.late, one.elsewhere), ([2], 1, 0))
        # It waited until then.
        self.assertEqual(one.answers[0]['cost'], 65 + 3)
        self.assertIn('1 got a touch or a key from here and went on more than 5 s', measured.report([one]))
        # A list that came late says since when it may have been so.
        for after, counts in ((8500, 1), (9500, 0)):
            lines = file_of(asks(1000, 1), dock(4000, 1, late=56_000))
            lines[-1]['after'] = after
            one, = measured.rounds_of('file', lines)
            self.assertEqual((len(one.answers), one.late), (counts, 1 - counts))

    def test_nobody_waits_on_a_host_that_is_away(self):
        # One asked at 1 s, and its host went away after the list at 9 s. Two others are answered in 4 s each.
        lost = stops(25_000, 1, after=9000, away=True)
        lines = file_of(asks(1000, 1), lost, asks(20_000, 2), dock(24_000, 2), asks(40_000, 3), dock(44_000, 3),
                        {'t': 60_000, 'e': 'asks', 'a': 1, 'back': True}, dock(63_000, 1))
        one, = measured.rounds_of('file', lines)
        self.assertEqual([answer['agent'] for answer in one.answers], [2, 3, 1])
        self.assertEqual([answer['cost'] for answer in one.answers], [8 + 4, 4, 3])
        self.assertEqual([answer['alone'] for answer in one.answers], [True] * 3)
        self.assertEqual([answer['asked_front'] for answer in one.answers], [4, 4, 3])
        self.assertEqual((one.away, one.elsewhere), (1, 0))
        self.assertIsNone(one.answers[2]['asked_within'], 'when it asked is not known')
        self.assertIn('1 waited when the connection to their host ended', measured.report([one]))

    def test_an_answer_belongs_to_the_screen_it_was_given_on(self):
        for late in (300, 1300):
            lines = file_of(asks(1000, 1), dock(5000, 1, late=late), {'t': 5100, 'e': 'screen', 'now': 'as-before'},
                            asks(8000, 2), keys(12_000, 2))
            one, two = measured.rounds_of('file', lines)
            self.assertEqual([(answer['cost'], answer['touches']) for answer in one.answers], [(4.0, 1)])
            self.assertEqual([(answer['cost'], answer['touches']) for answer in two.answers], [(4.0, 2)])

    def test_who_asked_on_the_other_screen_did_not_ask_alone_on_this(self):
        lines = file_of(asks(1000, 1), {'t': 5000, 'e': 'screen', 'now': 'as-before'}, keys(9000, 1))
        _, two = measured.rounds_of('file', lines)
        self.assertEqual([(answer['alone'], answer['cost']) for answer in two.answers], [(False, 4.0)])

    def test_an_answer_without_a_touch_that_is_told_took_one(self):
        # A key after the four that are told, and a tap that is.
        lines = file_of(asks(1000, 1), {'t': 4000, 'e': 'sent', 'a': 1}, stops(4100, 1), asks(6000, 2), dock(8000, 2))
        self.assertEqual([answer['touches'] for answer in answers(lines)], [1, 1])

    def test_finding_one_and_going_back_is_told_after_the_last_answer(self):
        lines = file_of({'t': 500, 'e': 'shows', 'a': 9}, asks(1000, 1), dock(3000, 1), tap(5000), tap(7000),
                        {'t': 7200, 'e': 'shows', 'a': 5}, tap(9000), {'t': 9150, 'e': 'shows', 'a': 9}, tap(9500))
        one, = measured.rounds_of('file', lines)
        self.assertEqual(one.back, {'seconds': 6.15, 'touches': 3})

    def test_the_screen_begins_a_round(self):
        lines = file_of(asks(1000, 1), dock(3000, 1), {'t': 10_000, 'e': 'screen', 'now': 'as-before'}, asks(11_000, 2),
                        keys(15_000, 2))
        self.assertEqual([(one.screen, len(one.answers)) for one in measured.rounds_of('file', lines)],
                         [('new', 1), ('as-before', 1)])


def session(rng, screen, mean, touches, answers=5, kinds=('allow',), at=0, several=False, pressed=True):
    """A round of one file whose answers take about `mean` seconds each."""
    lines, now = [], 1000
    for agent in range(1, answers + 1):
        lines += asks(now, agent, kinds[agent % len(kinds)])
        end = now + round(1000 * mean * math.exp(rng.gauss(0, 0.3)))
        if several:
            lines += asks(now + 50, 100 + agent)
        lines += [tap(now + 300 + 10 * extra, 'terminal') for extra in range(touches - 1)]
        lines += dock(end, agent)
        if several:
            lines.append(stops(end + 200, 100 + agent))
        now = end + 4000
    return file_of(lines, screen=screen, at=START + at, pressed=pressed)


class Comparison(unittest.TestCase):
    def rounds(self, seed, order, ratio=0.5, **more):
        rng = random.Random(seed)
        plan = {'new': (6 * ratio, 1), 'as-before': (6, 3)}
        files = [session(rng, screen, *plan[screen], at=at * HOUR // 6, **more) for at, screen in enumerate(order)]
        return [one for lines in files for one in measured.rounds_of('file', lines)]

    PAIRS = ['new', 'as-before', 'as-before', 'new', 'new', 'as-before', 'as-before', 'new']

    def test_pairs_show_a_gain_that_is_there(self):
        rounds = self.rounds(1, self.PAIRS)
        self.assertEqual(len(measured.paired(rounds)), 4)
        found = measured.compare(rounds, 'asked_front')
        self.assertTrue(found['low'] < 0.5 < found['high'] < 0.8, found)
        self.assertEqual(measured.verdict(found), 'better')
        self.assertAlmostEqual(measured.compare(rounds, 'touches')['ratio'], 1 / 3)
        self.assertIn('better; pairs', measured.report(rounds))

    def test_nine_of_ten_intervals_hold_the_truth(self):
        for order in (self.PAIRS, ['as-before', 'new'] * 3 + ['as-before']):
            held = 0
            for seed in range(60):
                rounds = self.rounds(seed, order, several=True)
                found = measured.compare(rounds, 'cost', draws=300)
                held += found['low'] <= 0.5 <= found['high']
            self.assertGreaterEqual(held, 50, order)

    def test_nothing_is_gained_by_easier_questions(self):
        rng = random.Random(3)
        rounds = []
        for at in range(3):
            # Both screens are alike; words take ten times as long, and only one was asked for many.
            for screen, words in (('new', 1), ('as-before', 4)):
                quick = session(rng, screen, 4, 1, kinds=('allow',), at=at)
                slow = session(rng, screen, 40, 1, answers=words, kinds=('write',), at=at)
                rounds += measured.rounds_of('file', quick) + measured.rounds_of('file', slow)
        plain = [math.exp(sum(math.log(answer['cost']) for one in rounds if one.screen == screen for answer in one.answers)
                          / sum(len(one.answers) for one in rounds if one.screen == screen)) for screen in measured.SCREENS]
        self.assertLess(plain[0] / plain[1], 0.6)
        self.assertTrue(0.7 < measured.compare(rounds, 'asked_front')['ratio'] < 1.4)

    def test_too_little_is_said(self):
        rounds = self.rounds(2, ['new', 'as-before'])
        self.assertIn('Too little to compare: New has 5 answers in 1 rounds', measured.report(rounds))
        self.assertNotIn(' x0', measured.report(rounds))
        self.assertIsNone(measured.compare(self.rounds(2, ['new', 'new', 'new']), 'cost'))

    def test_rounds_that_do_not_come_in_pairs_are_drawn_by_screen(self):
        rounds = self.rounds(4, ['new', 'new', 'as-before', 'new', 'as-before', 'as-before', 'new', 'as-before', 'new'])
        some, pairs = measured.units(rounds)
        self.assertEqual(([len(one.answers) for one in some], pairs), ([10, 5, 5, 10, 5, 5, 5], None))
        self.assertIn('do not come in pairs', measured.report(rounds))

    def days(self, rng, days, launches, spread, pressed=False):
        """Work of every day, the screens by turns and no difference between them: days differ by `spread`, and every
        launch begins a file."""
        rounds = []
        for day in range(days):
            mean = 5 * math.exp(rng.gauss(0, spread))
            for launch in range(rng.randint(*launches)):
                lines = session(rng, ('new', 'as-before')[day % 2], mean, 1, at=(24 * day + launch) * HOUR, answers=4,
                                pressed=pressed or day == launch == 0)
                rounds += measured.rounds_of('file', lines)
        return rounds

    def test_the_launches_of_a_day_are_no_rounds(self):
        for pressed in (False, True):
            rounds = self.days(random.Random(5), 6, (5, 5), 0.3, pressed)
            some, pairs = measured.units(rounds)
            self.assertEqual(([len(one.answers) for one in some], len(pairs)), ([20] * 6, 3))
            self.assertEqual(len(measured.compare(rounds, 'asked_front')['pairs']), 3)
            # One day on each screen says nothing, whatever was launched in it.
            self.assertIn('New has 20 answers in 1 rounds', measured.report(rounds[:10]))
            self.assertIsNone(measured.compare(rounds[:10], 'asked_front'))

    def test_days_that_differ_make_no_difference_between_the_screens(self):
        rng = random.Random(11)
        for days in (7, 14):
            missed = 0
            for _ in range(100):
                found = measured.compare(self.days(rng, days, (1, 6), 0.3), 'asked_front', draws=200)
                missed += not found['low'] <= 1 <= found['high']
            # One in ten is right; before launches were joined it was one in three.
            self.assertLessEqual(missed, 17, days)

    def test_a_launch_goes_on_with_the_round_and_a_press_begins_one(self):
        rng, files = random.Random(6), []
        for at, (screen, pressed) in enumerate((('new', True), ('new', False), ('as-before', True), ('as-before', True),
                                                ('new', True), ('new', True), ('as-before', True), ('as-before', False))):
            files.append(session(rng, screen, 4, 1, at=at * HOUR // 6, pressed=pressed))
            if at == 4:
                # A press of On after which nobody was answered, and the app was launched again.
                files += [file_of(tap(500), screen='new', at=START + 50 * HOUR // 60), files.pop()]
                files[-1][0]['pressed'] = False
        rounds = [one for lines in files for one in measured.rounds_of('file', lines)]
        some, pairs = measured.units(rounds)
        self.assertEqual([(one.screen, len(one.answers)) for one in some],
                         [('new', 10), ('as-before', 5), ('as-before', 5), ('new', 5), ('new', 5), ('as-before', 10)])
        self.assertEqual(len(pairs), 3)

    def round_of(self, screen, alone, *others):
        """A round in which these took so many seconds, and the first asked alone when it has any."""
        one = measured.Round('file', screen, 0)
        one.pressed = True
        one.answers = [{'kind': 'allow', 'alone': at == 0, 'asked_front': value, 'cost': value, 'touches': 1}
                       for at, value in enumerate((alone, *others)) if value is not None]
        return one

    def test_a_pair_stays_a_pair(self):
        # New takes a tenth in each. In the first two pairs one round has nobody who asked alone.
        pairs = [(None, 10), (2, None), (4, 40), (8, 80), (16, 160)]
        rounds = [self.round_of(screen, value, 1, 1) for pair in pairs
                  for screen, value in zip(('new', 'as-before'), pair)]
        found = measured.compare(rounds, 'asked_front')
        self.assertEqual([round(one, 6) for one in found['pairs']], [0.1] * 3)
        self.assertAlmostEqual(found['ratio'], 0.1)
        self.assertEqual(len(measured.compare(rounds, 'cost')['pairs']), 5)
        self.assertIsNone(measured.compare(rounds[:8], 'asked_front'), 'two whole pairs are left')

    def test_a_verdict_takes_four_pairs_and_an_interval_without_one(self):
        def called(low, ratio, high, *pairs):
            return measured.verdict({'ratio': ratio, 'low': low, 'high': high, 'pairs': list(pairs)})
        self.assertEqual(called(0.3, 0.5, 0.8, 0.4, 0.5, 0.6), '')
        self.assertEqual(called(0.3, 0.5, 0.8, 0.4, 0.5, 0.6, None), '')
        self.assertEqual(called(0.3, 0.5, 0.8, 0.4, 0.5, 0.6, 0.5), 'better')
        self.assertEqual(called(0.3, 0.5, 1.1, 0.4, 0.5, 0.6, 0.5), 'open')
        self.assertEqual(called(0.3, 0.5, 0.9, 0.4, 0.5, 0.6, 1.1), 'open')
        self.assertEqual(called(1.1, 1.5, 2.0, 1.4, 1.5, 1.6, 1.5), 'worse')
        self.assertEqual(called(0.9, 1.5, 2.0, 1.4, 1.5, 1.6, 1.5), 'open')
        self.assertEqual(called(0.9, 1.0, 1.1, 0.9, 1.0, 1.1, 1.0), 'the same')
        self.assertEqual(called(0.7, 0.9, 1.1, 0.9, 1.0, 1.1, 0.8), 'open')
        report = measured.report(self.rounds(1, self.PAIRS[:6]))
        self.assertIn('no verdict from fewer than 4 pairs; pairs', report)


class ForTheFit(unittest.TestCase):
    def test_it_is_real_work_to_the_fit(self):
        lines = file_of(asks(1000, 1), tap(3000, a=1), {'t': 3200, 'e': 'shows', 'a': 1},
                        {'t': 6000, 'e': 'key', 'n': 1, 'a': 1, 'until': 6000}, stops(6100, 1),
                        {'t': 8000, 'e': 'front', 'now': False}, tap(8100), {'t': 50_000, 'e': 'front', 'now': True},
                        asks(51_000, 2), dock(54_000, 2), {'t': 56_000, 'e': 'scroll', 'x': 1, 'y': 1, 'on': 'terminal'})
        whole = measured.together([measured.at_work('one', lines), measured.at_work('two', lines)])
        found = gaps.gaps_at_work(whole)
        kinds = [gap.kind for gap in found]
        self.assertEqual(kinds, ['open>key', 'answer>scroll'] * 2)
        self.assertEqual([gap.seconds for gap in found], [3.0, 2.0] * 2)
        # How long the terminal took to come, and then the reaction to it.
        self.assertAlmostEqual(found[0].wait, 0.2 + gaps.REACTION)


if __name__ == '__main__':
    unittest.main()
