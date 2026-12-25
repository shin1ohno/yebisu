// What a terminal showed, according to xterm.js: an emulator that shares no
// code with the recorder's. Reads a recording made by record.py and the
// questions on stdin, and answers one JSON line per question.
//
//   node oracle.mjs <node_modules> <recording>  < {"moments": [ms], "records": [n], "rows": ms}
//
// `moments` ask for the screen a person saw at that time, `records` for the
// screen after the nth record. A row is [text, continues the row above it].
// `rows` asks for every distinct row that was shown for that long in all.
import fs from 'node:fs';
import {createRequire} from 'node:module';

const [, , modules, path] = process.argv;
const require = createRequire(`${modules}/`);
const {Terminal} = require('@xterm/headless');
const {Unicode11Addon} = require('@xterm/addon-unicode11');

/** A real terminal shows an update that the program never ends after this. */
const SYNC_TIMEOUT_MS = 150;

function* records(file) {
  if (file.toString('latin1', 0, 6) !== 'YCAP1\n') throw new Error('not a recording');
  for (let at = 6, seq = 0; at + 9 <= file.length; seq++) {
    const length = file.readUInt32LE(at + 5);
    yield {seq, ms: file.readUInt32LE(at), kind: String.fromCharCode(file[at + 4]), bytes: file.subarray(at + 9, at + 9 + length)};
    at += 9 + length;
  }
}

const term = new Terminal({cols: 80, rows: 24, scrollback: 2000, allowProposedApi: true});
term.loadAddon(new Unicode11Addon());
term.unicode.activeVersion = '11';

function screen() {
  const buffer = term.buffer.active;
  const rows = [];
  for (let y = 0; y < term.rows; y++) {
    const line = buffer.getLine(buffer.baseY + y);
    rows.push(line ? [line.translateToString(true), line.isWrapped] : ['', false]);
  }
  return {cols: term.cols, alt: buffer.type === 'alternate', rows};
}

const asked = JSON.parse(fs.readFileSync(0, 'utf8'));
const moments = [...asked.moments].sort((a, b) => a - b);
const wanted = [...asked.records].sort((a, b) => a - b);
const say = answer => process.stdout.write(JSON.stringify(answer) + '\n');

// The screen before an update that is still being drawn, and since when.
let held = null, since = 0;
const shown = now => (held && now - since < SYNC_TIMEOUT_MS ? held : screen());
const shownFor = new Map();
let before = null, stood = 0;
function count(until) {
  if (!asked.rows || !before) return;
  for (const row of new Set(before.rows.map(([text]) => text))) shownFor.set(row, (shownFor.get(row) ?? 0) + until - stood);
}
for (const {seq, ms, kind, bytes} of records(fs.readFileSync(path))) {
  while (moments.length && moments[0] < ms) say({moment: moments[0], ...shown(moments.shift())});
  if (asked.rows && ms > stood) { count(ms); before = null; }
  if (kind === 'r') term.resize(bytes.readUInt16LE(0), bytes.readUInt16LE(2));
  if (kind === 'o') {
    const before = held ?? screen();
    term._core.writeSync(bytes);
    const pending = term.modes.synchronizedOutputMode;
    if (pending && !held) since = ms;
    held = pending ? before : null;
  }
  while (wanted.length && wanted[0] === seq) say({record: wanted.shift(), ...shown(ms)});
  if (asked.rows) { before = shown(ms); stood = ms; }
}
if (asked.rows) say({rows: [...shownFor].filter(([, time]) => time >= asked.rows).map(([text]) => text)});
while (moments.length) say({moment: moments[0], ...shown(moments.shift())});
