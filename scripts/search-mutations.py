#!/usr/bin/env python3
"""Negative controls for sidebar search (issue #138, AC24).

Each mutation removes or inverts one guard of the search panel; the named
host test must then fail, after its own "opened" precondition. Every source
file is restored byte for byte after each run.

  search-mutations.py host            # cargo test per mutation (guarded)
  search-mutations.py host LABEL...   # only these mutations

Prints `SEARCH_MUTATION <label>: <test> FAILED AS REQUIRED` or `DID NOT FAIL`
per entry, then `SEARCH_RESTORED PASS|FAIL`; exits non-zero unless every
mutation failed its test and the restored tree passes.
"""
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
SRC = 'crates/yebisu/src/'
SEARCH = SRC + 'shell/search.rs'
VIEW = SRC + 'shell/search/view.rs'
T = 'shell::search::tests::'

# (label, [(file, before, after)], failing test path)
MUTATIONS = [
    ('open-over-sheet',
     [(SEARCH, '        if self.input_modal() {\n            self.terminal.live.status = "Close the sheet first".into();',
       '        if false {\n            self.terminal.live.status = "Close the sheet first".into();')],
     T + 'open::open_refused_over_sheets'),
    ('open-over-find',
     [(SEARCH, '        if self.find_asked() {\n            self.terminal.live.status = "Close Find first".into();',
       '        if false {\n            self.terminal.live.status = "Close Find first".into();')],
     T + 'open::open_refused_over_find'),
    ('opens-empty',
     [(SRC + 'input_port/world.rs', '            field::SEARCH => self.sidebar_filter(),\n', '')],
     T + 'open::it_opens_with_the_kept_filter'),
    ('compact-threshold',
     [(SEARCH, '        if compact {\n            Presentation::Sheet', '        if !compact {\n            Presentation::Sheet')],
     T + 'open::open_presentation_follows_the_compact_width'),
    ('popover-elsewhere',
     [(VIEW, '            (at - length / 2.)\n', '            at\n')],
     T + 'open::the_popover_is_over_the_magnifier'),
    ('query-ignored',
     [(SEARCH, '            self.set_sidebar_filter(&query);\n', '')],
     T + 'events::query_sets_filter_and_sidebar'),
    ('composition-is-a-query',
     [(SEARCH, '        if typed.marked().is_some() {', '        if false {')],
     T + 'events::a_composition_counts_when_it_is_over'),
    ('composition-lost-at-close',
     [(SEARCH, '            self.set_sidebar_filter(&typed);\n', '            let _ = typed;\n')],
     T + 'events::a_composition_counts_when_it_is_over'),
    ('clear-field-kept',
     [(SEARCH, '        self.input_port.core.set_text(field::SEARCH, "");\n', '')],
     T + 'events::clear_requested_empties_field'),
    ('escape-keeps',
     [(SEARCH, '        if how == Dismissal::Escape {', '        if false {')],
     T + 'events::escape_clears_filter'),
    ('others-clear',
     [(SEARCH, '        if how == Dismissal::Escape {', '        if true {')],
     T + 'events::user_dismissals_keep_filter'),
    ('outside-tap-ignored',
     [(VIEW, '                        this.close_search(Dismissal::OutsideTap, window, cx);\n', '                        let _ = (&this, &window);\n')],
     T + 'events::user_dismissals_keep_filter'),
    ('failed-row-closes',
     [(SEARCH, '                tracing::warn!(%error, "search row did not open");\n',
       '                tracing::warn!(%error, "search row did not open");\n'
       '                self.close_search(Dismissal::Selected, window, cx);\n')],
     T + 'select::failed_open_keeps_panel_with_message'),
    ('opened-row-stays',
     [(SEARCH, '            Ok(()) => self.close_search(Dismissal::Selected, window, cx),\n', '            Ok(()) => {}\n')],
     T + 'select::select_h1_space'),
    ('banner-empty-only',
     [(SRC + 'shell/sidebar/view.rs', '        list = list.children(self.render_filter_banner(cx));\n',
       '        if agents.is_empty() && !rows.iter().any(|row| matches!(row, ListRow::Space(_))) {\n'
       '            list = list.children(self.render_filter_banner(cx));\n'
       '        }\n')],
     T + 'display::clear_with_results'),
    ('accent-missing',
     [(SRC + 'shell/filter.rs', '    } else {\n        color::ACCENT\n    }\n}\n',
       '    } else {\n        color::MUTED\n    }\n}\n')],
     T + 'display::magnifier_accent_and_label'),
]


def apply(edits):
    originals = {}
    for relative, before, after in edits:
        path = ROOT / relative
        originals.setdefault(path, path.read_bytes())
        text = path.read_text()
        if text.count(before) != 1:
            restore(originals)
            sys.exit(f'anchor not unique in {relative}: {before!r}')
        path.write_text(text.replace(before, after))
    return originals


def restore(originals):
    for path, data in originals.items():
        path.write_bytes(data)
        if path.read_bytes() != data:
            sys.exit(f'restore failed: {path}')


def test(name=None):
    args = [sys.executable, str(ROOT / 'scripts' / 'guarded.py'), 'cargo', 'test', '--locked', '-p', 'yebisu']
    if name:
        args += ['--', '--exact', name]
    return subprocess.run(args, cwd=ROOT, text=True, capture_output=True)


def host(only):
    for label, edits, _ in MUTATIONS:
        for relative, before, _ in edits:
            if (ROOT / relative).read_text().count(before) != 1:
                sys.exit(f'{label}: anchor not unique in {relative}: {before!r}')
    failures = 0
    for label, edits, name in MUTATIONS:
        if only and label not in only:
            continue
        originals = apply(edits)
        try:
            result = test(name)
        finally:
            restore(originals)
        output = result.stdout + result.stderr
        failed = result.returncode != 0 and f'{name} ... FAILED' in output
        broke = result.returncode != 0 and 'error[' in output
        verdict = 'FAILED AS REQUIRED' if failed else ('DID NOT COMPILE' if broke else 'DID NOT FAIL')
        print(f'SEARCH_MUTATION {label}: {name} {verdict}', flush=True)
        failures += not failed
    restored = test()
    tail = (restored.stdout + restored.stderr).strip().splitlines()[-3:]
    print('SEARCH_RESTORED', 'PASS' if restored.returncode == 0 else 'FAIL', *tail, flush=True)
    sys.exit(1 if failures or restored.returncode else 0)


if __name__ == '__main__':
    if sys.argv[1:2] == ['host']:
        host(set(sys.argv[2:]))
    else:
        sys.exit(__doc__)
