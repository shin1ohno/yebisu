#!/usr/bin/env python3
"""Builds lab.js and data.js of the public page.

usage: build.py WASM NEW.json OLD.json STATUS.json
"""
import base64
import json
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
GROUPS = {'Held': '押しっぱなし', 'Keys': '制御キー', 'Accent': 'アクセント', 'Compose': '変換', 'Soft': '画面のキーボード',
          'Band': '補助キー列', 'Responder': '受け手の交代', 'Paste': '貼り付け', 'Menu': 'メニュー', 'Switch': 'タブ切替',
          'Host': 'ホストの都合', 'Connection': '切断・背面'}
SURFACES = ['find', 'palette', 'search', 'hosts', 'forward', 'new-space', 'rename', 'settings']
KINDS = {
    'key-letter': '文字キーを押す', 'key-second-letter': '前のキーを離す前に次の文字', 'key-accent': 'アクセントのキー', 'key-return': 'Return', 'key-escape': 'Escape', 'key-delete': '削除キー',
    'key-arrow': '矢印キー', 'key-interrupt': 'Ctrl-C', 'key-control': 'Ctrl+文字', 'key-shortcut': 'アプリの ⌘ 操作', 'key-paste': '⌘V',
    'key-repeat': '押しっぱなしの繰り返し', 'key-up': 'キーを離す', 'soft-letter': '画面のキーボードの文字', 'soft-return': '画面の改行キー',
    'soft-delete': '画面の削除キー', 'band-control': '補助キー列の ctrl', 'band-escape': '補助キー列の esc', 'dictate': '音声入力',
    'hide-keyboard': 'キーボードを隠す', 'switch-source': '入力言語の切替', 'compose-accept': '変換の確定', 'compose-accept-part': '変換の一部だけ確定', 'compose-accept-twice': '確定が二度届く',
    'compose-abandon': '変換の取り消し', 'late-callback': 'UIKit の遅い応答', 'text-changed-told': 'UIKit が変更を知る', 'responder-gained': '入力の受け手になる',
    'responder-lost': '入力の受け手を外れる', 'surface-open': '画面を開く', 'surface-close': '画面を閉じる', 'field-tap': '入力欄をタップ',
    'terminal-tap': '端末をタップ', 'menu-open': 'メニューを開く', 'menu-close': 'メニューを閉じる', 'paste-ready': '貼り付けの準備完了',
    'paste-failed': '貼り付けの失敗', 'switch-asked': 'タブ切替を頼む', 'switch-answered': '切替の応答', 'switch-failed': '切替を断られる',
    'remote-focus': '他から切り替わる', 'popup-open': 'ポップアップが出る', 'popup-close': 'ポップアップが消える', 'resize': 'サイズ変更',
    'late-frame': '遅れて届く描画', 'disconnect': '切断', 'redial': 'つなぎ直し', 'background': '別のアプリへ', 'foreground': '戻る',
    'switch-host': 'ホストの切替'}
SYMPTOMS = {'dead': 'どこにも打てない', 'misrouted': '別の場所に届く', 'lost': '消える', 'doubled': '二重になる', 'wrong-key': '違うキーになる', 'other': 'その他'}


def grid(records):
    rows = []
    for surface in SURFACES:
        cells = []
        for group in GROUPS:
            here = [one for one in records if one['surface'] == surface and group in one['groups']]
            cells.append({
                'states': sum(one['states'] for one in here),
                'closed': bool(here) and all(one['closed'] for one in here),
                'faults': sum(sum(one['faults'].values()) for one in here),
            })
        rows.append({'surface': surface, 'cells': cells})
    return rows


LAYERS = {'core': '入力コア', 'app': 'アプリのつなぎ目', 'none': '製品の不具合ではない'}
STATUS = {'to be put back': '検査を準備中', 'waits for the port': '移植のあとで検査'}


NONE = '対象外(製品の不具合ではない)'


def fix(record):
    """One row: done only when the fault was put back and a check caught it."""
    parts = [record, *record.get('more', [])]
    layer = record['layer']
    caught = [part for part in parts if part['status'].startswith('caught')]
    done = layer == 'none' or len(caught) == len(parts)
    if layer == 'none':
        now = NONE
    elif done:
        now = '戻すと検査が気づく'
    elif caught:
        now = 'コアの分は戻すと検査が気づく。アプリの分は移植のあと'
    else:
        now = STATUS.get(next(part['status'] for part in parts if not part['status'].startswith('caught')), '検査を準備中')
    row = {'id': record['id'], 'sha': record['sha'], 'title': record['ja'], 'symptom': record['symptom'], 'done': done,
           'now': f'{LAYERS[layer]}：{now}' if layer != 'none' else now}
    for name in ('scenario', 'soft', 'exact', 'mac'):
        if record.get(name):
            row[name] = record[name]
    return row


def sealed(status):
    rows = json.loads((HERE / 'sealed.json').read_text())['rows']
    count = {name: sum(row[name] for row in rows) for name in ('all', 'new', 'old')}
    total = {'name': '合計', **count}
    return {'lead': status['sealed_lead'].format(**count), 'note': status['sealed_note'], 'rows': [*rows, total]}


def main(wasm, new, old, status):
    data = base64.b64encode(Path(wasm).read_bytes()).decode()
    (HERE / 'lab.js').write_text(f"const LAB_WASM = '{data}';\n")
    new = json.loads(Path(new).read_text())
    old = json.loads(Path(old).read_text())
    status = json.loads(Path(status).read_text())
    kinds = {}
    for record in new:
        for kind, count in record['kinds'].items():
            kinds[kind] = kinds.get(kind, 0) + count
    states = sum(one['states'] for one in new)
    steps = sum(one['steps'] for one in new)
    closed = sum(one['closed'] for one in new)
    faults = sum(sum(one['faults'].values()) for one in new)
    old_searches = sum(1 for one in old if one['faults'])
    listed = [fix(record) for record in json.loads((HERE.parent / 'past-faults.json').read_text())]
    caught = sum(row['done'] and row['now'] != NONE for row in listed)
    partly = sum('コアの分は' in row['now'] for row in listed)
    page = {
        'presets': json.loads((HERE / 'presets.json').read_text()),
        'asks': status['asks'],
        'map': {
            'lead': (f'画面 8 種類それぞれについて、出来事の種類を 2 つずつ組み合わせ、起こり得る順番を機械が全部たどります。'
                     f'新しいコアでは {len(new)} 通りの探索で延べ {states:,} の状態、{steps:,} の出来事を試し、'
                     f'消失・重複・誤配送・追い越し・打てない状態は {faults} 件でした。'
                     f'このうち {closed} 通りは新しい状態が出なくなるまで調べ終え、{len(new) - closed} 通りは上限で打ち切っています。'),
            'note': (f'数字は、その画面とその種類の出来事を含む探索で現れた状態の延べ数です。青は調べ終えた欄、色なしは打ち切りを含む欄、赤は違反が見つかった欄です。'
                     f'同じ検査を今の版の写しにかけると、1 種類ずつの探索 {len(old)} 通りのうち {old_searches} 通りで違反が出ます。{status["map_note"]}'),
            'groups': [{'label': label} for label in GROUPS.values()],
            'rows': grid(new),
            'kinds': [[KINDS.get(kind, kind), count] for kind, count in sorted(kinds.items(), key=lambda item: -item[1])],
        },
        'fixes': {'lead': status['fixes_lead'].format(caught=caught, partly=partly), 'symptoms': SYMPTOMS, 'list': listed},
        'sealed': sealed(status),
        'progress': status['progress'],
        'stamp': status['stamp'],
    }
    (HERE / 'data.js').write_text('const DATA = ' + json.dumps(page, ensure_ascii=False) + ';\n')
    print(f'{len(new)} searches, {closed} closed, {states} states, {steps} steps, {faults} faults; old {old_searches}/{len(old)}')


if __name__ == '__main__':
    main(*sys.argv[1:])
