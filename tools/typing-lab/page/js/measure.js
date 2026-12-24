// Judges what stood on each side's screen, by the rules of docs/typing-lab.md:
// a key's truth is the server's own screen after that key and before the next.

import { SPACER, textOf } from "./screen.js";

/** A recording does not say when a program is done with a key: not sooner. */
const REDRAW_MS = 50;
/** A key without a visible effect is given this long to show one. */
const LATE_MS = 300;
/** The last key before a pause is judged after this. */
const PAUSE_MS = 600;
/** The live server tells; this is for the case that it does not. */
const LOST_MS = 3000;
const KEEP_MS = 12_000;
const MAX_FRAMES = 900;
/** Keys whose screens are kept; the ones before them have been judged. */
const KEEP_KEYS = 200;

const FORGOTTEN = Object.freeze({});

/** The keys, and the server's screen after each of them. */
export class Truths {
  constructor() {
    /** Whether the server says when the programs are done with a key. */
    this.told = true;
    this.clear();
  }

  clear() {
    this.arrived = [];
    this.screen = null;
    this.settled = 0;
    this.tty = { echo: true, canon: true, program: "" };
  }

  /** The program is about to read `key`. */
  arrive(key, now) {
    this.close(now, true);
    key.arrived = now;
    key.before = this.screen;
    key.screens = [this.screen];
    key.secret = this.tty.canon && !this.tty.echo;
    key.typed = key.input ?? typesIntoLine(key.event, this.tty.program, this.screen);
    this.arrived.push(key);
  }

  /** The server's screen changed. */
  output(screen) {
    this.screen = screen;
    this.arrived.at(-1)?.screens.push(screen);
  }

  /** Gives the newest key its truth when the program seems done with it. */
  close(now, another) {
    const key = this.arrived.at(-1);
    if (!key || key.truth) return;
    const gap = now - key.arrived;
    const done = this.told
      ? gap >= LOST_MS
      : another
        ? gap >= LATE_MS || (gap >= REDRAW_MS && this.#evident(key))
        : gap >= PAUSE_MS;
    if (done) this.#settle(key);
  }

  /** Whether the screen shows that the program has handled `key`. */
  #evident(key) {
    if (!key.typed || key.secret) return true;
    const { before } = this.arrived[this.settled];
    if (before?.sameLine(this.screen)) return false;
    const typed = key.event.TextCommit?.at(-1) ?? key.event.Key?.code.Char;
    const { caret } = this.screen;
    if (!typed || !caret || typed === " ") return true;
    const wide = caret.x > 0 && this.screen.look(caret.x - 1, caret.y) & SPACER ? 2 : 1;
    return caret.x === 0 || textOf(this.screen.symbol(caret.x - wide, caret.y)) === typed;
  }

  /** The server says that the programs are done with the first `count` keys. */
  finish(count) {
    const key = this.arrived.at(-1);
    if (key && !key.truth && this.arrived.length === count) this.#settle(key);
  }

  #settle(key) {
    key.truth = this.screen;
    key.changed = !key.before?.sameLine(this.screen);
    // Keys before it that came too fast to be told apart share its truth.
    for (let at = this.arrived.length - 2; at >= 0 && !this.arrived[at].truth; at--) {
      this.arrived[at].truth = this.screen;
      this.arrived[at].grouped = true;
    }
    this.settled = this.arrived.length;
    for (let at = this.settled - KEEP_KEYS; at >= 0 && this.arrived[at].before; at--) {
      Object.assign(this.arrived[at], { before: null, screens: [], truth: FORGOTTEN });
    }
  }

  /** When `close` may have something to do. */
  next() {
    const key = this.arrived.at(-1);
    if (!key || key.truth) return Infinity;
    return key.arrived + (this.told ? LOST_MS : PAUSE_MS);
  }
}

/** Whether a key is typed into an input line: only those are timed. */
function typesIntoLine(event, program, screen) {
  const code = event.Key?.code;
  if (code === "Enter" || code === "Esc") return false;
  if (/^(less|more|man)$/.test(program)) return false;
  if (/^(vi|vim|nvim|view)$/.test(program) && screen) {
    const last = screen.rowText(screen.rows - 1);
    return /-- .*(INSERT|REPLACE|挿入|置換)/.test(last) || screen.caret?.y === screen.rows - 1;
  }
  return true;
}

/** What one side showed, and how that compares. */
export class Record {
  constructor() {
    this.clear();
  }

  clear() {
    this.frames = [];
    this.judged = 0;
    this.waiting = [];
    this.times = [];
    this.ready = [];
    this.last = null;
    this.keys = 0;
    this.wrong = 0;
    this.leaked = 0;
    /** The wrong guesses themselves, for looking into them. */
    this.misses = [];
  }

  /**
   * `shown` stood on the screen from `at`; the last change in it was known at
   * `ready`; `pressed` keys had been typed, and the server's part contained
   * the first `contained` of them.
   */
  add(frame) {
    this.frames.push(frame);
    const drop = this.frames.findIndex((old) => old.at > frame.at - KEEP_MS);
    if (drop > 0 || this.frames.length > MAX_FRAMES) {
      this.frames.splice(0, Math.max(drop, this.frames.length - MAX_FRAMES));
    }
  }

  /** Judges every key whose truth is known; true when a number changed. */
  judge(truths, guesses) {
    let changed = false;
    for (; this.judged < truths.settled; this.judged++) {
      const key = truths.arrived[this.judged];
      if (guesses) changed = this.#guesses(key, truths) || changed;
      if (key.typed && key.changed && !key.grouped && !key.secret) this.waiting.push(key);
    }
    this.waiting = this.waiting.filter((key) => key.truth !== FORGOTTEN);
    for (let at = this.waiting.length - 1; at >= 0; at--) {
      const key = this.waiting[at];
      const frame = this.frames.find((frame) => this.#shows(frame, key, guesses));
      if (!frame) continue;
      // A frame with a later key's result shows the earlier ones too.
      for (const done of this.waiting.splice(0, at + 1)) this.#time(done, frame);
      changed = true;
      break;
    }
    return changed;
  }

  #shows({ at, shown, contained }, key, guesses) {
    if (at < key.pressed) return false;
    const plain = !shown.overlay.length;
    if (plain && contained > key.number) return true;
    if (!guesses && contained < key.number) return false;
    if (!shown.sameLine(key.truth)) return false;
    return plain || shown.wrongAt(key.truth, key.truth.caret.y - shown.caret.y) === 0;
  }

  #time(key, frame) {
    const time = Math.max(0, frame.at - key.pressed);
    this.times.push(time);
    this.ready.push(Math.max(0, Math.min(frame.ready, frame.at) - key.pressed));
    this.last = { time, number: key.number };
    this.keys++;
  }

  /**
   * Whether a guess that stood while `key` was the newest one was wrong: it
   * may show the confirmed screen, or any the server made of the keys since.
   */
  #guesses(key, truths) {
    let wrong = false;
    let leaked = false;
    for (const { pressed, contained, shown } of this.frames) {
      if (pressed !== key.number || !shown.overlay.length) continue;
      if (key.secret && shown.unconfirmed() > 0) leaked = true;
      const since = truths.arrived.slice(Math.max(0, contained - 1), key.number);
      const screens = since.flatMap((one) => one.screens);
      if (shown.isIn(screens)) continue;
      // The server never showed what one key of a fast group did alone, so
      // such a guess can be neither confirmed nor refuted.
      if (key.grouped) continue;
      wrong = true;
      this.misses.push({ key, shown, contained, screens });
    }
    this.wrong += wrong;
    this.leaked += leaked;
    return wrong || leaked;
  }

  /** The share `q` of the times is at or below this. */
  static quantile(times, q) {
    if (!times.length) return null;
    const sorted = [...times].sort((a, b) => a - b);
    return sorted[Math.min(sorted.length - 1, Math.ceil(q * sorted.length) - 1)];
  }

  numbers() {
    return {
      last: this.last?.time ?? null,
      p50: Record.quantile(this.times, 0.5),
      p95: Record.quantile(this.times, 0.95),
      ready95: Record.quantile(this.ready, 0.95),
      keys: this.keys,
      wrong: this.wrong,
      leaked: this.leaked,
    };
  }
}
