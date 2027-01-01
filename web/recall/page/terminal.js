// Draws a recorded screen on a canvas, one cell at a time, only where it changed.
"use strict";
const Terminal = (() => {
  const PALETTE = ["#1f252c","#e0605e","#8fbf6a","#e3b94f","#6fa3d8","#c08bd0","#5fbcc4","#d5dae0","#66707c","#f07f7a","#a9d68a","#f2cf74","#8fbdec","#d6a6e2","#86d3d9","#ffffff"];
  const INK = "#dfe4ea", GROUND = "#14181d";
  // The low bits are yebisu-recall's `Style`; src/cells.rs adds the last three.
  const F = { BOLD: 1, DIM: 2, ITALIC: 4, INVERSE: 8, HIDDEN: 16, STRIKE: 32, UNDERLINE: 0x7c0, WIDE: 1 << 16, SPACER: 1 << 17, TEXT: 1 << 18 };
  const DEFAULT = 0x1000000, INDEXED = 0x2000000;

  function color(value, fallback) {
    if (value === DEFAULT) return fallback;
    if (value & INDEXED) {
      const n = value & 255;
      if (n < 16) return PALETTE[n];
      if (n > 231) { const g = 8 + (n - 232) * 10; return `rgb(${g},${g},${g})`; }
      const step = (k) => (k ? 55 + k * 40 : 0), m = n - 16;
      return `rgb(${step(Math.floor(m / 36))},${step(Math.floor(m / 6) % 6)},${step(m % 6)})`;
    }
    return "#" + (value & 0xffffff).toString(16).padStart(6, "0");
  }

  function painter(canvas, textOf) {
    const paint = canvas.getContext("2d", { alpha: false });
    let last = null, size = { cols: 0, rows: 0, w: 0, h: 0, font: 0, scale: 0 }, marks = [];
    function fit(cols, rows) {
      const scale = Math.min(window.devicePixelRatio || 1, 2), frame = getComputedStyle(canvas.parentElement), width = canvas.parentElement.clientWidth - parseFloat(frame.paddingLeft) - parseFloat(frame.paddingRight);
      if (cols === size.cols && rows === size.rows && scale === size.scale && width === size.width) return;
      const w = (width * scale) / cols, font = w * 2, h = Math.round(font * 1.24);
      size = { cols, rows, w, h, font, scale, width };
      canvas.width = Math.round(w * cols); canvas.height = h * rows;
      canvas.style.width = `${width}px`; canvas.style.height = `${(h * rows) / scale}px`;
      last = null;
    }
    function draw(screen) {
      fit(screen.cols, screen.rows);
      const { cols, rows, cells } = screen, { w, h, font } = size;
      const cursor = screen.shown ? screen.y * cols + screen.x : -1;
      paint.textBaseline = "alphabetic";
      for (let row = 0; row < rows; row++) {
        const from = row * cols * 4, to = from + cols * 4;
        let same = last && !marks.length && last.cursorRow !== row && !(screen.shown && screen.y === row);
        for (let i = from; same && i < to; i++) same = last.cells[i] === cells[i];
        if (same) continue;
        const top = row * h;
        paint.fillStyle = GROUND; paint.fillRect(0, top, canvas.width, h);
        for (let col = 0; col < cols; col++) {
          const i = from + col * 4, flags = cells[i + 3];
          if (flags & F.SPACER) continue;
          let ink = color(cells[i + 1], INK), ground = color(cells[i + 2], GROUND);
          if (flags & F.BOLD && cells[i + 1] & INDEXED && (cells[i + 1] & 255) < 8) ink = PALETTE[(cells[i + 1] & 255) + 8];
          if (flags & F.INVERSE) [ink, ground] = [ground, ink];
          const wide = flags & F.WIDE ? 2 : 1, x = col * w;
          if (row * cols + col === cursor) [ink, ground] = [GROUND, "#e8ecf1"];
          if (marks.some((m) => m.row === row && col >= m.from && col < m.to)) [ink, ground] = ["#15110a", "#ffd75e"];
          if (ground !== GROUND) { paint.fillStyle = ground; paint.fillRect(Math.floor(x), top, Math.ceil(w * wide) + 1, h); }
          const code = cells[i];
          if ((code > 32 || flags & F.TEXT) && !(flags & F.HIDDEN)) {
            paint.globalAlpha = flags & F.DIM ? 0.6 : 1;
            paint.fillStyle = ink;
            paint.font = `${flags & F.ITALIC ? "italic " : ""}${flags & F.BOLD ? 700 : 400} ${font * 0.98}px "M PLUS 1 Code","Hiragino Sans",monospace`;
            paint.fillText(flags & F.TEXT ? textOf(code) : String.fromCodePoint(code), x, top + h * 0.77, w * wide);
            paint.globalAlpha = 1;
          }
          if (flags & (F.UNDERLINE | F.STRIKE)) { paint.fillStyle = ink; paint.fillRect(x, top + h * (flags & F.UNDERLINE ? 0.9 : 0.5), w * wide, Math.max(1, size.scale)); }
        }
      }
      last = { cells: cells.slice(), cursorRow: screen.shown ? screen.y : -1 };
    }
    return { draw, mark(list) { marks = list; last = null; }, forget() { last = null; size.cols = 0; } };
  }
  return { painter };
})();
