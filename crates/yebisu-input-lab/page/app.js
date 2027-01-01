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
  return JSON.parse(LETTERS.take(reader.decode(answer)));
};
const {show, plain, label, isKorean} = LETTERS;

const FIELDS = {find: ['検索する文字'], palette: ['コマンド名'], search: ['絞り込み'], hosts: ['ホスト', '表示名'], forward: ['ポート番号'], 'new-space': [], rename: ['新しい名前'], settings: ['設定ファイルの場所']};
const TERMINALS = {A: '端末 A', B: '端末 B', popup: 'ポップアップ', other: '別ホストの端末'};
const KEYS = {enter: '⏎', escape: '⎋', backspace: '⌫', left: '←', tab: '⇥', 'ctrl-c': '^C', 'ctrl-e': '^E', other: '?'};
const WIRE = {return: 'enter', escape: 'escape', delete: 'backspace', arrow: 'left', tab: 'tab', interrupt: 'ctrl-c', control: 'ctrl-e'};
const SOURCES = {en: '英字', ja: '日本語', zh: '中国語(拼音)', zhuyin: '中国語(注音)', ko: '韓国語'};
/** The languages that compose with marked text. */
const MARKS = ['ja', 'zh', 'zhuyin'];
/** What the lab pastes into a field, and what a field holds when it opens
    (ghost.rs). All other characters have codes of their own. */
const PASTED = '9';
const HELD = [[PASTED, '［貼付］'], ['7', '既'], ['8', '存'], [',', '，']];
const readable = (text) => HELD.reduce((all, [char, drawn]) => all.replaceAll(char, drawn), text);
/** How long the page lets text take from its key, in ms. */
const DELAY = DATA.timing.delays;

const SIDES = {old: 'legacy', new: 'fresh'};
let steps = [];
let sides;
let source = 'en';
/** The input source at the first of `steps`. */
let base = 'en';
let word = 0;
let timing = 'ipad';
/** UIKit answers in the same step, as when the next key takes its time. */
let flows = false;
/** Fields open with text in them. */
let filled = false;
/** Keys that are down, the last one pressed at the end. */
let held = [];
let waits = new Set();
let resting = 0;

const same = (a, b) => a && b && (a.field ? a.field === b.field && a.index === b.index : a.terminal === b.terminal);
const count = (text, char) => text.split(char).length - 1;
/** `raw`: letters that the input source should have had and that arrived plain.
    `accents`: letters typed behind a dead key.
    `syllables`: how many letters a Backspace deletes with the last of them. */
const blank = (state) => ({state, raw: new Set(), accents: new Set(), syllables: new Map(), typed: [], faults: new Set(), down: null, text: {A: '$ ', B: '$ ', popup: '? ', other: '$ '}, notes: 0});

/** What a step types, and at which place. `entry` is the lab's note of it;
    `text` is what the terminals show. The port of 2c5fd08 does not paste into
    fields, so only a `strict` side answers for that. */
const typing = (step, char, entry, text, strict) => {
  const [verb, object] = step.split(':');
  const spot = entry.cursor;
  const digits = spot?.field === 'forward';
  if (step === 'press:letter' || verb === 'soft-letter') {
    return {label: label(char), char, spot, state: digits && !/[0-9]/.test(char) ? 'refused' : 'wait'};
  }
  // A space takes a candidate, or ends the accent, and then types nothing.
  if (step === 'press:space') return entry.composing || entry.accent_here ? null : {label: '␣', char: ' ', spot, state: digits ? 'refused' : 'wait'};
  if (step === 'press:comma') return {label: '，', char: ',', spot, state: digits ? 'refused' : 'wait'};
  if (step === 'press:accent') return {label: '^', char: '^', spot, state: digits ? 'refused' : 'wait'};
  if (step === 'press:paste' && spot?.field) return strict ? {label: '⌘V', char: PASTED, spot, state: 'wait'} : null;
  const key = verb === 'press' ? object : {'soft-return': 'return', 'soft-delete': 'delete', 'band-escape': 'escape'}[verb];
  // The input source takes these while it works on something.
  if (entry.composing || !spot?.terminal) return null;
  if (key === 'delete' && (entry.accent || entry.syllable || isKorean(text[spot.terminal].at(-1)))) return null;
  if (key === 'paste') return {label: '⌘V', paste: true, spot, state: 'wait'};
  return WIRE[key] ? {label: KEYS[WIRE[key]], key: WIRE[key], spot, state: 'wait'} : null;
};

/** One thing that a terminal got. */
const arrive = (side, event, faults) => {
  const at = event.arrived;
  const again = event.kind === 'repeat';
  // Behind an accent UIKit types Return as a character.
  const items = event.kind === 'text' ? [...event.text].map((char) => (char === '\r' ? {key: 'enter'} : {char})) : event.kind === 'paste' ? [{paste: true}] : [{key: event.text}];
  // The syllable that was just taken back comes again, with a letter more.
  if (event.kind === 'text' && side.back.length && event.text.startsWith(side.back.at(-1))) side.back[side.back.length - 1] = '';
  for (const item of items) {
    const before = side.text[at].at(-1);
    if (item.key === 'backspace' && isKorean(before)) {
      // UIKit takes back what it typed. That comes again in another syllable,
      // or a person deleted it.
      const size = side.syllables.get(before) ?? 1;
      const back = side.text[at].slice(-size);
      side.text[at] = side.text[at].slice(0, -size);
      for (const one of side.typed) if (one.char && back.includes(one.char)) one.state = 'wait';
      side.back.push(back);
      continue;
    }
    if (faults.has('raw') && event.text.length === 1) side.raw.add(item.char);
    side.text[at] += item.char ?? (item.paste ? '［貼付］' : item.key === 'enter' ? '⏎\n$ ' : KEYS[item.key] ?? item.key);
    const match = side.typed.find((one) => ['wait', 'lost'].includes(one.state)
      && (item.char ? one.char === item.char : item.paste ? one.paste : one.key === item.key || (one.char && item.key === one.char)));
    if (match) {
      match.state = same(match.spot, {terminal: at}) ? 'ok' : 'wrong';
      match.at = at;
      continue;
    }
    side.extra = true;
    if (faults.has('misrouted') || faults.has('doubled')) {
      const state = again || faults.has('misrouted') ? 'wrong' : 'twice';
      side.typed.push({label: item.paste ? '⌘V' : KEYS[item.key] ?? label(item.char ?? item.key), state, at});
    }
  }
};

/** Compares the letters in the open fields with the list. `faults` are those of
    the side so far. */
const fields = (side, faults) => {
  const {state} = side;
  for (const one of side.typed) one.shown = false;
  for (const open of state.open) {
    open.fields.forEach((text, index) => {
      const here = {field: open.surface, index};
      const left = new Map();
      for (const char of text) left.set(char, (left.get(char) ?? 0) + 1);
      const take = (char) => left.get(char) > 0 && left.set(char, left.get(char) - 1);
      for (const one of side.typed) {
        if (one.char && same(one.in, here) && !take(one.char) && one.state === 'field') one.state = 'gone';
      }
      for (const one of side.typed) {
        if (!one.char || one.in || !['wait', 'lost'].includes(one.state) || !take(one.char)) continue;
        const right = same(one.spot, here);
        one.shown = true;
        if (right && count(state.marked, one.char)) continue;
        one.state = right || !faults.size ? 'field' : 'wrong';
        one.in = here;
        one.at = open.surface;
      }
      if (!faults.has('misrouted') && !faults.has('doubled')) return;
      for (const [char, more] of left) {
        if (more) side.extra = true;
        for (let at = 0; at < more; at++) side.typed.push({label: label(char), char, state: 'wrong', in: here, at: open.surface});
      }
    });
  }
  for (const one of side.typed) {
    if (one.state === 'field' && !state.open.some((open) => open.surface === one.in.field)) one.state = 'gone';
  }
};

/** What is being typed at the cursor. */
const shown = (state) => state.marked || state.syllable || (state.accent ? '^' : '');
/** Whether the place still exists after the step. */
const alive = (spot, before, state) => {
  if (spot.field) return state.open.some((open) => open.surface === spot.field);
  if (state.link !== 'up' || before.link !== 'up') return false;
  if (spot.terminal === 'popup') return state.popup;
  return (spot.terminal === 'other') === (state.shown === 'other');
};

/** Follows one answer of the lab: what arrived, and what is missing. The lab
    judges; the list only puts its verdict beside the right key. */
const follow = (side, step, char, answer) => {
  const before = side.state;
  const [verb, object] = step.split(':');
  const entry = answer.log.find((one) => one.step === step);
  let one = entry ? typing(step, char, entry, side.text, side === sides.new) : null;
  if (verb === 'press' && entry) side.down = {key: object, one, first: one?.state, spot: entry.cursor, here: true};
  if (step === 'repeat' && entry && side.down?.here && side.down.one) one = {...side.down.one, state: side.down.first, in: undefined, at: undefined};
  if (step === `lift:${side.down?.key}`) side.down = null;
  if (step === 'press:letter' && entry?.accent) side.accents.add(char);
  if (one) side.typed.push(one);
  const events = answer.log.flatMap((entry) => entry.events);
  const faults = new Set(events.map((event) => event.fault).filter(Boolean));
  side.back = [];
  side.extra = false;
  for (const {events: arrived, word: made} of answer.log) {
    for (const event of arrived) if (event.arrived && event.kind !== 'release') arrive(side, event, faults);
    for (const syllable of made) if (syllable) side.syllables.set(syllable.at(-1), syllable.length);
  }
  for (const event of events) if (event.refused) side.notes++;
  side.state = answer.state;
  const {state} = side;
  if (side.down && !same(side.down.spot, state.cursor)) side.down.here = false;
  fields(side, new Set([...side.faults, ...faults]));
  for (const fault of faults) {
    // The record of the lab calls doubled what it does not expect: a syllable
    // that 2c5fd08 takes back and gives again, longer (src/legacy/README.md),
    // Return as a character, a key behind a Delete that emptied the
    // composition. The list knows what was pressed once and came once.
    if (fault === 'doubled' && !side.extra && !side.back.join('')) continue;
    // A field for digits says no to a letter, and that is right.
    if (fault === 'lost' && side.typed.some(({state: how}) => how === 'refused')) continue;
    side.faults.add(fault);
  }
  const holds = state.held + shown(state) + state.uikit.marked + state.uikit.holds;
  for (const one of side.typed) {
    if (one.state !== 'wait') continue;
    if (one.char ? holds.includes(one.char) : state.paste || state.asked || state.waiting || state.uikit.queued) continue;
    if (one.shown) continue;
    const lost = faults.has('lost') || (!one.char && state.stuck.includes('lost'));
    one.state = !one.spot ? 'none' : lost && alive(one.spot, before, state) ? 'lost' : 'gone';
  }
};

const named = (at) => (TERMINALS[at] ?? DATA.surfaces[at]).replace(/[A-Z]$/, '$& ');
const SAYS = {
  wait: (one, state) => (one.char && state.marked.includes(one.char) ? '変換中' : one.char && state.syllable.includes(one.char) ? '組み立て中' : one.char === '^' && state.accented ? '次のキーを待っている' : '届く途中'),
  ok: (one) => `${named(one.at)}に届いた`, field: (one) => `${named(one.at)}に入った`,
  lost: () => '消えた', wrong: (one) => `${named(one.at)}へ誤配送`, twice: () => '二重に届いた', refused: () => '数字だけの欄なので入らない',
  none: () => '行き先なし(カーソル非表示)', gone: (one) => (one.char && one.spot?.terminal ? '取り消したか、行き先が閉じた' : '取り消したか、欄が閉じた'),
};
const BAD = ['lost', 'wrong', 'twice'];

const element = (name, className, text) => {
  const made = document.createElement(name);
  if (className) made.className = className;
  if (text !== undefined) made.textContent = text;
  return made;
};
const caret = () => element('span', 'caret');
/** Writes `text`, and the `tail` that is still being typed underlined. */
const write = (into, side, text, tail = '') => {
  for (const {text: drawn, open} of show(text, tail, side)) into.append(open ? element('span', 'marked', drawn) : drawn);
};

const drawScreen = (id, side) => {
  const {state} = side;
  const screen = $(id);
  screen.replaceChildren();
  const tabs = element('div', 'tabs');
  for (const name of state.shown === 'other' ? ['other'] : ['A', 'B']) tabs.append(element('span', name === state.shown ? 'on' : '', TERMINALS[name]));
  const frozen = timing === 'stall' && state.uikit.queued;
  const status = state.background ? '別のアプリを表示中' : state.link === 'down' ? '切断' : state.link === 'dialed' ? '接続中…' : frozen ? 'アプリが停止中' : state.asked ? '切り替え中…' : state.waiting ? '描画待ち' : '';
  tabs.append(element('i', '', status));
  const term = element('div', state.link === 'up' && !state.background ? 'term' : 'term veil');
  const cursor = state.cursor;
  const here = (name) => cursor?.terminal === name && !cursor.switching;
  const tail = shown(state);
  const lines = side.text[state.shown].split('\n').slice(-7).join('\n');
  write(term, side, readable(lines), here(state.shown) ? tail : '');
  if (here(state.shown)) term.append(caret());
  screen.append(tabs, term);
  if (state.popup) {
    const pop = element('div', 'pop');
    write(pop, side, readable(side.text.popup), here('popup') ? tail : '');
    if (here('popup')) pop.append(caret());
    screen.append(pop);
  }
  state.open.forEach((open, depth) => {
    const sheet = element('div', 'sheet');
    sheet.style.marginTop = `${depth * 26}px`;
    sheet.append(element('b', '', DATA.surfaces[open.surface]));
    open.fields.forEach((text, index) => {
      const on = open.cursor === index && depth === state.open.length - 1;
      const box = element('button', on ? 'box on' : 'box');
      box.type = 'button';
      const marked = on && text.endsWith(state.marked) ? state.marked : '';
      if (!text && !on) box.append(element('span', 'none', FIELDS[open.surface][index]));
      const settled = text.slice(0, text.length - marked.length);
      write(box, side, open.surface === 'forward' ? settled : readable(settled), marked || (on && state.accent ? '^' : ''));
      if (on) box.append(caret());
      box.onclick = () => act(`tap-field:${index}`);
      sheet.append(box);
    });
    if (!open.fields.length) sheet.append('文字の入力欄はありません。Escape で閉じます。');
    screen.append(sheet);
  });
};

/** Something typed is neither at its place nor shown at the cursor. */
const pending = ({state, typed}) => typed.some((one) => one.state === 'wait' && !(one.char && shown(state).includes(one.char)));
const judge = (side) => {
  const many = (state) => side.typed.filter((one) => one.state === state).length;
  const parts = [];
  if (many('lost')) parts.push(`${many('lost')} つが消えた`);
  if (many('wrong')) parts.push(`${many('wrong')} つが別の場所へ`);
  if (many('twice')) parts.push(`${many('twice')} つが二重`);
  // The lab types into an open accent and takes that for a loss.
  if (side.state.stuck.includes('dead') && !side.state.accented) parts.push('端末をタップするまで打てない');
  if (!parts.length && side.faults.has('overtaken')) parts.push('打った順と違う順で届いた');
  if (!parts.length && side.faults.has('raw')) parts.push('変換されずに英字のまま届いた');
  if (!parts.length && side.faults.has('silent')) parts.push('届かなかったことを知らせていない');
  if (!parts.length && side.faults.size) parts.push('検査が違反を見つけた');
  return parts;
};

const draw = () => {
  for (const [name, side] of Object.entries(sides)) {
    drawScreen(`screen-${name}`, side);
    const parts = judge(side);
    const verdict = $(`verdict-${name}`);
    const waiting = !parts.length && pending(side);
    // Text that is only a moment late changes nothing here.
    if (!waiting || timing !== 'ipad' || !side.state.uikit.queued) {
      verdict.className = parts.length ? 'verdict bad' : 'verdict';
      verdict.textContent = parts.length ? parts.join('、') : !side.typed.length ? 'まだ何も打っていません' : waiting ? '届くのを待っています'
        : side.typed.some((one) => one.state === 'gone') ? `${side.notes ? '届かなかった分は画面で知らせ、' : '取り消した分と閉じた場所の分を除き、'}ほかは全部カーソルのあった場所です`
        : '打ったものは全部、カーソルのあった場所にあります';
    }
    const list = $(`keys-${name}`);
    list.replaceChildren();
    for (const one of side.typed.slice(-14)) {
      const item = element('li', BAD.includes(one.state) ? 'bad' : one.state === 'wait' ? 'wait' : ['none', 'gone', 'refused'].includes(one.state) ? 'none' : '');
      item.append(element('b', '', one.label), SAYS[one.state](one, side.state));
      list.append(item);
    }
  }
  const {state} = sides.new;
  const free = !state.open.length;
  const up = state.link === 'up';
  const idle = up && !state.asked && !state.popup;
  const able = {
    open: (object) => free || object === 'settings', close: () => !free, 'switch-tab': () => idle && free && state.shown !== 'other',
    answer: () => !!state.asked, 'answer-failed': () => !!state.asked, drop: () => up, redial: () => state.link === 'down', frame: () => state.waiting || state.link === 'dialed',
    resize: () => up && !state.waiting && !state.asked, popup: () => idle && state.shown !== 'other', 'popup-gone': () => state.popup,
    'remote-focus': () => idle && state.shown !== 'other', background: () => !state.background, foreground: () => state.background,
    'switch-host': () => idle && free && !state.waiting, 'paste-ready': () => state.paste, 'tap-terminal': () => free,
    rest: () => Object.values(sides).some((side) => side.state.uikit.queued),
  };
  for (const button of document.querySelectorAll('[data-step]')) {
    const [verb, object] = button.dataset.step.split(':');
    button.disabled = !able[verb](object);
    if (verb === 'switch-tab' || verb === 'remote-focus') button.dataset.step = `${verb}:${state.shown === 'A' ? 'B' : 'A'}`;
  }
  document.querySelector('[data-step=rest]').hidden = timing !== 'stall';
  $('undo').disabled = !steps.length;
  $('down').hidden = !held.length;
  $('down-name').textContent = held.length ? `押したまま：${held.map(({name}) => name).join('、')}` : '';
  for (const button of $('sources').children) {
    button.setAttribute('aria-pressed', button.value === source);
  }
  for (const button of $('timings').children) button.setAttribute('aria-pressed', button.value === timing);
  $('timing-note').textContent = DATA.timing.notes[timing];
  $('source-note').textContent = DATA.timing.sources[source] + (source === 'ko' && timing === 'mac' ? DATA.timing.sources.ko_mac
    : source === 'en' && !state.takes_accent && !state.accented ? DATA.timing.sources.en_one : '');
  for (const button of $('keyboard').querySelectorAll('[data-char]')) {
    const cap = LETTERS.cap(source, button.dataset.char);
    const shifted = /[A-Z]/.test(button.dataset.char);
    button.replaceChildren(shifted ? `⇧${button.dataset.char}` : button.dataset.char, ...(cap ? [element('small', '', cap)] : []));
    if (shifted) button.parentElement.hidden = source !== 'ko';
  }
  for (const button of $('keyboard').querySelectorAll('[data-hard]')) button.disabled = $('soft').checked || (button.dataset.hard === 'accent' && !state.takes_accent);
};

/** Steps after which the next letter starts another word. */
const ENDS = ['accept', 'soft-return', 'band-escape', 'switch-source', 'switch-korean', 'switch-tab', 'switch-host', 'remote-focus', 'popup', 'popup-gone', 'open', 'close', 'tap-field', 'drop', 'background', 'answer-failed'];
const send = (step, char, itself) => {
  const tongue = step === 'switch-source' && MARKS.includes(source) ? source : undefined;
  const answer = call({step, tongue, ...(char ? {char: LETTERS.give(char), itself} : {})});
  if (answer.error) return;
  const [verb, object] = step.split(':');
  // In Pinyin Return keeps the letters.
  if (['accept', 'press:space', 'press:comma'].includes(step) || (source === 'ja' && ['press:return', 'soft-return'].includes(step))) LETTERS.choose(word);
  for (const [name, key] of Object.entries(SIDES)) if (answer[key].log.length) follow(sides[name], step, char, answer[key]);
  if (ENDS.includes(verb) || (verb === 'press' && !['letter', 'delete'].includes(object)) || itself) word++;
  steps.push({step, char, itself, source, whole: verb !== 'lift' && step !== 'rest'});
};
const forget = () => {
  for (const wait of waits) clearTimeout(wait);
  waits.clear();
  clearTimeout(resting);
  resting = 0;
};
const NEXT = {'switch-tab': 'answer', resize: 'frame', redial: 'frame'};
/** Whether the host still has this to say. */
const due = {answer: (state) => state.asked, frame: (state) => state.waiting || state.link === 'dialed', 'paste-ready': (state) => state.paste};
/** Does a step, draws it and lets UIKit and the host answer a moment later. */
const act = (step, char, itself) => {
  send(step, char, itself);
  const next = step === 'press:paste' && sides.new.state.paste ? 'paste-ready' : NEXT[step.split(':')[0]];
  if (next && !$('slow').checked) {
    const wait = setTimeout(() => {
      waits.delete(wait);
      if (due[next](sides.new.state)) act(next);
    }, 900);
    waits.add(wait);
  }
  if (step === 'rest') {
    clearTimeout(resting);
    resting = 0;
  } else if (DELAY[timing] && !resting && !(timing === 'stall' && $('slow').checked)) resting = setTimeout(() => act('rest'), DELAY[timing]);
  draw();
};

/** The steps from the input source that is on to `to`. */
const switches = (to) => {
  const now = sides.new.state.uikit.source;
  if (to === 'ko') return ['switch-korean'];
  if (to === 'en') return now === 'plain' ? [] : ['switch-source'];
  return now === 'plain' ? ['switch-source'] : ['switch-source', 'switch-source'];
};
/** Starts over with the input source `from`. */
const start = (from) => {
  forget();
  held = [];
  word++;
  const answer = call({new: {hardware: !$('soft').checked, timing, flows, filled}});
  sides = Object.fromEntries(Object.entries(SIDES).map(([name, key]) => [name, blank(answer[key].state)]));
  source = base = from;
  for (const step of switches(from)) send(step);
  steps = [];
};
const choose = (to) => {
  if (to === source) return;
  const list = switches(to);
  source = to;
  list.forEach((step, at) => {
    act(step);
    steps.at(-1).whole = at === 0;
  });
  draw();
};
const tell = (story, from) => {
  $('story').textContent = story;
  if (from) from.after($('story'));
  else $('presets').prepend($('story'));
  for (const other of document.querySelectorAll('.presets button')) other.setAttribute('aria-pressed', other === from);
};
const restart = () => {
  tell('');
  flows = timing === 'mac';
  filled = false;
  start(source);
  draw();
};

/** The code for a letter, and whether the input source leaves it alone. */
const letter = (char) => {
  const itself = (source === 'ko' && !/[a-z]/i.test(char)) || (source !== 'en' && char === ' ');
  // A field for digits has to know them. The letters of Zhuyin have none.
  if (/[0-9]/.test(char) && sides.new.state.cursor?.field === 'forward') return [char, itself || source === 'zhuyin'];
  if (itself) word++;
  return [LETTERS.encode(itself ? 'en' : source, MARKS.includes(source) ? char.toLowerCase() : char, word), itself];
};
const NAMES = {space: 'space', return: 'return', escape: 'esc', delete: '⌫', arrow: '←', tab: 'tab', accent: '^', interrupt: '^C', paste: '⌘V', 'open:find': '⌘F', 'open:palette': '⇧⌘P', 'open:settings': '⌘,'};
const lift = (key) => {
  if (!held.some((one) => one.key === key)) return;
  held = held.filter((one) => one.key !== key);
  act(`lift:${key}`);
};
const composing = () => Object.values(sides).some(({state}) => state.uikit.source === 'composing' && (state.uikit.marked || state.uikit.holds));
const press = (key, char, keep) => {
  if ($('soft').checked) {
    // A space asks for candidates, and in Pinyin takes the first.
    if (char === ' ' && composing()) {
      act(source === 'zh' ? 'accept' : 'remark');
      return;
    }
    const soft = {letter: 'soft-letter', return: 'soft-return', delete: 'soft-delete', escape: 'band-escape'}[key];
    if (soft) act(soft, ...(char ? letter(char) : []));
    return;
  }
  if (char === ' ') key = 'space';
  if (char === ',' && source === 'zh') key = 'comma';
  lift(key);
  held.push({key, char, name: NAMES[key] ?? char});
  act(`press:${key}`, ...(key === 'letter' ? letter(char) : []));
  if ($('hold').checked) {
    $('hold').checked = false;
    draw();
  } else if (!keep) lift(key);
};

const ROWS = ['1234567890-', 'qwertyuiop', 'asdfghjkl;', 'zxcvbnm,./', 'QWERTOP'];
const row = (list) => {
  const line = element('div');
  line.append(...list);
  $('keyboard').append(line);
};
const button = (text, click, className) => {
  const made = element('button', className, text);
  made.type = 'button';
  made.onclick = click;
  return made;
};
for (const chars of ROWS) {
  row([...chars].map((char) => {
    const made = button(char, () => press('letter', char));
    made.dataset.char = char;
    return made;
  }));
}
const wide = ([key, name, char]) => {
  const made = button(name, () => press(key, char), 'wide');
  if (!char && !['return', 'delete', 'escape'].includes(key)) made.dataset.hard = key;
  return made;
};
row([['letter', 'space', ' '], ['return', 'return'], ['delete', '⌫'], ['escape', 'esc']].map(wide));
row([['tab', 'tab'], ['accent', 'アクセント ^'], ['arrow', '←'], ['interrupt', '^C']].map(wide));
row([['paste', '⌘V'], ['open:find', '⌘F'], ['open:palette', '⇧⌘P']].map(wide));

const buttons = (id, list) => {
  for (const [step, name] of list) {
    const made = button(name, () => act(made.dataset.step));
    made.dataset.step = step;
    $(id).append(made);
  }
};
buttons('surfaces', [...Object.entries(DATA.surfaces).map(([name, text]) => [`open:${name}`, text]), ['close', '閉じる']]);
buttons('host', [['switch-tab:B', 'もう一方のタブへ'], ['switch-host', '別のホストへ'], ['popup', 'ポップアップが出る'], ['popup-gone', 'ポップアップが消える'], ['remote-focus:B', '他の端末機から切り替わる'], ['drop', '切断する'], ['redial', 'つなぎ直す'], ['background', '別のアプリへ'], ['foreground', 'yebisu に戻る'], ['tap-terminal', '端末をタップ']]);
buttons('time', [['answer', 'ホストが応答'], ['answer-failed', 'ホストが断る'], ['resize', 'サイズが変わる'], ['frame', '画面が届く'], ['paste-ready', '貼り付けの準備完了'], ['rest', 'アプリが動き出す']]);
for (const [value, name] of Object.entries(SOURCES)) {
  const made = button(name, () => choose(value));
  made.value = value;
  $('sources').append(made);
}
for (const [value, name] of Object.entries(DATA.timing.names)) {
  const made = button(name, () => {
    timing = value;
    restart();
  });
  made.value = value;
  $('timings').append(made);
}
$('again').onclick = () => act('repeat');
$('up').onclick = () => { for (const {key} of [...held]) lift(key); };

const HARD = {Enter: 'return', Escape: 'escape', Backspace: 'delete', ArrowLeft: 'arrow'};
/** The key of an event: what it types, or its place on the keyboard when the
    visitor's own input source is on. */
const typed = (event) => {
  if (/^[ -~]$/.test(event.key)) return event.key;
  const [, letter, digit] = /^(?:Key([A-Z])|Digit([0-9]))$/.exec(event.code) ?? [];
  if (event.code === 'Space') return ' ';
  return letter ? (event.shiftKey ? letter : letter.toLowerCase()) : digit;
};
const chord = (event) => {
  const mod = event.metaKey || event.ctrlKey;
  const char = typed(event);
  const key = char?.toLowerCase();
  if (event.ctrlKey && key === 'c') return ['interrupt'];
  if (mod && key === 'f') return ['open:find'];
  if (mod && event.shiftKey && key === 'p') return ['open:palette'];
  if (mod && key === 'v') return ['paste'];
  if (mod && event.key === ',') return ['open:settings'];
  if (mod || event.altKey) return null;
  if (HARD[event.key]) return [HARD[event.key]];
  if (event.key === 'Dead') return source === 'en' ? ['accent'] : null;
  return char ? ['letter', char] : null;
};
const grab = $('grab');
let grabbed = false;
grab.onkeydown = (event) => {
  const [key, char] = chord(event) ?? [];
  if (!key) return;
  event.preventDefault();
  if (event.repeat) act('repeat');
  else press(key, char, true);
};
grab.onkeyup = (event) => {
  // The release of a key under ⌘ does not reach a page on Apple's systems.
  if (['Meta', 'Control'].includes(event.key)) {
    for (const {key} of [...held]) if (/^open:|^paste$|^interrupt$/.test(key)) lift(key);
    return;
  }
  const char = typed(event)?.toLowerCase();
  const down = held.find((one) => (one.char ? one.char.toLowerCase() === char : one.key === HARD[event.key] || one.key === chord(event)?.[0]));
  if (down) lift(down.key);
};
// Safari gives a button no focus when it is tapped.
grab.onclick = () => grab.focus();
grab.onfocus = () => {
  grabbed = true;
  grab.textContent = 'いま、このキーボードで打っています(Esc・⌃C・⌘F・⇧⌘P・⌘V も使えます)';
};
grab.onblur = () => {
  grab.textContent = 'ここを押すと、お使いのキーボードで打てます';
  for (const {key} of [...held]) lift(key);
};
// A tap on another control of the bench does not end typing.
document.addEventListener('pointerdown', (event) => { if (!$('try').contains(event.target)) grabbed = false; });
document.addEventListener('keydown', (event) => { if (event.key === 'Tab') grabbed = false; });
$('try').addEventListener('click', (event) => { if (grabbed && event.detail) grab.focus({preventScroll: true}); });

$('soft').onchange = restart;
$('slow').onchange = draw;
$('reset').onclick = () => {
  source = 'en';
  timing = 'ipad';
  restart();
};
$('undo').onclick = () => {
  const again = [...steps];
  while (again.length && !again.pop().whole);
  start(base);
  for (const {step, char, itself, source: then} of again) {
    source = then;
    send(step, char, itself);
  }
  draw();
};
$('copy').onclick = async () => {
  try {
    await navigator.clipboard.writeText(JSON.stringify(steps.map(({step, char}) => (char ? `${step}=${plain(char)}` : step))));
    $('copied').textContent = 'コピーしました';
  } catch { $('copied').textContent = 'コピーできませんでした'; }
};

/** Plays a prepared order step by step. Its story stands behind `from`, the
    button that started it. */
const play = (preset, from) => {
  tell(preset.story, from);
  $('soft').checked = !!preset.soft;
  timing = preset.timing ?? (preset.mac ? 'mac' : 'ipad');
  // What is not the usual has to be in sight.
  if (timing !== 'ipad') $('fine').open = true;
  flows = !preset.exact;
  filled = !!preset.filled;
  start('en');
  draw();
  const rest = [...preset.steps, ...(preset.exact ? ['rest'] : [])];
  const next = () => {
    const text = rest.shift();
    if (!text) return;
    const [step, char] = text.split('=');
    if (step === 'switch-source') source = source === 'en' ? preset.tongue ?? 'ja' : 'en';
    if (step === 'switch-korean') source = 'ko';
    send(step, ...(char ? letter(char) : []));
    draw();
    resting = setTimeout(next, window.FAST || 420);
  };
  resting = setTimeout(next, window.FAST || 500);
};
for (const preset of DATA.presets) {
  const made = button(preset.name, () => play(preset, made));
  $(preset.first ? 'presets' : 'presets-more').append(made);
}
restart();
window.replay = (preset) => {
  play(preset);
  $('try').scrollIntoView();
};
}
