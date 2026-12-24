// The simulated network: two ordered streams, as TCP gives them. A late packet
// holds back all later ones, a lost one costs a retransmission timeout, and a
// stall holds everything until it ends. The figures are those of the lab
// (crates/yebisu-typing-lab/src/net.rs), so the page and its reports agree.

const RETRANSMIT_MS = 200;

export const QUALITIES = {
  steady: { jitter: () => 0, loss: 0 },
  lossy: { jitter: (rtt) => 2 + rtt / 20, loss: 0.01 },
  stalls: { jitter: (rtt) => 1 + rtt / 40, loss: 0, apart: [8000, 20000], length: [1000, 3000] },
};

const between = ([low, high]) => low + Math.random() * (high - low);

/** An exponential wait with this mean, cut at five times the mean. */
const tail = (mean) => Math.min(-Math.log(1 - Math.random()) * mean, 5 * mean);

export class Network {
  constructor() {
    this.rtt = 150;
    this.quality = "steady";
    /** Until when nothing arrives, on both directions. */
    this.stalledUntil = 0;
    this.nextStall = Infinity;
    this.up = new Link(this);
    this.down = new Link(this);
  }

  setQuality(name, now) {
    this.quality = name;
    const { apart } = QUALITIES[name];
    this.nextStall = apart ? now + between(apart) : Infinity;
  }

  stall(now, length) {
    this.stalledUntil = Math.max(this.stalledUntil, now + length);
  }

  /** Starts the stalls of a network that has them. */
  tick(now) {
    if (now < this.nextStall) return;
    const { apart, length } = QUALITIES[this.quality];
    const lasts = between(length);
    this.stall(now, lasts);
    this.nextStall = now + lasts + between(apart);
  }

  /** One packet's own delay in one direction. */
  delay() {
    const { jitter, loss } = QUALITIES[this.quality];
    let delay = this.rtt / 2 + tail(jitter(this.rtt));
    while (Math.random() < loss) delay += this.rtt + RETRANSMIT_MS;
    return delay;
  }

  reset() {
    this.up.clear();
    this.down.clear();
    this.stalledUntil = 0;
  }
}

/** One direction. `take` gives what has arrived by now, in order. */
class Link {
  constructor(network) {
    this.network = network;
    this.queue = [];
    this.last = 0;
  }

  send(now, payload, delay = this.network.delay()) {
    this.last = Math.max(this.last, now + delay);
    this.queue.push({ due: this.last, payload });
  }

  take(now) {
    if (now < this.network.stalledUntil) return [];
    let count = 0;
    while (count < this.queue.length && this.queue[count].due <= now) count++;
    return this.queue.splice(0, count).map((item) => item.payload);
  }

  /** When something may arrive next. */
  next() {
    if (this.queue.length === 0) return Infinity;
    return Math.max(this.queue[0].due, this.network.stalledUntil);
  }

  clear() {
    this.queue = [];
    this.last = 0;
  }
}

/**
 * What the old version itself added (commit 2c5fd08): a key waited for the
 * worker's turn (every 8 ms) and its socket read (10 ms), a frame for the
 * view's poll (every 33 ms). The new version adds nothing.
 */
export class OldApp {
  constructor() {
    this.queue = [];
    this.keyWait = 0;
    this.last = 0;
  }

  key() {
    return Math.random() * 8 + Math.random() * 10;
  }

  /** Output that reached the device at `now`, after a key that waited. */
  receive(now, payload, keyWait) {
    this.last = Math.max(this.last, now + keyWait + Math.random() * 33);
    this.queue.push({ due: this.last, payload });
  }

  take(now) {
    let count = 0;
    while (count < this.queue.length && this.queue[count].due <= now) count++;
    return this.queue.splice(0, count).map((item) => item.payload);
  }

  next() {
    return this.queue.length ? this.queue[0].due : Infinity;
  }

  clear() {
    this.queue = [];
    this.last = 0;
  }
}
