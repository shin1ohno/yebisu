"""ux-lab.yml: read-only, pinned, and its rounds follow each other."""
from pathlib import Path
import re
import unittest

WORKFLOW = Path(__file__).resolve().parents[3] / '.github/workflows/ux-lab.yml'


class Workflow(unittest.TestCase):
    def setUp(self):
        self.text = WORKFLOW.read_text(encoding='utf-8')
        self.jobs = dict(re.findall(r'^  ([\w-]+):\n((?:    .*\n|  #.*\n|\n)+)', self.text.split('\njobs:\n')[1], re.M))

    def test_it_may_only_read_and_knows_no_secret(self):
        self.assertEqual(re.findall(r'^ *permissions:\n((?: +\S.*\n)+)', self.text, re.M), ['  contents: read\n'])
        self.assertNotIn('secrets.', self.text)
        self.assertNotIn('pull_request_target', self.text)
        checkouts = self.text.count('uses: actions/checkout@')
        self.assertEqual((checkouts, self.text.count('persist-credentials: false')), (2, 2))

    def test_every_action_is_pinned_by_commit(self):
        actions = re.findall(r'uses: (\S+)(.*)', self.text)
        self.assertGreater(len(actions), 8)
        for action, comment in actions:
            self.assertRegex(action, r'^actions/[\w/-]+@[0-9a-f]{40}$')
            self.assertRegex(comment, r'^ # v\d+\.\d+\.\d+$')

    def test_each_round_starts_from_the_ranking_before_it(self):
        for number in range(1, 5):
            job = self.jobs[f'round-{number}']
            self.assertIn(f"ROUND: '{number}'\n      BEFORE: '{number - 1}'", job)
            self.assertIn('build' if number == 1 else f'needs: [build, rank-{number - 1}]', job)
            ranks = self.jobs['report' if number == 4 else f'rank-{number}']
            self.assertIn(f"ROUND: '{number}'\n      BEFORE: '{number - 1}'", ranks)
            self.assertIn(f'round-{number}]', ranks)
            # A lost shard must not end the night.
            self.assertIn('!cancelled()', ranks)
        self.assertNotIn('round-5', self.jobs)

    def test_text_from_outside_reaches_no_shell_line(self):
        for script in re.findall(r'run: \|\n((?: {10}.*\n|\n)+)', self.text) + re.findall(r'run: ([^|\n].*)', self.text):
            self.assertNotIn('${{', script)


if __name__ == '__main__':
    unittest.main()
