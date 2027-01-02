// A stand-in for yebisu on an iPad: two practice hosts, one text input. It
// turns the visitor's keys and conversions into the events the real app records
// and can misbehave on purpose, so that the judge can be seen to notice.
import { Shell } from "./shell.js";

export const FAULTS = {
  none: "なし（正しく動く）",
  double: "確定した文字が2回届く",
  drop: "3文字目が抜ける",
  caret: "候補の位置がカーソルのまま動かない",
  leak: "消えたはずの変換が別のペインへ届く",
  repeat: "キーを離しても繰り返しが止まらない",
  lose: "回転すると変換が消える",
};
const utf16 = text => text.length;
const CELL = 8.4;
const LINE = 20;
const MODIFIERS = new Set(["Shift", "Control", "Alt", "Meta", "CapsLock", "Dead", "Process", "Unidentified"]);
const NAMES = {
  Enter: "enter", Backspace: "backspace", Escape: "escape", Tab: "tab", " ": "space",
  ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down", Delete: "delete",
};

export class Ipad {
  // `record(event)` takes every event; `draw()` runs after each change.
  constructor(record, draw) {
    this.record = record;
    this.draw = draw;
    this.fault = "none";
    // While a demonstration runs: the candidates to draw. Null for a visitor.
    this.demo = null;
    this.reset();
  }
  reset() {
    this.sent = 0;
    this.hosts = {};
    for (const name of ["h1", "h1b", "h2", "h2b"]) {
      this.hosts[name] = { panes: { p1: new Shell(), p2: new Shell() }, focus: "p1", split: false, popup: null, report: false, up: true };
    }
    this.host = "h1";
    this.mark = null;
    this.fence = false;
    this.held = new Set();
    this.turned = true; // landscape; the stage with conversions begins upright
    this.indent = 0;
    this.lost = null;
    this.generation = 1;
  }
  get now() {
    return this.hosts[this.host];
  }
  get pane() {
    return this.now.popup ? "popup" : this.now.focus;
  }
  shell(pane = this.pane) {
    return pane === "popup" ? this.now.popup : this.now.panes[pane];
  }
  // The state a session starts from, as the app's recorder writes it.
  snapshot() {
    this.record({ k: "launch", pid: 1 });
    this.geometry();
    this.record({ k: "focus", field: "terminal", takes_text: true });
    this.record({ k: "keyboard", placement: "hidden", frame: { x: 0, y: 0, w: 0, h: 0 }, hardware: true });
    this.record({ k: "link", host: this.host, state: "connected", generation: this.generation });
  }
  get columns() {
    return this.turned ? 128 : 87;
  }
  // Portrait first, as the session asks for it; `turned` is landscape.
  get area() {
    return { x: 300, y: 72, w: this.columns * CELL, h: (this.turned ? 44 : 60) * LINE };
  }
  geometry() {
    const [width, height] = this.turned ? [1376, 1032] : [1032, 1376];
    this.record({ k: "geometry", width, height, columns: this.columns, rows: this.area.h / LINE, terminal: this.area });
  }
  upright() {
    if (this.turned) this.rotate();
  }
  rotate() {
    this.turned = !this.turned;
    if (this.fault === "lose" && this.mark) this.discard("rotated");
    this.geometry();
    if (this.mark) this.candidate();
    this.draw();
  }
  // ---- what arrives at the host
  received(what, pane = this.pane) {
    this.record({ k: "received", at: { host: this.host, pane }, what });
  }
  send(text, pane = this.pane) {
    if (!this.now.up) return;
    const out = [...text].filter(() => ++this.sent !== 3 || this.fault !== "drop").join("");
    for (let n = this.fault === "double" && [...text].length > 1 ? 2 : 1; n > 0; n--) {
      if (out) {
        this.received({ text: out }, pane);
        this.shell(pane).text(out);
      }
    }
  }
  sendKey(chord, phase, pane = this.pane) {
    if (!this.now.up || (phase === "up" && !this.now.report)) return;
    this.received({ key: { chord, phase } }, pane);
    this.shell(pane).key(chord, phase);
  }
  // ---- conversion
  setMark(text, selected) {
    if (this.fence) {
      this.record({ k: "mark", field: "terminal", text, selected, accepted: false });
      return;
    }
    const open = Boolean(this.mark);
    this.mark = text ? { text, selected } : null;
    this.record({ k: "mark", field: "terminal", text, selected, accepted: true });
    if (text) this.candidate();
    else if (open) this.record({ k: "discard", field: "terminal", why: "escape" });
    this.draw();
  }
  confirm(text) {
    const fenced = this.fence;
    this.mark = null;
    this.record({ k: "commit", field: "terminal", text, composing: true, accepted: !fenced });
    if (!fenced) this.send(text);
    else if (this.fault === "leak") this.send(text);
    this.draw();
  }
  // Where the clause was drawn, and where UIKit is told it is.
  candidate() {
    if (!this.mark) return;
    const [start, end] = this.mark.selected ?? [0, utf16(this.mark.text)];
    const wide = text => [...text].reduce((sum, c) => sum + (c.codePointAt(0) > 0x2e7f ? 2 : 1), 0);
    const area = this.area;
    const first = 2 + this.indent;
    // The place of a column that may have wrapped to the next line.
    const place = column => ({ x: area.x + (column % this.columns) * CELL, y: area.y + (12 + Math.floor(column / this.columns)) * LINE });
    const at = first + wide(this.mark.text.slice(0, start));
    const room = this.columns - (at % this.columns);
    const painted = { ...place(at), w: Math.max(1, Math.min(room, wide(this.mark.text.slice(start, end)))) * CELL, h: LINE };
    const offered = this.fault === "caret" ? { ...painted, ...place(first) } : painted;
    this.record({ k: "candidate", range: [start, end], offered, painted, area });
  }
  discard(why) {
    if (!this.mark) return;
    this.lost = this.mark.text;
    this.mark = null;
    this.fence = true;
    this.record({ k: "discard", field: "terminal", why });
  }
  // ---- keys
  // A press the input method keeps; only its release is told to the app.
  hold(key) {
    if (!MODIFIERS.has(key)) this.held.add(NAMES[key] ?? key.toLowerCase());
  }
  // Text without a key: the emoji list, dictation.
  insert(text) {
    if (this.fence) return;
    this.record({ k: "commit", field: "terminal", text, composing: false, accepted: true });
    this.send(text);
    this.draw();
  }
  key(key, { ctrl = false, repeat = false, up = false, released = false, origin = "hardware" } = {}) {
    if (MODIFIERS.has(key)) return false;
    const name = NAMES[key] ?? key.toLowerCase();
    const chord = ctrl ? `ctrl-${name}` : name;
    const phase = up ? "up" : repeat ? "repeat" : "down";
    const printable = [...key].length === 1 && !ctrl;
    // Where the two signs lie on a US keyboard, as UIKit would say it.
    const usage = { "(": 0x26, ")": 0x27 }[key];
    const press = usage && phase === "down" ? { usage, characters: key } : {};
    const say = outcome => this.record({ k: "key", phase, chord, origin, outcome, ...press });
    if (up) {
      if (!this.held.delete(name)) return false;
      // The host is told about the key it saw pressed, whatever is still held.
      const held = this.chords?.get(name);
      this.chords?.delete(name);
      this.record({ k: "key", phase, chord: released ? name : (held ?? chord), origin, outcome: held ? "terminal" : "input_method" });
      if (held && (!printable || held !== name || this.now.report)) this.sendKey(held, "up");
      if (this.fault === "repeat" && this.repeated === held) {
        this.record({ k: "key", phase: "repeat", chord: held, origin, outcome: "terminal" });
        this.sendKey(held, "repeat");
      }
      this.draw();
      return true;
    }
    this.held.add(name);
    // While text is being converted UIKit keeps the press for the input method.
    if (this.mark) return false;
    (this.chords ??= new Map()).set(name, chord);
    if (repeat) this.repeated = chord;
    if (this.fence) {
      say({ dropped: "fenced" });
      return true;
    }
    if (printable && !this.now.report) {
      say("input_method");
      this.record({ k: "commit", field: "terminal", text: key, composing: false, accepted: true });
      this.send(key);
    } else {
      say("terminal");
      this.sendKey(chord, phase);
    }
    this.draw();
    return true;
  }
  tap() {
    this.record({ k: "touch", phase: "began", pointer: "finger", x: 700, y: 600 });
    this.record({ k: "touch", phase: "ended", pointer: "finger", x: 700, y: 600 });
    this.fence = false;
    this.record({ k: "focus", field: "terminal", takes_text: true });
    this.draw();
  }
  // ---- what the session arranges, and what a second person would do
  act(act) {
    const host = this.hosts[act.host];
    const did = what => this.record({ k: "host", host: act.host, did: what });
    switch (act.do) {
      case "open":
        if (this.host !== act.host) {
          this.discard("host changed");
          this.host = act.host;
          this.record({ k: "link", host: act.host, state: "connected", generation: ++this.generation });
        }
        Object.assign(this.now, { panes: { p1: new Shell(), p2: new Shell() }, focus: "p1", split: false, popup: null, report: false });
        this.indent = 0;
        this.settle();
        break;
      case "indent":
        this.indent = this.columns - act.left;
        break;
      case "shell":
        for (const shell of [host.panes[host.focus]]) {
          shell.leave();
          shell.input = [...act.line];
          shell.enter();
        }
        break;
      case "print":
        host.panes[host.focus].print(act.text);
        break;
      case "report_keys":
        host.report = act.on;
        break;
      case "focus_pane":
        did(`focus_pane ${act.pane}`);
        host.split = true;
        if (host === this.now) this.discard("destination changed");
        host.focus = act.pane.split("/").pop();
        break;
      case "popup":
        did(act.show ? "popup" : "popup_closed");
        if (host === this.now) this.discard("destination changed");
        host.popup = act.show ? new Shell() : null;
        break;
      case "auto":
        this.record({ k: "auto", name: act.name, ok: true, detail: "ページでは実行しません" });
        break;
      default:
        break;
    }
    this.draw();
  }
  // Each gesture starts at a clean prompt.
  settle() {
    this.fence = false;
    this.mark = null;
    this.held.clear();
    this.repeated = null;
    this.sent = 0;
  }
}
