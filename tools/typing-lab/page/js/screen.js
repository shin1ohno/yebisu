// Screens as flat numbers (wasm/src/pack.rs): four a cell, symbol, foreground,
// background, look.

export const DIM = 1 << 1;
export const REVERSED = 1 << 6;
export const SPACER = 1 << 16;
export const UNCONFIRMED = 1 << 17;
export const WIDE = 1 << 18;
export const CLUSTER = 0x80000000;

const BLANK = 32;
const blank = (symbol) => symbol === BLANK || symbol === 0xa0 || symbol === 0;

/** What one terminal shows at one moment. */
export class Shown {
  /** Reads a wasm `Terminal`: its confirmed screen with the guess over it. */
  constructor(term, cols, rows) {
    this.cols = cols;
    this.rows = rows;
    this.cells = term.cells();
    this.overlay = term.overlay();
    const caret = term.caret();
    const visible = caret[2] === 1;
    this.cursor = caret.length ? { x: caret[0], y: caret[1], visible, shape: caret[3] } : null;
    // Clusters are numbered per frame, so they become numbers of the page.
    const clusters = term.clusters();
    if (clusters.length) {
      const ids = clusters.map(intern);
      for (let at = 0; at < this.cells.length; at += 4) this.cells[at] = resolve(this.cells[at], ids);
      for (let at = 2; at < this.overlay.length; at += 6) this.overlay[at] = resolve(this.overlay[at], ids);
    }
    /** The confirmed caret under the guess. */
    this.under = this.#findCaret(visible ? { x: caret[4], y: caret[5] } : null);
    for (let at = 0; at < this.overlay.length; at += 6) this.#put(at);
    this.caret = this.#findCaret(visible ? { x: caret[0], y: caret[1] } : null);
  }

  #put(at) {
    const [x, y, symbol, fg, bg, look] = this.overlay.subarray(at, at + 6);
    const cell = (y * this.cols + x) * 4;
    this.cells.set([symbol, fg, bg, look & ~WIDE], cell);
    if (look & WIDE && x + 1 < this.cols) {
      this.cells.set([BLANK, fg, bg, (look & ~WIDE) | SPACER], cell + 4);
    }
  }

  /**
   * Where typing goes: the cursor while it shows, else the one reversed glyph
   * a program draws as its caret (the lowest one, as the lab decides).
   */
  #findCaret(cursor) {
    if (cursor) return cursor;
    const reversed = (x, y) => x < this.cols && (this.cells[(y * this.cols + x) * 4 + 3] & REVERSED) !== 0;
    let found = null;
    for (let y = 0; y < this.rows; y++) {
      let x = 0;
      while (x < this.cols) {
        if (!reversed(x, y)) {
          x++;
          continue;
        }
        const start = x;
        let glyphs = 0;
        while (reversed(x, y)) {
          if (!(this.look(x, y) & SPACER)) glyphs++;
          x++;
        }
        if (glyphs === 1) found = { x: start, y };
      }
    }
    return found;
  }

  symbol(x, y) {
    return y < 0 || y >= this.rows ? BLANK : this.cells[(y * this.cols + x) * 4];
  }

  look(x, y) {
    return this.cells[(y * this.cols + x) * 4 + 3];
  }

  /** The text of one row, for looking for a mode line. */
  rowText(y) {
    let text = "";
    for (let x = 0; x < this.cols; x++) {
      if (!(this.look(x, y) & SPACER)) text += textOf(this.symbol(x, y));
    }
    return text.trimEnd();
  }

  text() {
    return Array.from({ length: this.rows }, (_, y) => this.rowText(y)).join("\n");
  }

  /** Whether the caret's row reads the same; a dim suggestion is not judged. */
  sameLine(truth) {
    if (!this.caret || !truth.caret || this.caret.x !== truth.caret.x) return false;
    for (let x = 0; x < this.cols; x++) {
      const mine = this.symbol(x, this.caret.y);
      const theirs = truth.symbol(x, truth.caret.y);
      if (mine === theirs || (blank(mine) && blank(theirs))) continue;
      const faint = (screen) => (screen.look(x, screen.caret.y) & DIM) !== 0;
      if (x >= this.caret.x && (faint(this) || faint(truth))) continue;
      return false;
    }
    return true;
  }

  /** Guessed cells that `truth` does not have, its rows `down` further down. */
  wrongAt(truth, down) {
    let wrong = 0;
    for (let at = 0; at < this.overlay.length; at += 6) {
      const [x, y, symbol] = this.overlay.subarray(at, at + 3);
      const row = y + down;
      if (row < 0 || row >= truth.rows) continue;
      const want = truth.symbol(x, row);
      if (want !== symbol && !(blank(want) && blank(symbol)) && !(blank(symbol) && truth.look(x, row) & DIM)) wrong++;
    }
    return wrong;
  }

  /**
   * Whether every guessed cell is in one of these screens. Rows are matched
   * as they are, by the caret, and by the caret under the guess: a box that
   * moved and a line that wrapped are both right.
   */
  isIn(screens) {
    return screens.some((screen) =>
      [0, ...[this.caret, this.under].flatMap((mine) => (mine && screen.caret ? screen.caret.y - mine.y : []))].some(
        (down) => this.wrongAt(screen, down) === 0,
      ),
    );
  }

  /** Characters drawn that nobody has confirmed yet. */
  unconfirmed() {
    let count = 0;
    for (let at = 0; at < this.overlay.length; at += 6) {
      if (this.overlay[at + 5] & UNCONFIRMED && !blank(this.overlay[at + 2])) count++;
    }
    return count;
  }

  /** Cells whose character differs from another screen of the same size. */
  difference(other) {
    let count = 0;
    for (let at = 0; at < this.cells.length; at += 4) {
      const [a, b] = [this.cells[at], other.cells[at]];
      if (a !== b && !(blank(a) && blank(b))) count++;
    }
    return count;
  }
}

const table = [];
const known = new Map();

function intern(text) {
  if (!known.has(text)) {
    known.set(text, table.length);
    table.push(text);
  }
  return known.get(text);
}

const resolve = (symbol, ids) => (symbol >= CLUSTER ? CLUSTER + ids[symbol - CLUSTER] : symbol);

export function textOf(symbol) {
  return symbol >= CLUSTER ? table[symbol - CLUSTER] : String.fromCodePoint(symbol || BLANK);
}
