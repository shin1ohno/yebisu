#!/usr/bin/env python3
"""Builds lab.js and data.js of the public page.

usage: build.py WASM --new FILE... --old FILE... [--mac FILE...]

WASM is the lab for wasm32-unknown-unknown. The files are records of `sweep`,
one or many: the artifacts of .github/workflows/input-search.yml hold one for
each surface, `ipad-*.json` for --new and `mac-*.json` for --mac. --old is a
sweep of the port of 2c5fd08.
"""
import argparse
import base64
from itertools import combinations
import json
from pathlib import Path
import re
import sys

HERE = Path(__file__).resolve().parent
LAB = HERE.parent
FACTS = LAB.parents[1] / 'docs/uikit-facts.md'

PLAN = LAB / 'search.json'
COMPARED = LAB / 'src/legacy/README.md'

# The groups of events by what a person would call them. The map has a column
# for each of the families, and names every group in it that failed or is open.
FAMILIES = {
    'キーボード': {'Held': '押しっぱなし', 'Keys': '制御キー', 'Others': 'Tab・F1', 'Prefix': 'プレフィックスキー', 'Option': 'Option',
              'Symbol': 'Option で記号', 'Command': '⌘ を Ctrl に', 'Releases': '離した合図', 'Keyboard': 'キーボードの着脱'},
    '変換': {'Compose': '日本語', 'Pinyin': 'ピンイン', 'Zhuyin': '注音', 'Words': 'space・コンマ', 'Korean': '韓国語',
           'Accent': 'アクセント'},
    '画面で打つ': {'Soft': '画面のキーボード', 'Band': '補助キー列'},
    '画面と貼り付け': {'Responder': '受け手の交代', 'Paste': '貼り付け', 'Menu': 'メニュー',
                'Filled': 'はじめから文字のある欄', 'Job': 'ホストの確認中の欄'},
    '端末と接続': {'Switch': 'タブ切替', 'Host': 'ホストの都合', 'Connection': '切断・背面'},
}
GROUPS = {group: name for family in FAMILIES.values() for group, name in family.items()}
# On a Mac the lab has no software keyboard, so a search with these finds
# nothing of its own (choices.rs).
NOT_ON_A_MAC = {'Soft', 'Band'}
# A search composes in one language, and Option is Alt in it or not (sweep.rs).
EITHER = [{'Compose', 'Pinyin', 'Zhuyin'}, {'Option', 'Symbol'}]
SURFACES = {'find': '検索', 'palette': 'コマンド', 'search': 'サイドバー検索', 'hosts': 'ホスト追加', 'forward': 'ポート転送',
            'new-space': '新しいスペース', 'rename': '名前の変更', 'settings': '設定'}
KINDS = {
    # keep-sorted start
    'asked-for-quiet': 'UIKit に残りの文字を出させる',
    'background': '別のアプリへ',
    'band-control': '補助キー列の ctrl',
    'band-escape': '補助キー列の esc',
    'compose-abandon': '変換の取り消し',
    'compose-accept': '変換の確定',
    'compose-accept-part': '変換の一部だけ確定',
    'compose-again': '候補の更新で同じ文字が届き直す',
    'dictate': '音声入力',
    'disconnect': '切断',
    'field-tap': '入力欄をタップ',
    'foreground': '戻る',
    'hide-keyboard': 'キーボードを隠す',
    'job-begins': 'ホストの確認が始まる',
    'job-ends': 'ホストの確認が終わる',
    'key-accent': 'アクセントのキー',
    'key-alt-dead': 'Alt として使うアクセントのキー',
    'key-arrow': '矢印キー',
    'key-comma': 'コンマ',
    'key-command': 'Ctrl として使う ⌘+文字',
    'key-control': 'Ctrl+文字',
    'key-delete': '削除キー',
    'key-escape': 'Escape',
    'key-function': 'F1',
    'key-interrupt': 'Ctrl-C',
    'key-letter': '文字キーを押す',
    'key-option': 'Option+文字',
    'key-paste': '⌘V',
    'key-prefix': 'プレフィックスキー',
    'key-quote': '引用符のキー',
    'key-repeat': '押しっぱなしの繰り返し',
    'key-return': 'Return',
    'key-second-letter': '前のキーを離す前に次の文字',
    'key-shortcut': 'アプリの ⌘ 操作',
    'key-space': 'space',
    'key-tab': 'Tab',
    'key-up': 'キーを離す',
    'keyboard-attached': 'キーボードをつなぐ',
    'keyboard-detached': 'キーボードを外す',
    'late-callback': 'キーの文字が後から届く',
    'late-frame': '遅れて届く描画',
    'menu-close': 'メニューを閉じる',
    'menu-open': 'メニューを開く',
    'paste-failed': '貼り付けの失敗',
    'paste-ready': '貼り付けの準備完了',
    'paste-tap': 'メニューやボタンで貼り付け',
    'popup-close': 'ポップアップが消える',
    'popup-open': 'ポップアップが出る',
    'redial': 'つなぎ直し',
    'remote-focus': '他から切り替わる',
    'report-all': 'プログラムがキーを離した合図を求める',
    'resize': 'サイズ変更',
    'responder-gained': '入力の受け手になる',
    'responder-lost': '入力の受け手を外れる',
    'soft-delete': '画面の削除キー',
    'soft-letter': '画面のキーボードの文字',
    'soft-return': '画面の改行キー',
    'surface-close': '画面を閉じる',
    'surface-open': '画面を開く',
    'switch-answered': '切替の応答',
    'switch-answered-early': '描画より先に届く切替の応答',
    'switch-asked': 'タブ切替を頼む',
    'switch-failed': '切替を断られる',
    'switch-host': 'ホストの切替',
    'switch-korean': '韓国語への切替',
    'switch-source': '入力言語の切替',
    'terminal-tap': '端末をタップ',
    'text-changed-told': 'UIKit が変更を知る',
    'word-again': '確定した単語がもう一度届く',
    # keep-sorted end
}
SYMPTOMS = {'dead': 'どこにも打てない', 'misrouted': '別の場所に届く', 'lost': '消える', 'doubled': '二重になる', 'wrong-key': '違うキーになる', 'other': 'その他'}


class PageError(Exception):
    pass


def between(text, start, end):
    """The part of a source file from `start` to the next `end`."""
    _, found, rest = text.partition(start)
    if not found:
        raise PageError(f'the lab has no `{start}` any more')
    return rest.partition(end)[0]


def rules():
    """What `sweep` leaves out and adds, from its source: the surfaces that can
    open with text or do a job, and the three or four groups each that go with
    the pairs."""
    app, sweep = (LAB / 'src/app.rs').read_text(), (LAB / 'src/bin/sweep.rs').read_text()
    named = dict(re.findall(r'Self::(\w+) => "([a-z-]+)"', between(app, 'pub const fn name(self)', '\n    }')))
    only = {
        group: {named[surface] for surface in re.findall(r'Self::(\w+)', between(app, function, '\n    }'))}
        for group, function in (('Filled', 'pub const fn opens_with('), ('Job', 'pub const fn has_a_job('))
    }
    rows = re.findall(r'&\[([^&\]]+)\]', between(sweep, 'const NAMED: &[&[Group]] = ', '\n];'))
    named = [tuple(re.findall(r'Group::(\w+)', row)) for row in rows]
    if not all(only.values()) or not named or not all(len(one) in (3, 4) for one in named):
        raise PageError('sweep.rs or app.rs no longer says which searches there are')
    return only, named


def searches(groups, sizes, mac):
    """The keys of all records that `sweep` makes of these groups."""
    only, named = rules()
    picks = [picked for size in sizes if size < 3 for picked in combinations(groups, size)]
    picks += [one for one in named if max(sizes, default=0) > 1 and set(one) <= set(groups)]
    return [
        (surface, frozenset(picked), *window)
        for surface in SURFACES for picked in picks
        if all(len(one & set(picked)) < 2 for one in EITHER) and all(surface in only.get(group, SURFACES) for group in picked)
        for window in windows(picked, mac)
    ]


def of_the_lab():
    """The kinds, groups and surfaces that the lab knows, from its source."""
    source = {name: (LAB / 'src' / f'{name}.rs').read_text() for name in ('step', 'explore', 'app')}
    return {
        'kind': re.findall(r'"([a-z-]+)"', between(source['step'], 'pub fn kind(self)', '\n    }')),
        'group': re.findall(r'Self::(\w+)', between(source['explore'], 'pub const ALL: [Self;', '];')),
        'surface': re.findall(r'"([a-z-]+)"', between(source['app'], 'pub const fn name(self)', '\n    }')),
    }


def unnamed(known, records=()):
    """What the page would have to show and has no Japanese name for."""
    seen = {what: set(names) for what, names in known.items()}
    for one in records:
        seen['kind'].update(one['kinds'])
        seen['group'].update(one['groups'])
        seen['surface'].add(one['surface'])
    names = {'kind': KINDS, 'group': GROUPS, 'surface': SURFACES}
    return [f'{what} {name} has no name in build.py' for what in names for name in sorted(seen[what] - names[what].keys())]


def key(record):
    return record['surface'], frozenset(record['groups']), record['hardware'], record['tight']


def windows(groups, mac):
    """The windows `sweep` searches for `groups`: with and without a hardware
    keyboard, and one that the software keyboard fills."""
    return [(True, False), (False, False), (False, True)] if 'Soft' in groups and not mac else [(True, False)]


def load(paths):
    """The records of all files; none may be there twice."""
    records = {}
    for path in paths:
        for one in json.loads(Path(path).read_text()):
            if key(one) in records:
                raise PageError(f'{path}: {one["surface"]} {"+".join(one["groups"])} was in an earlier file')
            records[key(one)] = one
    return records


def cell(wanted, records):
    """What came of the searches `wanted`. One that did not run, or that
    stopped at its limit, leaves the cell open."""
    here = [records[one] for one in wanted if one in records]
    closed = sum(one['closed'] for one in here)
    faulty = sum(bool(one['faults']) for one in here)
    state = 'closed' if not wanted else 'none' if not here else 'faults' if faulty else 'closed' if closed == len(wanted) else 'open'
    return {'state': state, 'states': sum(one['states'] for one in here), 'closed': closed, 'of': len(wanted), 'faulty': faulty}


def group_line(group, wanted, records):
    """One group over all surfaces, and each surface where it failed or is
    open."""
    here = [one for one in wanted if group in one[1]]
    places = [{'surface': surface, **cell([one for one in here if one[0] == surface], records)} for surface in SURFACES]
    return {'name': GROUPS[group], 'state': cell(here, records)['state'], 'places': [one for one in places if one['state'] != 'closed']}


def atlas(name, records, mac=False):
    """One map: every surface with every family of events, and the groups that
    are not whole."""
    groups = [group for group in GROUPS if not (mac and group in NOT_ON_A_MAC)]
    sizes = sorted({len(one['groups']) for one in records.values()})
    wanted = searches(groups, sizes, mac)
    records = {one: record for one, record in records.items() if set(record['groups']) <= set(groups)}
    if strange := records.keys() - set(wanted):
        raise PageError(f'{name}: {len(strange)} records that `sweep` does not make, such as {sorted(map(str, strange))[0]}')
    families = {family: set(names) & set(groups) for family, names in FAMILIES.items() if set(names) & set(groups)}
    rows = [
        {'surface': surface, 'cells': [cell([one for one in wanted if one[0] == surface and picked & one[1]], records) for picked in families.values()]}
        for surface in SURFACES
    ]
    details = [group_line(group, wanted, records) for group in groups]
    ran = list(records.values())
    closed = sum(one['closed'] for one in ran)
    faulty = sum(bool(one['faults']) for one in ran)
    stopped, missing = len(ran) - closed, len(wanted) - len(ran)
    lead = f'新しいコアを {len(ran):,} 通りの探索で調べ、延べ {sum(one["states"] for one in ran):,} の状態を見ました。'
    lead += (f'文字が消える・二重になる・別の場所に届く・打てなくなるなどの違反は、{faulty:,} 通りで見つかっています。' if faulty
             else '文字が消える・二重になる・別の場所に届く・打てなくなるなどの違反は、見つかっていません。')
    # The search of the workflow combines more; without it this is a part.
    few = max(sizes, default=0) < json.loads(PLAN.read_text())['size']
    if stopped or missing or few:
        lead += f'この地図はまだ全体の一部です。すべての順番を試し終えたのは {closed:,} 通りです。'
        lead += f'{stopped:,} 通りは上限で止まりました。' if stopped else ''
        lead += f'{missing:,} 通りはまだ動かしていません。' if missing else ''
        lead += '2 種類の出来事を組み合わせた順番は、まだ含めていません。' if few else ''
    else:
        lead += 'どの探索も、新しい状態が出なくなるまで、すべての順番を試し終えました。'
    summary = f'{name}: {len(ran)} of {len(wanted)} searches, {closed} closed, {faulty} faulty'
    return {
        'name': name, 'lead': lead, 'families': list(families), 'rows': rows,
        'whole': [one['name'] for one in details if one['state'] == 'closed'],
        'open': sorted((one for one in details if one['state'] != 'closed'), key=lambda one: one['state'] != 'faults'),
    }, summary


def against_old(records):
    """2c5fd08 types Korean by taking syllables back, and the record calls what
    comes again doubled. So its Korean says nothing."""
    ran = [one for one in records.values() if 'Korean' not in one['groups']]
    faulty = sum(1 for one in ran if one['faults'])
    return f'同じ検査を今の版の写しにかけると、韓国語を除く {len(ran)} 通りの探索のうち {faulty} 通りで違反が出ます。'


LAYERS = {'core': '入力コア', 'app': 'アプリのつなぎ目', 'none': '製品の不具合ではない'}
STATUS = {'to be put back': '検査を準備中', 'waits for the port': '移植のあとで検査', 'pinned': '部品の側で直り、その版に固定'}


NONE = '対象外(製品の不具合ではない)'


def fix(record):
    """One row: done only when the fault was put back and a check caught it."""
    parts = [record, *record.get('more', [])]
    layer = record['layer']
    caught = [part for part in parts if part['status'].startswith('caught')]
    done = layer == 'none' or len(caught) == len(parts)
    if layer == 'none':
        now = NONE
    elif done and any(part.get('by') == 'source' for part in parts):
        now = '戻すと、外した仕組みがまたあることをソースの検査が見つける'
    elif done:
        now = '戻すと検査が気づく'
    elif caught:
        now = 'コアの分は戻すと検査が気づく。アプリの分は' + STATUS.get(next(part['status'] for part in parts if part not in caught), '検査を準備中')
    else:
        now = STATUS.get(next(part['status'] for part in parts if not part['status'].startswith('caught')), '検査を準備中')
    row = {'id': record['id'], 'sha': record['sha'], 'title': record['ja'], 'symptom': record['symptom'], 'done': done,
           'now': f'{LAYERS[layer]}：{now}' if layer != 'none' else now}
    for name in ('scenario', 'soft', 'exact', 'mac'):
        if record.get(name):
            row[name] = record[name]
    return row


COLUMNS = [('old', '今の版'), ('new', '新しい版'), ('old_fast', '速打ち：今'), ('new_fast', '速打ち：新'), ('old_stall', '停止中：今'),
           ('new_stall', '停止中：新')]


REAL = [('old', '今の版'), ('new', '新しい版')]
SPOKEN = {'en': '英語', 'fr': 'フランス語', 'ja': '日本語(ローマ字)', 'ja-kana': '日本語(かな)', 'zh-pinyin': '中国語(ピンイン)',
          'zh-zhuyin': '中国語(注音)', 'ko': '韓国語'}


def real(results):
    """What `real.json` holds, of the results.json files of the two builds
    (scripts/ios/real-input): how many of the same scenarios each passed."""
    builds = {result['build']: result for result in results}
    if builds.keys() != {'old', 'new'} or builds['old']['suite'] != builds['new']['suite']:
        raise PageError('--real wants the results of both builds, old and new, of one suite')
    verdicts = {name: {one['id']: one for one in result['scenarios']} for name, result in builds.items()}
    if verdicts['old'].keys() != verdicts['new'].keys():
        raise PageError('the two builds did not play the same scenarios')
    rows = []
    for key, name in SPOKEN.items():
        ids = [one for one, played in verdicts['new'].items() if played['language'] == key]
        if ids:
            rows.append({'name': name, 'all': len(ids),
                         **{build: sum(played[one]['verdict'] == 'pass' for one in ids) for build, played in verdicts.items()}})
    if sum(row['all'] for row in rows) != len(verdicts['new']):
        raise PageError('a language of the suite has no name here')
    return {
        'commits': {name: result['commit'][:7] for name, result in builds.items()},
        'not_driven': {name: sum(one['verdict'] in ('blocked', 'missing') for one in played.values())
                       for name, played in verdicts.items()},
        # A shell that edits its line shows these right all the same.
        'looks_right': {name: sum(one['verdict'] != 'pass' and bool(one['problems'])
                                  and all(problem.endswith('show it right') for problem in one['problems'])
                                  for one in played.values())
                        for name, played in verdicts.items()},
        'rows': rows,
    }


def sealed(rows, known=COLUMNS):
    """The table of unseen scenarios. A row can lack the counts of the stall;
    then the total has none either."""
    columns = [(name, label) for name, label in known if any(name in row for row in rows)]
    total = {'name': '合計'}
    for name in ('all', *(name for name, _ in columns)):
        if all(name in row for row in rows):
            total[name] = sum(row[name] for row in rows)
    return {'columns': columns, 'rows': [*rows, total]}


def numbers(pattern, text, where):
    """The numbers of a sentence that the page repeats."""
    match = re.search(pattern, text)
    if not match:
        raise PageError(f'{where} has no "{pattern}" any more')
    return match.groupdict()


def recorded(text):
    """How much of UIKit was recorded, and what the page says of it."""
    runs = [int(count) for count in re.findall(r'(\d+) scenarios \|', text)]
    if not runs:
        raise PageError(f'{FACTS.name} does not say how much was recorded')
    return {
        'scenarios': sum(runs), 'runs': len(runs),
        **numbers(r'median (?P<median>\d+) ms, 95% under (?P<most>\d+) ms, longest (?P<longest>\d+) ms', text, FACTS.name),
        **numbers(r'Of (?P<pairs>\d+) neighbouring pairs (?P<together>\d+) came in the same run loop turn', text, FACTS.name),
        **numbers(r'accent and key both arrive and the next letter is plain, (?P<accents>\d+) of (?P=accents)\.', text, FACTS.name),
    }


def compared(text):
    """The runs that were given to the port and to the real application."""
    runs = [(int(agree), int(count)) for agree, count in re.findall(r'\| (\d+) of (\d+) \|', text)]
    if not runs:
        raise PageError('src/legacy/README.md does not say how the port was compared')
    return {'agreed': f'{sum(agree for agree, _ in runs):,}', 'compared': f'{sum(count for _, count in runs):,}'}


def filled(value, facts):
    if isinstance(value, str):
        return value.format(**facts)
    if isinstance(value, list):
        return [filled(one, facts) for one in value]
    return {name: filled(one, facts) for name, one in value.items()} if isinstance(value, dict) else value


def session(told):
    """The owner's session. It is open once `state` no longer begins with
    "not yet"."""
    return {**told, 'open': not told['state'].startswith('まだ'), 'minutes': sum(step['minutes'] for step in told['steps'])}


def hard_on(played):
    """What a build did not pass and is not as bad as the table looks."""
    def told(counts):
        return '、'.join(f'{label}で {counts[name]} 件' for name, label in REAL if counts[name])
    notes = ''
    if found := told(played['looks_right']):
        notes += f'途中の音節と ⌫ も届いただけの操作も、不合格にしています({found})。行を編集できるシェルなら、画面では正しく見えます。'
    if found := told(played['not_driven']):
        notes += f'検査用の機械が遅く、最後まで打てなかった操作も、合格には数えていません({found})。'
    return notes


def page(new, old, mac=None, stall=None):
    """What data.js holds, and a line for each map."""
    if problems := unnamed(of_the_lab(), [*new.values(), *old.values(), *(mac or {}).values(), *(stall or {}).values()]):
        raise PageError('\n'.join(problems))
    past = json.loads((LAB / 'past-faults.json').read_text())
    listed = [fix(record) for record in past]
    parts = [part for record in past if record['layer'] != 'none' for part in (record, *record.get('more', []))]
    unseen = json.loads((HERE / 'sealed.json').read_text())
    table = sealed(unseen['rows'])
    played = json.loads((HERE / 'real.json').read_text())
    real_table = sealed(played['rows'], REAL)
    facts = {
        **recorded(FACTS.read_text()),
        **compared(COMPARED.read_text()),
        **table['rows'][-1],
        'commit': unseen['commit'],
        **{f'real_{name}': count for name, count in real_table['rows'][-1].items()},
        **{f'real_{name}_commit': commit for name, commit in played['commits'].items()},
        'put_back': sum(part['status'] != 'pinned' for part in parts),
        'caught': sum(part['status'].startswith('caught') for part in parts),
        'pinned': sum(part['status'] == 'pinned' for part in parts),
        'by_source': sum(part.get('by') == 'source' for part in parts),
    }
    status = json.loads((HERE / 'status.json').read_text())
    if facts.keys() >= {'new_stall', 'old_stall', 'new_fast', 'old_fast'}:
        status['sealed_lead'] += status['sealed_stall']
    del status['sealed_stall']
    status = filled(status, facts)
    maps = [atlas('iPad', new), *([atlas('iPad、アプリが止まった間', stall)] if stall else []),
            *([atlas('Mac(想定)', mac, mac=True)] if mac else [])]
    kinds = {kind for record in [*new.values(), *(mac or {}).values()] for kind in record['kinds']}
    return {
        'surfaces': SURFACES,
        'timing': status['timing'],
        'presets': json.loads((HERE / 'presets.json').read_text()),
        'asks': status['asks'],
        'session': session(json.loads((HERE / 'session.json').read_text())),
        'changes': status['changes'],
        'map': {
            'timings': [one for one, _ in maps],
            'note': status['map_note'] + against_old(old),
            'kinds': [name for kind, name in KINDS.items() if kind in kinds],
        },
        'fixes': {'lead': status['fixes_lead'], 'note': status['fixes_note'], 'symptoms': SYMPTOMS, 'list': listed},
        'sealed': {'lead': status['sealed_lead'], 'note': status['sealed_note'], **table},
        'real': {'lead': status['real_lead'], 'note': status['real_note'] + hard_on(played), **real_table},
        'progress': status['progress'],
        'stamp': status['stamp'],
    }, [line for _, line in maps]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('wasm', type=Path)
    parser.add_argument('--real', nargs=2, type=Path, metavar='FILE', help='results.json of the old and the new build, kept in real.json')
    for name, wanted in (('new', True), ('old', True), ('mac', False), ('stall', False)):
        parser.add_argument(f'--{name}', nargs='+', type=Path, required=wanted, metavar='FILE')
    args = parser.parse_args()
    try:
        if args.real:
            kept = real([json.loads(path.read_text()) for path in args.real])
            (HERE / 'real.json').write_text(json.dumps(kept, ensure_ascii=False, indent=1) + '\n')
        data, lines = page(load(args.new), load(args.old), *(load(files) if files else None for files in (args.mac, args.stall)))
    except PageError as error:
        sys.exit(f'build.py: {error}')
    wasm = base64.b64encode(args.wasm.read_bytes()).decode()
    (HERE / 'lab.js').write_text(f"const LAB_WASM = '{wasm}';\n")
    (HERE / 'data.js').write_text('const DATA = ' + json.dumps(data, ensure_ascii=False) + ';\n')
    print('\n'.join(lines))


if __name__ == '__main__':
    main()
