"""agent-menu-check.py (SH1-347): the receiving-side checks it judges after the Simulator run."""
import importlib.util
import json
from pathlib import Path
import unittest

SPEC = importlib.util.spec_from_file_location('agent_menu_check', Path(__file__).with_name('agent-menu-check.py'))
CHECK = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(CHECK)


def focus(pane):
    return {'ClientShellEndpointRequest': {'request': json.dumps({'method': 'pane.focus', 'params': {'pane_id': pane}}),
                                           'request_id': '1'}}


def attach(terminal, known=True):
    return {'method': 'terminal.attach', 'terminal': terminal, 'known': known}


def stdout(*records):
    return '\n'.join('t = 1.0s AGENT MENU receipt ' + json.dumps(r) for r in records) + '\n'


RECEIPTS = (
    {'step': 'h1-start', 'secondary': 0, 'open': 0, 'pane': 'w1:p1'},
    {'step': 'h1-end', 'secondary': 3, 'open': 1, 'pane': 'w1:p1'},
    {'step': 'h2-start', 'secondary': 0, 'open': 0, 'pane': 't1'},
    {'step': 'h2-end', 'secondary': 1, 'open': 1, 'pane': 't2'},
)


class AgentMenuCheckTests(unittest.TestCase):
    def judge(self, peer=None, peer_text=None, core=None, core_text=None, out=None, exit_code=0, shots=CHECK.SHOTS):
        if peer_text is None:
            peer_text = '\n'.join(json.dumps(r) for r in ([focus('w1:p1')] if peer is None else peer))
        peer_records, peer_broken = CHECK.parse_jsonl(peer_text)
        if core_text is None:
            core = [{'method': 'terminal.list', 'terminal': None, 'known': None}, attach('t1'),
                    attach('t2')] if core is None else core
            core_text = '\n'.join(json.dumps(r) for r in core)
        records, broken = CHECK.parse_jsonl(core_text)
        found, receipt_broken = CHECK.receipts(stdout(*RECEIPTS) if out is None else out)
        return CHECK.verdicts(peer_records, peer_broken, records, broken, found, receipt_broken, exit_code,
                              set(shots))

    def failed(self, checked):
        return sorted(name for name, (ok, _) in checked.items() if not ok)

    def test_a_clean_run_passes(self):
        self.assertEqual(self.failed(self.judge()), [])

    def test_an_open_of_another_pane_fails(self):
        self.assertEqual(self.failed(self.judge(peer=[focus('w2:p2')])), ['herdr1-focus'])

    def test_a_second_herdr1_focus_fails(self):
        self.assertEqual(self.failed(self.judge(peer=[focus('w1:p1'), focus('w1:p1')])), ['herdr1-focus'])

    def test_a_missing_herdr1_focus_fails(self):
        self.assertEqual(self.failed(self.judge(peer=[])), ['herdr1-focus'])

    def test_a_missing_t2_attach_fails(self):
        self.assertEqual(self.failed(self.judge(core=[attach('t1')])), ['herdr2-attach-t2'])

    def test_a_second_t2_attach_fails(self):
        self.assertEqual(self.failed(self.judge(core=[attach('t1'), attach('t2'), attach('t2')])),
                         ['herdr2-attach-t2'])

    def test_an_empty_core_record_fails(self):
        self.assertEqual(self.failed(self.judge(core=[])), ['herdr2-attach-t2', 'herdr2-record-live'])

    def test_an_unknown_attach_or_a_new_terminal_fails(self):
        for stray in (attach('t9', known=False), {'method': 'terminal.run', 'terminal': None, 'known': None},
                      {'method': 'terminal.kill', 'terminal': 't2', 'known': None}):
            with self.subTest(stray=stray):
                core = [attach('t1'), attach('t2'), stray]
                self.assertIn('herdr2-no-stray', self.failed(self.judge(core=core)))

    def test_a_broken_core_line_fails(self):
        text = '\n'.join(json.dumps(r) for r in (attach('t1'), attach('t2'))) + '\n{"method": "terminal.att'
        self.assertEqual(self.failed(self.judge(core_text=text)), ['core-record-whole'])

    def test_a_broken_peer_line_fails(self):
        # One good H1 focus plus a cut-off line, which may have been a second focus.
        text = json.dumps(focus('w1:p1')) + '\n{"ClientShellEndpointRequest": {"request": "{\\"method'
        self.assertEqual(self.failed(self.judge(peer_text=text)), ['peer-record-whole'])

    def test_a_broken_or_missing_receipt_fails(self):
        whole = stdout(*RECEIPTS)
        self.assertIn('receipts-whole', self.failed(self.judge(out=whole + 'AGENT MENU receipt {"step": "h2-e\n')))
        self.assertIn('receipts-whole', self.failed(self.judge(out=stdout(*RECEIPTS[:3]))))

    def test_a_double_open_pick_fails(self):
        twice = [dict(r, open=2) if r['step'] in ('h1-end', 'h2-end') else r for r in RECEIPTS]
        self.assertEqual(self.failed(self.judge(out=stdout(*twice))), ['herdr1-open-once', 'herdr2-open-once'])

    def test_open_not_reaching_t2_fails(self):
        stuck = [dict(r, pane='t1') if r['step'] == 'h2-end' else r for r in RECEIPTS]
        self.assertEqual(self.failed(self.judge(out=stdout(*stuck))), ['herdr2-open-once'])

    def test_a_test_that_did_not_run_or_failed_fails(self):
        self.assertEqual(self.failed(self.judge(shots=CHECK.SHOTS[:1])), ['ran-agent-menu-h2'])
        self.assertEqual(self.failed(self.judge(shots=CHECK.SHOTS[1:])), ['ran-agent-menu-h1'])
        self.assertEqual(self.failed(self.judge(exit_code=65)), ['xcodebuild'])

    def test_an_open_before_the_menu_fails(self):
        # The start receipt already counts an Open, so the end's one Open is not the menu's pick.
        for step, verdict in (('h1-start', 'herdr1-open-once'), ('h2-start', 'herdr2-open-once')):
            with self.subTest(step=step):
                early = [dict(r, open=1) if r['step'] == step else r for r in RECEIPTS]
                self.assertEqual(self.failed(self.judge(out=stdout(*early))), [verdict])

    def test_an_unknown_t2_attach_fails(self):
        core = [attach('t1'), attach('t2', known=False)]
        self.assertEqual(self.failed(self.judge(core=core)), ['herdr2-attach-t2', 'herdr2-no-stray'])

    def test_a_repeated_receipt_fails(self):
        self.assertEqual(self.failed(self.judge(out=stdout(RECEIPTS[0], *RECEIPTS))), ['receipts-whole'])


if __name__ == '__main__':
    unittest.main()
