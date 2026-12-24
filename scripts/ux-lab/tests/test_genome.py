"""The genome: ids, fields that only matter together, and a night's designs."""
import json
from pathlib import Path
import sys
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent)]

import fake_lab  # noqa: E402
import genome  # noqa: E402
import stats  # noqa: E402


def space(fields=None, defaults=None):
    return genome.Space(fields or fake_lab.SPACE, defaults or fake_lab.DEFAULTS)


class Ids(unittest.TestCase):
    def test_equal_designs_have_one_id(self):
        self.assertEqual(genome.design_id({'a': 44, 'b': 0.35}), genome.design_id({'b': 0.3499999940395355, 'a': 44.0}))
        self.assertNotEqual(genome.design_id({'a': 44}), genome.design_id({'a': 45}))
        self.assertNotEqual(genome.design_id({'a': 1}), genome.design_id({'a': True}))

    def test_defaults_and_idle_fields_are_not_part_of_a_design(self):
        made = space()
        self.assertEqual(made.clean({'button_height': 44, 'question_lines': 4}), {})
        # A chain: the button's height needs the button, the button needs the card.
        self.assertEqual(made.clean({'answer_on_card': True, 'button_height': 60}), {})
        whole = {'inbox': 'main', 'answer_on_card': True, 'button_height': 60}
        self.assertEqual(made.clean({**whole, 'question_lines': 2.0}), whole)

    def test_needs_may_name_other_ways(self):
        fields = {'fields': {'size': {'values': [1, 2], 'needs': [{'a': [True]}, {'b': [True]}]}}}
        made = space(fields, {'a': False, 'b': False, 'size': 1})
        self.assertEqual(made.clean({'size': 2}), {})
        self.assertEqual(made.clean({'b': True, 'size': 2}), {'b': True, 'size': 2})

    def test_needs_of_fields_the_lab_does_not_have_are_left_out(self):
        fields = {'fields': {'size': {'values': [1, 2], 'needs': {'a': [True], 'later': ['x']}}}}
        made = space(fields, {'a': False, 'size': 1})
        self.assertEqual((made.clean({'size': 2}), made.clean({'a': True, 'size': 2})), ({}, {'a': True, 'size': 2}))

    def test_an_unknown_field_is_refused(self):
        with self.assertRaisesRegex(genome.BadDesign, 'no field nonsense'):
            space().clean({'nonsense': 1})


class Fields(unittest.TestCase):
    def test_the_lab_decides_which_fields_exist(self):
        fields = {'fields': {**fake_lab.SPACE['fields'], 'later': {'values': [1, 2]}}, 'never': ['hidden_waiting']}
        made = space(fields, {**fake_lab.DEFAULTS, 'speed': 3})
        self.assertEqual(made.absent, ['later'])
        self.assertEqual(made.unsearched, ['speed'])
        self.assertNotIn('hidden_waiting', made.values)
        self.assertEqual(made.values['auto_advance'], [False, True])  # a switch needs no entry

    def test_the_real_space_names_values_and_known_needs(self):
        real = json.loads((HERE.parent / 'space.json').read_text())
        for name, entry in real['fields'].items():
            self.assertGreaterEqual(len(entry['values']), 2, name)
            self.assertEqual(len(entry['values']), len({genome.canonical(v) for v in entry['values']}), name)
            needs = entry.get('needs', [])
            for need in [needs] if isinstance(needs, dict) else needs:
                for field, allowed in need.items():
                    self.assertIn(field, real['fields'], name)
                    self.assertLessEqual({genome.canonical(v) for v in allowed},
                                         {genome.canonical(v) for v in real['fields'][field]['values']}, name)
        self.assertGreaterEqual(len(real['devices']), 2)
        self.assertLessEqual(set(real['first_round']), set(real['tasks']))

    def test_both_controls_are_written_down(self):
        named = genome.load_named(HERE.parent / 'designs')
        self.assertEqual({name for name, entry in named.items() if entry['role'] == 'control'},
                         {'hidden-waiting', 'tiny-targets'})
        real = json.loads((HERE.parent / 'space.json').read_text())
        for entry in named.values():
            if entry['role'] == 'control':
                self.assertLessEqual(set(entry['design']), set(real['never']))


class Proposals(unittest.TestCase):
    def propose(self, count=300, previous=(), named=fake_lab.CONTROLS):
        notes = []
        # Enough different designs for the test: more values.
        fields = json.loads(json.dumps(fake_lab.SPACE))
        fields['fields']['button_height']['values'] = list(range(30, 70))
        made = genome.propose(space(fields), count, named, previous, stats.seeded('test'), notes)
        return made, notes

    def test_a_night_has_what_was_asked_for(self):
        previous = [{'inbox': 'main', 'answer_on_card': True}, {'gone': 1}]
        designs, notes = self.propose(previous=previous)
        self.assertEqual(len(designs), 300)
        self.assertEqual(next(iter(designs.values()))['name'], 'today')
        origins = [entry['origin'].split(' ')[0] for entry in designs.values()]
        for kind, least in (('mutation', 80), ('mixture', 10), ('random', 80), ('best', 1)):
            self.assertGreaterEqual(origins.count(kind), least, kind)
        self.assertEqual([entry['name'] for entry in designs.values() if entry['role'] == 'control'],
                         ['hidden-waiting', 'tiny-targets'])
        self.assertEqual(len(notes), 1)
        self.assertIn('no field gone', notes[0])

    def test_no_searched_design_is_a_control(self):
        designs, _ = self.propose()
        self.assertEqual(sum('hidden_waiting' in one['design'] or 'tiny_targets' in one['design']
                             for one in designs.values()), 2)

    def test_the_same_night_proposes_the_same_designs(self):
        self.assertEqual(self.propose(), self.propose())

    def test_too_small_a_space_is_said(self):
        notes = []
        made = genome.propose(space({'fields': {}}, {'a': False}), 50, {}, [], stats.seeded(1), notes)
        self.assertEqual(len(made), 2)
        self.assertIn('2 of the 50', notes[0])

    def test_named_designs_may_be_bare(self):
        with tempfile.TemporaryDirectory() as folder:
            Path(folder, 'bold.json').write_text('{"inbox": "main"}')
            self.assertEqual(genome.load_named(folder)['bold'],
                             {'design': {'inbox': 'main'}, 'about': '', 'role': 'idea'})


if __name__ == '__main__':
    unittest.main()
