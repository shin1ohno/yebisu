// Draws one terminal on a canvas. Only rows that changed are drawn again.

import { DIM, REVERSED, SPACER, UNCONFIRMED, textOf } from "./screen.js";

const BOLD = 1;
const ITALIC = 1 << 2;
const UNDERLINE = 1 << 3;
const HIDDEN = 1 << 7;
const STRIKE = 1 << 8;

const INK = "#e4e5e7";
const GROUND = "#0b0c0d";
const PALETTE = [
  "#2a2c2f", "#e5534b", "#6bb36b", "#d9a441", "#5c93e6", "#b48ade", "#4fb3bf", "#c9ccd1",
  "#6e7278", "#ff7b72", "#8fd18f", "#f0c674", "#8ab4f8", "#d2b0f0", "#7fd4de", "#ffffff",
];
const STEPS = [0, 95, 135, 175, 215, 255];

function indexed(index) {
  if (index < 16) return PALETTE[index];
  if (index >= 232) {
    const grey = 8 + (index - 232) * 10;
    return `rgb(${grey},${grey},${grey})`;
  }
  const cube = index - 16;
  return `rgb(${STEPS[Math.floor(cube / 36)]},${STEPS[Math.floor(cube / 6) % 6]},${STEPS[cube % 6]})`;
}

/** The app's color encoding: 0 the theme's own, 1-16, indexed or RGB. */
function color(code, fallback) {
  if (code === 0) return fallback;
  const kind = code >>> 24;
  if (kind === 0) return PALETTE[code - 1] ?? fallback;
  if (kind === 1) return indexed(code & 0xff);
  return `rgb(${(code >> 16) & 0xff},${(code >> 8) & 0xff},${code & 0xff})`;
}

/** Lines of the box drawing characters: up, right, down, left. */
const LINES = {
  "─": "0101", "│": "1010", "┌": "0110", "┐": "0011", "└": "1100", "┘": "1001",
  "├": "1110", "┤": "1011", "┬": "0111", "┴": "1101", "┼": "1111",
  "╭": "0110", "╮": "0011", "╰": "1100", "╯": "1001",
  "━": "0101", "┃": "1010", "╌": "0101", "╴": "0001", "╶": "0100",
};
/** Quarters of the block characters: upper left, upper right, lower left, lower right. */
const QUARTERS = {
  "█": "1111", "▀": "1100", "▄": "0011", "▌": "1010", "▐": "0101",
  "▘": "1000", "▝": "0100", "▖": "0010", "▗": "0001",
  "▙": "1011", "▛": "1110", "▜": "1101", "▟": "0111", "▚": "1001", "▞": "0110",
};

export class Renderer {
  /** `accent` is the caret's color. */
  constructor(canvas, accent) {
    this.canvas = canvas;
    this.context = canvas.getContext("2d", { alpha: false });
    this.accent = accent;
    this.rowKeys = [];
    /** First column and row on view, for a screen larger than the canvas. */
    this.origin = { x: 0, y: 0 };
  }

  /** Cell sizes in CSS pixels for a font size, on whole device pixels. */
  static measure(size) {
    const context = document.createElement("canvas").getContext("2d");
    context.font = `${size}px ${FONT}`;
    const ratio = window.devicePixelRatio || 1;
    const width = context.measureText("0000000000").width / 10;
    return {
      size,
      width: Math.max(1, Math.round(width * ratio)) / ratio,
      height: Math.round(size * 1.32 * ratio) / ratio,
    };
  }

  layout(metrics, cols, rows) {
    const ratio = window.devicePixelRatio || 1;
    this.metrics = metrics;
    this.cols = cols;
    this.rows = rows;
    this.canvas.width = Math.round(cols * metrics.width * ratio);
    this.canvas.height = Math.round(rows * metrics.height * ratio);
    this.canvas.style.width = `${cols * metrics.width}px`;
    this.canvas.style.height = `${rows * metrics.height}px`;
    this.context.setTransform(ratio, 0, 0, ratio, 0, 0);
    this.context.fillStyle = GROUND;
    this.context.fillRect(0, 0, cols * metrics.width, rows * metrics.height);
    this.rowKeys = [];
  }

  /** Draws everything again at the next `draw` (a font arrived). */
  forget() {
    this.rowKeys = [];
  }

  /** Keeps the caret on view when the screen is larger than the canvas. */
  #follow(shown) {
    const at = shown.caret ?? { x: 0, y: shown.rows - 1 };
    const fit = (origin, view, whole, place, margin) => {
      let from = Math.min(Math.max(origin, 0), Math.max(0, whole - view));
      if (place < from + margin) from = place - margin;
      if (place > from + view - 1 - margin) from = place - view + 1 + margin;
      return Math.min(Math.max(from, 0), Math.max(0, whole - view));
    };
    this.origin = {
      x: at.x < this.cols - 2 ? 0 : fit(this.origin.x, this.cols, shown.cols, at.x, 4),
      y: fit(this.origin.y, this.rows, shown.rows, at.y, Math.min(3, this.rows >> 2)),
    };
  }

  /** `marked` is the text an input method has not committed yet. */
  draw(shown, { focused = false, marked = "" } = {}) {
    this.#follow(shown);
    const { x: left, y: top } = this.origin;
    for (let line = 0; line < this.rows; line++) {
      const y = top + line;
      const caret = shown.cursor?.visible && shown.cursor.y === y ? shown.cursor : null;
      const typed = marked && shown.caret?.y === y ? marked : "";
      const from = (y * shown.cols + left) * 4;
      const cells = y < shown.rows ? shown.cells.subarray(from, from + Math.min(this.cols, shown.cols - left) * 4) : [];
      const key = `${left}|${cells.join()}|${caret ? `${caret.x},${caret.shape},${focused}` : ""}|${typed}`;
      if (this.rowKeys[line] === key) continue;
      this.rowKeys[line] = key;
      this.#row(line, cells, caret, focused);
      if (typed) this.#marked(line, shown.caret.x - left, typed);
    }
  }

  #row(line, cells, caret, focused) {
    const { context } = this;
    const { width, height } = this.metrics;
    const y = line * height;
    context.fillStyle = GROUND;
    context.fillRect(0, y, this.cols * width, height);
    for (let at = 0; at < cells.length; at += 4) {
      const [, fg, bg, look] = cells.subarray(at, at + 4);
      const ground = look & REVERSED ? color(fg, INK) : color(bg, GROUND);
      if (ground !== GROUND) {
        context.fillStyle = ground;
        context.fillRect((at / 4) * width, y, width + 0.5, height);
      }
    }
    for (let at = 0; at < cells.length; at += 4) {
      const [symbol, fg, bg, look] = cells.subarray(at, at + 4);
      if (look & (SPACER | HIDDEN)) continue;
      const ink = look & REVERSED ? color(bg, GROUND) : color(fg, INK);
      const wide = ((cells[at + 7] ?? 0) & SPACER) !== 0;
      this.#glyph(textOf(symbol), (at / 4) * width, y, wide ? 2 : 1, ink, look);
    }
    if (caret) this.#caret(caret, y, cells, focused);
  }

  #glyph(text, x, y, columns, ink, look) {
    const { context } = this;
    const { width, height, size } = this.metrics;
    const span = columns * width;
    context.globalAlpha = look & DIM ? 0.55 : look & UNCONFIRMED ? 0.74 : 1;
    context.fillStyle = ink;
    const lines = LINES[text];
    const quarters = QUARTERS[text];
    if (lines) {
      this.#lines(lines, x, y, "━┃".includes(text) ? 2 : 1);
    } else if (quarters) {
      [0, 1, 2, 3].forEach((part) => {
        if (quarters[part] === "0") return;
        const [right, low] = [part % 2, part >> 1];
        context.fillRect(x + (right * width) / 2, y + (low * height) / 2, width / 2 + 0.4, height / 2 + 0.4);
      });
    } else if (text !== " " && text !== "\u00a0") {
      const weight = look & BOLD ? "700" : "400";
      context.font = `${look & ITALIC ? "italic " : ""}${weight} ${size}px ${FONT}`;
      context.textBaseline = "alphabetic";
      const own = columns === 2 ? context.measureText(text).width : span;
      context.fillText(text, x + (span - own) / 2, y + height * 0.76);
    }
    if (look & (UNDERLINE | UNCONFIRMED)) context.fillRect(x, y + height - 2, span, 1);
    if (look & STRIKE) context.fillRect(x, y + height * 0.52, span, 1);
    context.globalAlpha = 1;
  }

  #lines(parts, x, y, thick) {
    const { width, height } = this.metrics;
    const middle = { x: x + width / 2 - thick / 2, y: y + height / 2 - thick / 2 };
    const [up, right, down, left] = [...parts].map(Number);
    const fill = (...rect) => this.context.fillRect(...rect);
    if (up) fill(middle.x, y, thick, height / 2 + thick / 2);
    if (down) fill(middle.x, middle.y, thick, height / 2 + thick);
    if (left) fill(x, middle.y, width / 2 + thick / 2, thick);
    if (right) fill(middle.x, middle.y, width / 2 + thick, thick);
  }

  #caret(caret, y, cells, focused) {
    const { context } = this;
    const { width, height } = this.metrics;
    const at = (caret.x - this.origin.x) * 4;
    if (at < 0 || at >= this.cols * 4) return;
    const x = (at / 4) * width;
    const columns = ((cells[at + 7] ?? 0) & SPACER) !== 0 ? 2 : 1;
    context.fillStyle = this.accent;
    context.strokeStyle = this.accent;
    context.lineWidth = 1;
    if (!focused) {
      context.strokeRect(x + 0.5, y + 0.5, columns * width - 1, height - 1);
    } else if (caret.shape >= 5) {
      context.fillRect(x, y, 2, height);
    } else if (caret.shape >= 3) {
      context.fillRect(x, y + height - 2, columns * width, 2);
    } else {
      context.fillRect(x, y, columns * width, height);
      if (cells.length > at) this.#glyph(textOf(cells[at]), x, y, columns, GROUND, 0);
    }
  }

  #marked(line, column, text) {
    const { context } = this;
    const { width, height } = this.metrics;
    let x = column * width;
    for (const character of text) {
      const columns = /[\u1100-\u115f\u2e80-\ua4cf\uac00-\ud7a3\uf900-\ufaff\ufe30-\ufe6f\uff00-\uff60\uffe0-\uffe6]|[\u{1f300}-\u{1faff}\u{20000}-\u{3fffd}]/u.test(character) ? 2 : 1;
      context.fillStyle = "#26282b";
      context.fillRect(x, line * height, columns * width, height);
      this.#glyph(character, x, line * height, columns, INK, UNDERLINE);
      x += columns * width;
    }
    context.fillStyle = this.accent;
    context.fillRect(x, line * height, 2, height);
  }
}

export const FONT = '"JetBrains Mono", ui-monospace, "SF Mono", Menlo, Consolas, "Noto Sans JP", "Hiragino Sans", monospace';
