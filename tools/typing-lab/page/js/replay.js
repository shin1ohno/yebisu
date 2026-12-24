// Plays a recording of a real program (docs/typing-lab.md). The program saw
// each key at its recorded time, so its output is right for every network;
// only the moment at which the user must have pressed the key moves.

const fromBase64 = (text) => Uint8Array.from(atob(text), (character) => character.charCodeAt(0));

export function parse(text) {
  const lines = text.split("\n").filter((line) => line.trim());
  const header = JSON.parse(lines[0]);
  if (header.v !== 1) throw new Error(`recording version ${header.v}`);
  const entries = lines.slice(1).map((line) => {
    const [kind, time, ...rest] = JSON.parse(line);
    return { kind, at: time / 1000, rest };
  });
  return { header, entries };
}

export class Player {
  constructor(lab, recording) {
    this.lab = lab;
    this.recording = recording;
    this.keys = recording.entries.filter((entry) => entry.kind === "i");
    this.end = recording.entries.at(-1)?.at ?? 0;
    this.restart();
  }

  restart() {
    const { cols, rows } = this.recording.header;
    this.lab.open(cols, rows);
    this.entry = 0;
    this.press = 0;
    this.waiting = [];
    this.tty = { echo: true, canon: true, program: this.recording.header.program ?? "" };
    this.lab.tty(this.tty);
    // Room before the first key, so that it can be pressed in time.
    this.zero = this.lab.clock.now() + this.lab.network.rtt + 200;
    this.finalRows = null;
  }

  get position() {
    return Math.min(this.end, Math.max(0, this.lab.clock.now() - this.zero));
  }

  get done() {
    return this.entry >= this.recording.entries.length && this.lab.idle;
  }

  /** When the user pressed key `index` for it to arrive as recorded. */
  #pressTime(index) {
    const key = this.keys[index];
    key.trip ??= this.lab.network.delay() - this.lab.network.rtt / 2;
    return this.zero + key.at - this.lab.network.rtt / 2 - key.trip;
  }

  pump() {
    const { lab } = this;
    const now = lab.clock.now();
    const arrival = (index) => this.zero + this.keys[index].at;
    while (this.press < this.keys.length && this.#pressTime(this.press) <= now) {
      const [event, note = {}] = this.keys[this.press].rest;
      const at = Math.min(this.#pressTime(this.press), now);
      this.waiting.push(lab.press(event, at, { input: note.input ?? true, arrival: arrival(this.press) }));
      this.press++;
    }
    const { entries } = this.recording;
    while (this.entry < entries.length && this.zero + entries[this.entry].at <= now) {
      const { kind, rest } = entries[this.entry++];
      if (kind === "i") {
        const key = this.waiting.shift();
        if (key) lab.arrive(key);
      } else if (kind === "o") {
        lab.output(fromBase64(rest[0]));
      } else if (kind === "t") {
        this.tty = { ...this.tty, ...rest[0] };
        lab.tty(this.tty);
      } else if (kind === "f") {
        this.tty = { ...this.tty, program: rest[0] };
        lab.tty(this.tty);
      } else if (kind === "z") {
        this.finalRows = rest[1];
      }
    }
  }

  next() {
    const { entries } = this.recording;
    const entry = this.entry < entries.length ? this.zero + entries[this.entry].at : Infinity;
    const press = this.press < this.keys.length ? this.#pressTime(this.press) : Infinity;
    return Math.min(entry, press);
  }
}
