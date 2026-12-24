// The page's time, in milliseconds. It runs with the real one while someone
// types; a recording may be paused or slowed down.

export class Clock {
  constructor() {
    this.rate = 1;
    this.base = performance.now();
    this.from = this.base;
  }

  now() {
    return this.at(performance.now());
  }

  /** The page's time at a `performance.now()` moment. */
  at(real) {
    return this.base + (real - this.from) * this.rate;
  }

  setRate(rate) {
    const real = performance.now();
    this.base = this.at(real);
    this.from = real;
    this.rate = rate;
  }

  /** Real milliseconds until `due`; none while paused. */
  until(due) {
    return this.rate > 0 ? Math.max(0, due - this.now()) / this.rate : Infinity;
  }
}
