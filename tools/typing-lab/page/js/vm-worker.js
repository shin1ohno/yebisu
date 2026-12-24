// Runs the small Linux (v86) away from the page's own thread, so that neither
// typing nor drawing ever waits for it. A classic worker: v86 is a script.
"use strict";

// v86 asks a helper worker, made from a blob, to call it back; here the same
// two calls (at once, or after t ms) come from this thread's own queue.
self.Worker = class {
  constructor() {
    const { port1, port2 } = new MessageChannel();
    this.port = port1;
    port2.onmessage = (event) => this.onmessage?.({ data: event.data });
  }

  postMessage({ t, tick }) {
    clearTimeout(this.timer);
    if (t < 1) this.port.postMessage(tick);
    else this.timer = setTimeout(() => this.onmessage?.({ data: tick }), t);
  }

  terminate() {
    clearTimeout(this.timer);
    this.port.close();
  }
};

let machine = null;
let rest = new Uint8Array(0);
/** A new session was asked for: what still comes belongs to the old one. */
let stale = false;

/** Splits the agent's stream into its messages (vm/agent.c). */
function receive(bytes) {
  const all = new Uint8Array(rest.length + bytes.length);
  all.set(rest);
  all.set(bytes, rest.length);
  let at = 0;
  while (all.length - at >= 3) {
    const length = all[at + 1] | (all[at + 2] << 8);
    if (all.length - at - 3 < length) break;
    const payload = all.slice(at + 3, at + 3 + length);
    at += 3 + length;
    const kind = String.fromCharCode(all[at - 3 - length]);
    if (kind === "n") {
      stale = false;
    } else if (stale) {
      continue;
    } else if (kind === "o") {
      self.postMessage({ type: "output", bytes: payload }, [payload.buffer]);
    } else if (kind === "d") {
      self.postMessage({ type: "done", count: new DataView(payload.buffer).getUint32(0, true) });
    } else {
      self.postMessage({
        type: "tty",
        echo: payload[0] === 1,
        canon: payload[1] === 1,
        program: new TextDecoder().decode(payload.subarray(2)),
      });
    }
  }
  rest = all.slice(at);
}

function send(type, payload) {
  const message = new Uint8Array(3 + payload.length);
  message.set([type.charCodeAt(0), payload.length & 0xff, payload.length >> 8]);
  message.set(payload, 3);
  machine.bus.send("virtio-console0-input-bytes", message);
}

/** The agent takes at most 16 KiB in one message, and counts one key once. */
const PART = 8192;
function sendKey(bytes) {
  let at = 0;
  for (; bytes.length - at > PART; at += PART) send("a", bytes.subarray(at, at + PART));
  send("i", bytes.subarray(at));
}

function start({ wasm, state, memory }) {
  machine = new self.V86({
    wasm_fn: async (imports) => (await WebAssembly.instantiate(wasm, imports)).instance.exports,
    initial_state: { buffer: state },
    memory_size: memory,
    vga_memory_size: 1 << 20,
    virtio_console: true,
    disable_speaker: true,
    disable_keyboard: true,
    disable_mouse: true,
    autostart: true,
  });
  machine.add_listener("virtio-console0-output-bytes", receive);
  machine.add_listener("emulator-started", () => self.postMessage({ type: "started" }));
}

self.onmessage = ({ data }) => {
  try {
    if (data.type === "load") {
      if (!self.V86) importScripts(data.script);
      self.postMessage({ type: "loaded" });
    } else if (data.type === "start") {
      start(data);
    } else if (data.type === "input") {
      sendKey(data.bytes);
    } else if (data.type === "answer") {
      send("a", data.bytes);
    } else if (data.type === "size") {
      send("w", new Uint8Array(new Uint16Array([data.cols, data.rows]).buffer));
    } else if (data.type === "session") {
      stale = true;
      const epoch = Math.floor(Date.now() / 1000);
      const words = [data.cols, data.rows, epoch & 0xffff, epoch >>> 16];
      send("r", new Uint8Array(new Uint16Array(words).buffer));
    }
  } catch (error) {
    self.postMessage({ type: "failed", reason: String(error?.message ?? error) });
  }
};
self.onunhandledrejection = (event) => {
  self.postMessage({ type: "failed", reason: String(event.reason?.message ?? event.reason) });
};
