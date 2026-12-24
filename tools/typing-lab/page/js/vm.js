// The page's side of the small Linux: loads it, then passes typed bytes in and
// program output out.

import { fetchAll } from "./load.js";

export class Machine {
  /**
   * `on.output(bytes)`, `on.tty({echo, canon, program})`, `on.done(keys)`,
   * `on.failed(text)`.
   */
  constructor(on) {
    this.on = on;
    this.worker = null;
  }

  async load(manifest, onProgress) {
    const base = new URL("..", import.meta.url);
    const file = (name) => new URL(name, base).href;
    const [wasm, state] = await fetchAll(
      [manifest.v86, manifest.state].map(({ path, size }) => ({ url: file(path), size })),
      onProgress,
    );
    this.worker = await openWorker(new URL("vm-worker.js", import.meta.url).href, file(manifest.script));
    const started = new Promise((resolve, reject) => {
      this.worker.onerror = (event) => reject(new Error(event.message || "worker"));
      this.worker.onmessage = ({ data }) => {
        if (data.type === "output") this.on.output(data.bytes);
        else if (data.type === "tty") this.on.tty(data);
        else if (data.type === "done") this.on.done(data.count);
        else if (data.type === "started") resolve();
        else if (data.type === "failed") {
          reject(new Error(data.reason));
          this.on.failed(data.reason);
        }
      };
    });
    this.worker.postMessage(
      { type: "start", wasm, state, memory: manifest.memory },
      [wasm, state],
    );
    await started;
  }

  session(cols, rows) {
    this.worker?.postMessage({ type: "session", cols, rows });
  }

  resize(cols, rows) {
    this.worker?.postMessage({ type: "size", cols, rows });
  }

  /** The bytes of one key. */
  input(bytes) {
    this.worker?.postMessage({ type: "input", bytes });
  }

  /** What the terminal itself answers to a program's question. */
  answer(bytes) {
    this.worker?.postMessage({ type: "answer", bytes });
  }
}

/** A worker that has answered, or a rejection. */
function answered(worker) {
  return new Promise((resolve, reject) => {
    worker.onerror = (event) => reject(new Error(event.message || "the worker did not start"));
    worker.onmessage = () => resolve(worker);
  });
}

/**
 * The worker from the page's own files; where the page's frame refuses that,
 * the same two scripts as one blob.
 */
async function openWorker(url, engine) {
  try {
    const worker = new Worker(url);
    worker.postMessage({ type: "load", script: engine });
    return await answered(worker);
  } catch {
    const texts = await Promise.all([engine, url].map(async (name) => (await fetch(name)).text()));
    const blob = URL.createObjectURL(new Blob([texts.join("\n")], { type: "text/javascript" }));
    const worker = new Worker(blob);
    worker.postMessage({ type: "load" });
    return answered(worker).finally(() => URL.revokeObjectURL(blob));
  }
}
