{
const $ = (id) => document.getElementById(id);
const bytes = Uint8Array.from(atob(LAB_WASM), (char) => char.charCodeAt(0));
const lab = new WebAssembly.Instance(new WebAssembly.Module(bytes), {}).exports;
const coder = new TextEncoder();
const reader = new TextDecoder();
/** One request to the lab, and its answer. */
const call = (request) => {
  for (const byte of coder.encode(JSON.stringify(request))) lab.put(byte);
  const length = lab.run();
  const answer = new Uint8Array(length);
  for (let at = 0; at < length; at++) answer[at] = lab.get(at);
  return JSON.parse(reader.decode(answer));
};

const SURFACES = {find: '検索', palette: 'コマンド', search: 'サイドバー検索', hosts: 'ホスト追加', forward: 'ポート転送', 'new-space': '新しいスペース', rename: '名前の変更', settings: '設定'};
const FIELDS = {find: ['検索する文字'], palette: ['コマンド名'], search: ['絞り込み'], hosts: ['ホスト', '表示名'], forward: ['ポート番号'], 'new-space': [], rename: ['新しい名前'], settings: ['設定ファイルの場所']};
const TERMINALS = {A: '端末 A', B: '端末 B', popup: 'ポップアップ', other: '別ホストの端末'};
const COMPOSED = 0xe000;
const KANA = 'kya きゃ kyu きゅ kyo きょ sha しゃ shu しゅ sho しょ cha ちゃ chu ちゅ cho ちょ nya にゃ nyu にゅ nyo にょ hya ひゃ hyo ひょ rya りゃ ryo りょ ja じゃ ju じゅ jo じょ shi し chi ち tsu つ ka か ki き ku く ke け ko こ sa さ si し su す se せ so そ ta た ti ち tu つ te て to と na な ni に nu ぬ ne ね no の ha は hi ひ fu ふ hu ふ he へ ho ほ ma ま mi み mu む me め mo も ya や yu ゆ yo よ ra ら ri り ru る re れ ro ろ wa わ wo を nn ん ga が gi ぎ gu ぐ ge げ go ご za ざ ji じ zu ず ze ぜ zo ぞ da だ de で do ど ba ば bi び bu ぶ be べ bo ぼ pa ぱ pi ぴ pu ぷ pe ぺ po ぽ a あ i い u う e え o お'.split(' ');
const kana = (text) => {
  let out = '';
  while (text) {
    let took = 0;
    for (let at = 0; at < KANA.length; at += 2) {
      if (text.startsWith(KANA[at])) { out += KANA[at + 1]; took = KANA[at].length; break; }
    }
    if (!took) {
      const n = /^n[^aiueoyn]/.test(text);
      out += n ? 'ん' : text[0];
      took = 1;
    }
    text = text.slice(took);
  }
  return out;
};
/** Letters typed while composing are drawn as kana. */
const show = (text) => text.replace(/[\uE000-\uE0FF]+/g, (run) => kana([...run].map((char) => String.fromCharCode(char.charCodeAt(0) - COMPOSED)).join('')));
const plain = (char) => (char >= '\uE000' && char <= '\uE0FF' ? String.fromCharCode(char.charCodeAt(0) - COMPOSED) : char);
const KEYS = {enter: '⏎', escape: '⎋', backspace: '⌫', left: '←', 'ctrl-c': '^C', 'ctrl-e': '^E', other: '?'};
const LABEL = {return: '⏎', escape: '⎋', delete: '⌫', arrow: '←', interrupt: '^C', control: '^E', paste: '⌘V', accent: '^'};
const WIRE = {return: 'enter', escape: 'escape', delete: 'backspace', arrow: 'left', interrupt: 'ctrl-c', control: 'ctrl-e'};

const SIDES = {old: 'legacy', new: 'fresh'};
let steps = [];
let sides;
let timer = 0;

const place = (spot) => {
  if (!spot) return null;
  return spot.field ? SURFACES[spot.field] : TERMINALS[spot.terminal];
};
const same = (a, b) => a && b && (a.field ? a.field === b.field && a.index === b.index : a.terminal === b.terminal);

const blank = (state) => ({state, typed: [], faults: new Set(), down: null, text: {A: '$ ', B: '$ ', popup: '? ', other: '$ '}, notes: []});

/** What a step types, and at which place, before it is done. */
const typing = (step, char, state) => {
  const [verb, object] = step.split(':');
  const letter = step === 'press:letter' || verb === 'soft-letter' || verb === 'dictate';
  if (letter) return {label: plain(char), char, spot: state.cursor};
  if (state.uikit.marked || state.marked) return null;
  const key = verb === 'press' ? object : {'soft-return': 'return', 'soft-delete': 'delete', 'band-escape': 'escape'}[verb];
  if (key === 'paste' && state.cursor?.terminal) return {label: '⌘V', paste: true, spot: state.cursor};
  if (WIRE[key] && state.cursor?.terminal) return {label: LABEL[key], key: WIRE[key], spot: state.cursor};
  return null;
};

const inFields = (state, char) => state.open.flatMap((open) => open.fields).join('').split(char).length - 1;
/** Follows one answer of the lab: what arrived, and what is missing. */
const follow = (side, step, answer, typed) => {
  const before = side.state;
  const repeat = step === 'repeat' && side.down;
  if (repeat && side.down.here) typed = {label: plain(side.down.char), char: side.down.char, spot: before.cursor};
  if (step === 'press:letter' && typed) side.down = {char: typed.char, spot: typed.spot, here: true};
  if (step === 'lift:letter') side.down = null;
  if (typed) side.typed.push({...typed, state: 'wait'});
  // The lab judges; the list only puts its verdict beside the right key.
  const faults = new Set(answer.log.flatMap(({events}) => events.map((event) => event.fault)));
  const extra = repeat || faults.has('misrouted') ? 'wrong' : faults.has('doubled') ? 'twice' : null;
  for (const {events} of answer.log) {
    for (const event of events) {
      if (event.arrived && event.kind !== 'release' && event.kind !== 'repeat') {
        const items = event.kind === 'text' ? [...event.text].map((char) => ({char})) : event.kind === 'paste' ? [{paste: true}] : [{key: event.text}];
        for (const item of items) {
          side.text[event.arrived] += item.char ?? (item.paste ? '［貼付］' : item.key === 'enter' ? '⏎\n$ ' : KEYS[item.key] ?? item.key);
          const match = side.typed.find((one) => one.state === 'wait' && (item.char ? one.char === item.char : item.paste ? one.paste : one.key === item.key || (one.char && item.key.endsWith(`-${plain(one.char)}`))));
          if (match) {
            match.state = same(match.spot, {terminal: event.arrived}) ? 'ok' : 'wrong';
            match.at = event.arrived;
          } else if (extra) side.typed.push({label: item.char ? plain(item.char) : KEYS[item.key] ?? '⌘V', state: extra, at: event.arrived});
        }
      }
      if (event.arrived && event.kind === 'repeat') side.text[event.arrived] += KEYS[event.text] ?? event.text;
      if (event.refused) side.notes.push(event.refused);
      if (event.fault) side.faults.add(event.fault);
    }
  }
  side.state = answer.state;
  const state = side.state;
  if (side.down && !same(side.down.spot, state.cursor)) side.down.here = false;
  if (repeat && !typed && inFields(state, side.down.char) > inFields(before, side.down.char)) side.typed.push({label: plain(side.down.char), state: 'wrong', at: state.cursor?.field});
  const holds = state.held + state.uikit.marked + state.marked;
  for (const one of side.typed) {
    if (one.state === 'field') {
      const open = state.open.find((open) => open.surface === one.spot.field);
      if (open && !open.fields[one.spot.index].includes(one.char)) one.state = 'gone';
      continue;
    }
    if (one.state !== 'wait') continue;
    if (one.char) {
      const landed = state.open.find((open) => open.fields.some((text) => text.includes(one.char)));
      if (landed) {
        const index = landed.fields.findIndex((text) => text.includes(one.char));
        const right = same(one.spot, {field: landed.surface, index});
        if (!state.marked.includes(one.char)) {
          one.state = right ? 'field' : 'wrong';
          one.at = landed.surface;
        }
        continue;
      }
      if (holds.includes(one.char)) continue;
    } else if (state.paste || state.asked || state.waiting) continue;
    const lost = faults.has('lost') || (!one.char && state.stuck.includes('lost'));
    one.state = !one.spot ? 'none' : lost && alive(one.spot, before, state) ? 'lost' : 'gone';
  }
};
/** Whether the place still exists after the step. */
const alive = (spot, before, state) => {
  if (spot.field) return state.open.some((open) => open.surface === spot.field);
  if (state.link !== 'up' || before.link !== 'up') return false;
  if (spot.terminal === 'popup') return state.popup;
  return (spot.terminal === 'other') === (state.shown === 'other');
};

const SAYS = {
  wait: () => '届く途中', ok: (one) => `${TERMINALS[one.at]}に届いた`, field: (one) => `${SURFACES[one.at]}に入った`,
  lost: () => '消えた', wrong: (one) => `${TERMINALS[one.at] ?? SURFACES[one.at]}へ誤配送`, twice: () => '二重に届いた',
  none: () => '行き先なし(カーソル非表示)', gone: (one) => (one.char && one.spot?.terminal ? '取り消したか、行き先が閉じた' : '行き先が閉じた'),
};
const BAD = ['lost', 'wrong', 'twice'];

const element = (name, className, text) => {
  const made = document.createElement(name);
  if (className) made.className = className;
  if (text !== undefined) made.textContent = text;
  return made;
};
const caret = () => element('span', 'caret');

const drawScreen = (id, side) => {
  const {state} = side;
  const screen = $(id);
  screen.replaceChildren();
  const tabs = element('div', 'tabs');
  for (const name of state.shown === 'other' ? ['other'] : ['A', 'B']) tabs.append(element('span', name === state.shown ? 'on' : '', TERMINALS[name]));
  const status = state.background ? '別のアプリを表示中' : state.link === 'down' ? '切断' : state.link === 'dialed' ? '接続中…' : state.asked ? '切り替え中…' : state.waiting ? '描画待ち' : '';
  tabs.append(element('i', '', status));
  const term = element('div', state.link === 'up' && !state.background ? 'term' : 'term veil', show(side.text[state.shown]).split('\n').slice(-7).join('\n'));
  const cursor = state.cursor;
  const typing = cursor?.terminal && cursor.terminal === state.shown && !cursor.switching;
  if (typing && state.marked) term.append(element('span', 'marked', show(state.marked)));
  if (typing) term.append(caret());
  screen.append(tabs, term);
  if (state.popup) {
    const pop = element('div', 'pop', show(side.text.popup));
    if (cursor?.terminal === 'popup') pop.append(element('span', 'marked', show(state.marked)), caret());
    screen.append(pop);
  }
  state.open.forEach((open, depth) => {
    const sheet = element('div', 'sheet');
    sheet.style.marginTop = `${depth * 26}px`;
    sheet.append(element('b', '', SURFACES[open.surface]));
    open.fields.forEach((text, index) => {
      const here = open.cursor === index && depth === state.open.length - 1;
      const box = element('button', here ? 'box on' : 'box');
      box.type = 'button';
      const marked = here ? state.marked : '';
      const settled = marked && text.endsWith(marked) ? text.slice(0, -marked.length) : text;
      if (!text && !here) box.append(element('span', 'none', FIELDS[open.surface][index]));
      box.append(show(settled));
      if (marked) box.append(element('span', 'marked', show(marked)));
      if (here) box.append(caret());
      box.onclick = () => act(`tap-field:${index}`);
      sheet.append(box);
    });
    if (!open.fields.length) sheet.append('文字の入力欄はありません。Escape で閉じます。');
    screen.append(sheet);
  });
};

const judge = (side) => {
  const bad = side.typed.filter((one) => BAD.includes(one.state));
  const count = (state) => bad.filter((one) => one.state === state).length;
  const parts = [];
  if (count('lost')) parts.push(`${count('lost')} 文字が消えた`);
  if (count('wrong')) parts.push(`${count('wrong')} 文字が別の場所へ`);
  if (count('twice')) parts.push(`${count('twice')} 文字が二重`);
  if (side.state.stuck.includes('dead')) parts.push('端末をタップするまで打てない');
  if (!parts.length && side.faults.size) parts.push('検査が違反を見つけた');
  return parts;
};

const draw = () => {
  for (const [name, side] of Object.entries(sides)) {
    drawScreen(`screen-${name}`, side);
    const parts = judge(side);
    const verdict = $(`verdict-${name}`);
    verdict.className = parts.length ? 'verdict bad' : 'verdict';
    verdict.textContent = parts.length ? parts.join('、') : !side.typed.length ? 'まだ何も打っていません'
      : side.typed.some((one) => one.state === 'gone') ? `取り消した文字と届け先が閉じた文字のほかは、全部カーソルのあった場所にあります${side.notes.length ? '。届かなかったことは画面で知らせます' : ''}`
      : '打ったものは全部、カーソルのあった場所にあります';
    const list = $(`keys-${name}`);
    list.replaceChildren();
    for (const one of side.typed.slice(-14)) {
      const item = element('li', BAD.includes(one.state) ? 'bad' : one.state === 'wait' ? 'wait' : ['none', 'gone'].includes(one.state) ? 'none' : '');
      item.append(element('b', '', one.label), SAYS[one.state](one));
      list.append(item);
    }
  }
  const {state} = sides.new;
  const free = !state.open.length;
  for (const button of document.querySelectorAll('[data-step]')) {
    const step = button.dataset.step;
    const [verb, object] = step.split(':');
    const up = state.link === 'up';
    const able = {
      open: free || object === 'settings', close: !free, 'switch-tab': up && free && !state.asked && !state.popup && state.shown !== 'other',
      answer: !!state.asked, 'answer-failed': !!state.asked, drop: up, redial: state.link === 'down', frame: state.waiting || state.link === 'dialed',
      resize: up && !state.waiting && !state.asked, popup: up && !state.popup && !state.asked && state.shown !== 'other', 'popup-gone': state.popup,
      'remote-focus': up && !state.asked && !state.popup && state.shown !== 'other', background: !state.background, foreground: state.background,
      'switch-host': up && free && !state.asked && !state.popup && !state.waiting, 'paste-ready': state.paste, 'tap-terminal': free,
      turn: true, 'told': true, acquire: true,
    }[verb];
    button.disabled = able === false;
    if (verb === 'switch-tab' || verb === 'remote-focus') button.dataset.step = `${verb}:${state.shown === 'A' ? 'B' : 'A'}`;
  }
  $('undo').disabled = !steps.length;
};

const NEXT = {'switch-tab': 'answer', resize: 'frame', redial: 'frame'};
const send = (step, char) => {
  const answer = call({step, char});
  if (answer.error) return;
  for (const [name, key] of Object.entries(SIDES)) {
    const side = sides[name];
    if (answer[key]) follow(side, step, answer[key], answer[key].log.length ? typing(step, char, side.state) : null);
  }
  steps.push(char ? [step, char] : [step]);
};
/** Does a step, draws it and lets the host answer a moment later. */
const act = (step, char) => {
  clearTimeout(timer);
  send(step, char);
  draw();
  const next = step === 'press:paste' && sides.new.state.paste ? 'paste-ready' : NEXT[step.split(':')[0]];
  if (next && !$('slow').checked) timer = setTimeout(() => act(next), 900);
};
const start = (mac) => {
  clearTimeout(timer);
  const answer = call({new: {hardware: !$('soft').checked, flows: true, mac: !!mac}});
  sides = Object.fromEntries(Object.entries(SIDES).filter(([, key]) => answer[key]).map(([name, key]) => [name, blank(answer[key].state)]));
  steps = [];
};

const letter = (char) => ($('kana').checked ? String.fromCharCode(COMPOSED + char.charCodeAt(0)) : char);
let held = [];
const lift = (key) => {
  if (!held.includes(key)) return;
  held = held.filter((one) => one !== key);
  act(`lift:${key}`);
};
const press = (key, char, keep) => {
  if ($('soft').checked) {
    const soft = {letter: 'soft-letter', return: 'soft-return', delete: 'soft-delete', escape: 'band-escape'}[key];
    if (soft) act(soft, char && letter(char));
    else act(`press:${key}`);
    return;
  }
  if (held.includes(key)) lift(key);
  held.push(key);
  act(`press:${key}`, char && letter(char));
  if ($('hold').checked) $('hold').checked = false;
  else if (!keep) lift(key);
};

const ROWS = ['qwertyuiop', 'asdfghjkl', 'zxcvbnm'];
for (const row of ROWS) {
  const line = element('div');
  for (const char of row) {
    const button = element('button', '', char);
    button.type = 'button';
    button.onclick = () => press('letter', char);
    line.append(button);
  }
  $('keyboard').append(line);
}
const wide = element('div');
for (const [key, name] of [['return', 'return'], ['delete', '⌫'], ['escape', 'esc'], ['arrow', '←'], ['interrupt', '^C'], ['paste', '⌘V'], ['open:find', '⌘F'], ['open:palette', '⇧⌘P']]) {
  const button = element('button', 'wide', name);
  button.type = 'button';
  button.onclick = () => press(key);
  wide.append(button);
}
$('keyboard').append(wide);

const buttons = (id, list) => {
  for (const [step, name] of list) {
    const button = element('button', '', name);
    button.type = 'button';
    button.dataset.step = step;
    button.onclick = () => act(button.dataset.step);
    $(id).append(button);
  }
};
buttons('surfaces', [...Object.entries(SURFACES).map(([name, label]) => [`open:${name}`, label]), ['close', '閉じる']]);
buttons('host', [['switch-tab:B', 'もう一方のタブへ'], ['switch-host', '別のホストへ'], ['popup', 'ポップアップが出る'], ['popup-gone', 'ポップアップが消える'], ['remote-focus:B', '他の端末機から切り替わる'], ['drop', '切断する'], ['redial', 'つなぎ直す'], ['background', '別のアプリへ'], ['foreground', 'yebisu に戻る'], ['tap-terminal', '端末をタップ']]);
buttons('time', [['answer', 'ホストが応答'], ['answer-failed', 'ホストが断る'], ['resize', 'サイズが変わる'], ['frame', '画面が届く'], ['paste-ready', '貼り付けの準備完了']]);

const HARD = {Enter: 'return', Escape: 'escape', Backspace: 'delete', ArrowLeft: 'arrow'};
const chord = (event) => {
  const mod = event.metaKey || event.ctrlKey;
  const key = event.key.toLowerCase();
  if (event.ctrlKey && key === 'c') return ['interrupt'];
  if (mod && key === 'f') return ['open:find'];
  if (mod && event.shiftKey && key === 'p') return ['open:palette'];
  if (mod && key === 'v') return ['paste'];
  if (mod && key === ',') return ['open:settings'];
  if (mod || event.altKey) return null;
  if (HARD[event.key]) return [HARD[event.key]];
  return /^[a-z0-9]$/.test(key) ? ['letter', key] : null;
};
$('grab').onkeydown = (event) => {
  const [key, char] = chord(event) ?? [];
  if (!key) return;
  event.preventDefault();
  if (event.repeat) act('repeat');
  else press(key, char, true);
};
$('grab').onkeyup = (event) => {
  const [key] = chord(event) ?? [];
  if (key) lift(key);
};
$('grab').onfocus = () => { $('grab').textContent = 'いま、このキーボードで打っています(Esc・⌃C・⌘F・⇧⌘P・⌘V も使えます)'; };
$('grab').onblur = () => {
  $('grab').textContent = 'ここを押すと、お使いのキーボードで打てます';
  for (const key of [...held]) lift(key);
};

$('kana').onchange = () => act('switch-source');
$('soft').onchange = () => { restart(); };
const restart = () => {
  held = [];
  start();
  if ($('kana').checked) send('switch-source');
  $('story').textContent = '';
  draw();
};
$('reset').onclick = () => { $('kana').checked = false; restart(); };
$('undo').onclick = () => {
  const again = steps.slice(0, -1);
  start();
  held = [];
  for (const [step, char] of again) send(step, char);
  draw();
};
$('copy').onclick = async () => {
  try {
    await navigator.clipboard.writeText(JSON.stringify(steps.map(([step, char]) => (char ? `${step}=${plain(char)}` : step))));
    $('copied').textContent = 'コピーしました';
  } catch { $('copied').textContent = 'コピーできませんでした'; }
};

/** Plays a prepared order step by step. */
const play = (preset) => {
  clearTimeout(timer);
  $('kana').checked = false;
  $('soft').checked = !!preset.soft;
  held = [];
  start(preset.mac);
  if (preset.exact) call({flows: false});
  $('story').textContent = preset.story;
  draw();
  const rest = [...preset.steps];
  const next = () => {
    const step = rest.shift();
    if (!step) return;
    const [name, char] = step.split('=');
    if (name === 'switch-source') $('kana').checked = !$('kana').checked;
    send(name, char && letter(char));
    draw();
    timer = setTimeout(next, window.FAST || 420);
  };
  timer = setTimeout(next, 500);
};
for (const preset of DATA.presets) {
  const button = element('button', '', preset.name);
  button.type = 'button';
  button.onclick = () => play(preset);
  $('presets').append(button);
}

// The rest of the page.
for (const ask of DATA.asks) {
  const item = element('li');
  item.append(element('b', '', ask.title), ask.text);
  if (ask.link) {
    const link = element('a', '', ask.link);
    link.href = ask.link;
    item.append(' ', link);
  }
  $('asks').append(item);
}
$('map-lead').textContent = DATA.map.lead;
$('map-note').textContent = DATA.map.note;
{
  const head = element('tr');
  head.append(element('th', 'name', '開いている画面'));
  for (const group of DATA.map.groups) head.append(element('th', '', group.label));
  $('grid').append(head);
  for (const row of DATA.map.rows) {
    const line = element('tr');
    line.append(element('th', 'name', SURFACES[row.surface]));
    for (const cell of row.cells) line.append(element('td', cell.faults ? 'hit' : cell.closed ? 'ok' : '', cell.states.toLocaleString('ja-JP')));
    $('grid').append(line);
  }
}
for (const [name, count] of DATA.map.kinds) {
  const item = element('li', '', `${name} `);
  item.append(element('b', '', count.toLocaleString('ja-JP')));
  $('kinds').append(item);
}
$('sealed-lead').textContent = DATA.sealed.lead;
$('sealed-note').textContent = DATA.sealed.note;
for (const row of DATA.sealed.rows) {
  const line = element('tr');
  line.append(element('th', 'name', row.name), element('td', '', row.all), element('td', row.old < row.all ? 'bad' : 'good', row.old), element('td', row.new < row.all ? 'bad' : 'good', row.new));
  $('sealed-table').tBodies[0].append(line);
}

$('fixes-lead').textContent = DATA.fixes.lead;
let filter = 'all';
const drawFixes = () => {
  const body = $('fix-table').tBodies[0];
  body.replaceChildren();
  for (const fix of DATA.fixes.list) {
    if (filter !== 'all' && fix.symptom !== filter) continue;
    const row = element('tr');
    const what = element('td', '', fix.title);
    const sha = element('code', '', ` ${fix.sha}`);
    what.append(sha);
    if (fix.scenario) {
      const button = element('button', 'replay', '再生');
      button.type = 'button';
      button.setAttribute('aria-label', `${fix.id} の順番を再生`);
      button.onclick = () => {
        play({story: `${fix.id}：${fix.title}`, steps: fix.scenario, soft: fix.soft, exact: fix.exact, mac: fix.mac});
        $('try').scrollIntoView();
      };
      what.append(' ', button);
    }
    row.append(element('td', '', fix.id), what, element('td', '', DATA.fixes.symptoms[fix.symptom]), element('td', fix.done ? 'good' : 'todo', fix.now));
    [...row.cells].forEach((cell, at) => { cell.dataset.l = ['番号', '直した内容', '症状', '新しいコアでは'][at]; });
    body.append(row);
  }
};
for (const [key, name] of [['all', 'すべて'], ...Object.entries(DATA.fixes.symptoms)]) {
  const count = key === 'all' ? DATA.fixes.list.length : DATA.fixes.list.filter((fix) => fix.symptom === key).length;
  const button = element('button', '', `${name} ${count}`);
  button.type = 'button';
  button.setAttribute('aria-pressed', key === filter);
  button.onclick = () => {
    filter = key;
    for (const other of $('fix-filter').children) other.setAttribute('aria-pressed', other === button);
    drawFixes();
  };
  $('fix-filter').append(button);
}
drawFixes();
for (const step of DATA.progress) $('progress').append(element('li', step.state, step.text));
$('stamp').textContent = DATA.stamp;
restart();
}
