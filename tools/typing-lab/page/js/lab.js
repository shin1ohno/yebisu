// One server and two views of it. The server's terminal is fed at once; the
// old and the new view get the same bytes after the simulated network, the old
// one after its own waits too. Keys go to the program once.

import { Terminal } from "../term/term.js";
import { Clock } from "./clock.js";
import { Record, Truths } from "./measure.js";
import { Network, OldApp } from "./net.js";
import { Shown } from "./screen.js";

/** How long a view waits for the end of a synchronized update. */
const SYNC_MS = 150;

class View {
  constructor(predicts) {
    this.predicts = predicts;
    this.record = new Record();
    this.contained = 0;
  }

  open(cols, rows) {
    this.term?.free();
    this.term = new Terminal(cols, rows, this.predicts);
    this.contained = 0;
    this.syncSince = null;
    this.dirty = true;
    this.changedAt = 0;
    this.shown = null;
  }

  receive(now, { bytes, program, contained }) {
    this.term.set_program(program);
    this.term.feed(bytes);
    this.contained = contained;
    this.syncSince = this.term.sync_pending() ? (this.syncSince ?? now) : null;
    this.settle(now);
  }

  settle(now) {
    this.term.settle(now);
    this.touch(now);
  }

  touch(now) {
    this.dirty = true;
    this.changedAt = now;
  }

  tick(now) {
    if (this.syncSince !== null && now - this.syncSince >= SYNC_MS) {
      this.term.end_sync();
      this.syncSince = null;
      this.settle(now);
    }
    if (this.term.tick(now)) this.touch(now);
  }

  next() {
    const sync = this.syncSince === null ? Infinity : this.syncSince + SYNC_MS;
    return Math.min(sync, this.term.deadline() ?? Infinity);
  }
}

export class Lab {
  /**
   * `on.wake()` is called when the page must look again; `on.write(bytes)`
   * takes what the program reads.
   */
  constructor(on) {
    this.on = on;
    this.clock = new Clock();
    this.network = new Network();
    this.oldApp = new OldApp();
    this.truths = new Truths();
    this.old = new View(false);
    this.new = new View(true);
    this.cols = 0;
  }

  /** Blank terminals of this size, and no memory of what was typed. */
  open(cols, rows) {
    this.cols = cols;
    this.rows = rows;
    this.server?.free();
    this.server = new Terminal(cols, rows, false);
    this.network.reset();
    this.oldApp.clear();
    this.truths.clear();
    this.truths.screen = new Shown(this.server, cols, rows);
    for (const view of [this.old, this.new]) view.open(cols, rows);
    this.pressed = 0;
    this.waits = [0];
    this.clearNumbers();
  }

  /** Another size: what is on its way arrives first, then all follow. */
  resize(cols, rows) {
    const now = this.clock.now();
    for (const { payload } of this.oldApp.queue) this.old.receive(now, payload);
    for (const { payload } of this.network.down.queue) {
      this.old.receive(now, payload);
      this.new.receive(now, payload);
    }
    this.oldApp.clear();
    this.network.down.clear();
    this.cols = cols;
    this.rows = rows;
    this.server.resize(cols, rows);
    this.truths.output(new Shown(this.server, cols, rows));
    for (const view of [this.old, this.new]) {
      view.term.resize(cols, rows);
      view.record.clear();
      view.settle(now);
    }
    this.clearNumbers();
  }

  clearNumbers() {
    for (const view of [this.old, this.new]) {
      view.record.clear();
      view.record.judged = this.truths.settled;
    }
  }

  /** The user pressed a key at `at`. `input` says whether it is timed. */
  press(event, at, { input, arrival } = {}) {
    const key = { number: ++this.pressed, event, json: JSON.stringify(event), pressed: at, input };
    this.waits.push(this.oldApp.key());
    this.new.term.key(this.clock.now(), key.json);
    this.new.touch(this.clock.now());
    if (arrival === undefined) this.network.up.send(this.clock.now(), key);
    this.on.wake();
    return key;
  }

  /** `key` reached the server; returns what the program reads for it. */
  arrive(key) {
    this.truths.arrive(key, this.clock.now());
    return this.server.encode(key.json);
  }

  /** The program wrote `bytes` on the server. */
  output(bytes) {
    const now = this.clock.now();
    this.server.feed(bytes);
    const replies = this.server.take_replies();
    this.server.settle(now);
    this.truths.output(new Shown(this.server, this.cols, this.rows));
    const contained = this.truths.arrived.at(-1)?.number ?? 0;
    this.network.down.send(now, { bytes, program: this.truths.tty.program, contained });
    this.on.wake();
    return replies;
  }

  tty(state) {
    this.truths.tty = state;
  }

  /** The programs have done all they can with the first `count` keys. */
  done(count) {
    this.truths.finish(count);
    this.on.wake();
  }

  /** Everything that is due by now. */
  pump() {
    const now = this.clock.now();
    this.network.tick(now);
    for (const key of this.network.up.take(now)) this.on.write(this.arrive(key));
    for (const packet of this.network.down.take(now)) {
      this.new.receive(now, packet);
      this.oldApp.receive(now, packet, this.waits[packet.contained]);
    }
    for (const packet of this.oldApp.take(now)) this.old.receive(now, packet);
    this.old.tick(now);
    this.new.tick(now);
    this.truths.close(now, false);
  }

  /** When `pump` next has something to do. */
  next() {
    return Math.min(
      this.network.up.next(),
      this.network.down.next(),
      this.network.nextStall,
      this.oldApp.next(),
      this.old.next(),
      this.new.next(),
      this.truths.next(),
    );
  }

  get dirty() {
    return this.old.dirty || this.new.dirty;
  }

  /** Reads the screens that changed, for drawing. */
  compose() {
    for (const view of [this.old, this.new]) {
      if (!view.dirty) continue;
      view.shown = new Shown(view.term, this.cols, this.rows);
      view.dirty = false;
      view.fresh = true;
    }
  }

  /** What `compose` read stands on the screen from now on. */
  drawn() {
    const at = this.clock.now();
    for (const view of [this.old, this.new]) {
      if (!view.fresh) continue;
      view.fresh = false;
      view.record.add({
        at,
        ready: view.changedAt,
        shown: view.shown,
        pressed: this.pressed,
        contained: view.contained,
      });
    }
  }

  /** Judges the keys; true when a number changed. */
  judge() {
    const old = this.old.record.judge(this.truths, false);
    return this.new.record.judge(this.truths, true) || old;
  }

  /** Whether nothing is on its way and every key is answered. */
  get idle() {
    return (
      this.network.up.next() === Infinity &&
      this.network.down.next() === Infinity &&
      this.oldApp.next() === Infinity &&
      this.truths.next() === Infinity
    );
  }
}
