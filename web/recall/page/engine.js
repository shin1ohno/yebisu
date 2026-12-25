// The page's side of recall.wasm: the same Rust code the iPad runs.
// Requests and answers are JSON; a drawn screen is read from memory as numbers.
"use strict";
const Engine = (() => {
  let wasm, memory;
  const encoder = new TextEncoder(), decoder = new TextDecoder();
  const bytes = () => new Uint8Array(memory.buffer);

  async function open(engineUrl, recordingUrl, progress) {
    const [code, text] = await Promise.all([engineUrl, recordingUrl].map((url, at) => fetchAll(url, (n) => progress(at, n))));
    // An artifact serves no binary data of its own kind, so the night comes as base64 in JSON.
    const night = Uint8Array.from(atob(JSON.parse(decoder.decode(text)).night), (letter) => letter.charCodeAt(0));
    const { instance } = await WebAssembly.instantiate(code, {});
    wasm = instance.exports; memory = wasm.memory;
    const at = wasm.alloc(night.length);
    bytes().set(night, at);
    if (wasm.load(at, night.length) !== 1) throw new Error("記録を読み込めませんでした");
  }
  async function fetchAll(url, progress) {
    const answer = await fetch(url);
    if (!answer.ok) throw new Error(`${url}: ${answer.status}`);
    const reader = answer.body.getReader(), parts = [];
    let size = 0;
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      parts.push(value); size += value.length; progress(size);
    }
    const all = new Uint8Array(size);
    let at = 0;
    for (const part of parts) { all.set(part, at); at += part.length; }
    return all;
  }
  function call(op, args = {}) {
    const ask = encoder.encode(JSON.stringify({ op, ...args }));
    const at = wasm.alloc(ask.length);
    bytes().set(ask, at);
    const packed = wasm.call(at, ask.length); // address in the high half, length in the low
    const where = Number(packed >> 32n), length = Number(packed & 0xffffffffn);
    const told = JSON.parse(decoder.decode(bytes().subarray(where, where + length)));
    wasm.release(where, length);
    if (told.error) throw new Error(told.error);
    return told;
  }
  // cols, rows, cursor column, cursor row, cursor shown, then 4 numbers per
  // cell: character (or index of a longer text), ink, ground, flags.
  function screen() {
    const at = wasm.screen() >>> 2, all = new Uint32Array(memory.buffer);
    const [cols, rows, x, y, shown] = all.subarray(at, at + 5);
    return { cols, rows, x, y, shown, cells: all.subarray(at + 5, at + 5 + cols * rows * 4) };
  }
  return { open, call, screen };
})();
