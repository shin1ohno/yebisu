// Loads the host program's decision code (WebAssembly) and talks to it in JSON.
// Every call hands over fresh random bytes: the code itself never draws any.
window.Bell = {
  async load(url) {
    const response = await fetch(url);
    if (!response.ok) throw new Error(`bell.wasm: HTTP ${response.status}`);
    const { instance } = await WebAssembly.instantiate(await response.arrayBuffer(), {});
    const x = instance.exports;
    const text = new TextEncoder(), back = new TextDecoder();
    return (request) => {
      const random = [...crypto.getRandomValues(new Uint8Array(32))].map((b) => b.toString(16).padStart(2, "0")).join("");
      const bytes = text.encode(JSON.stringify({ random, now_ms: Date.now(), ...request }));
      const at = x.bell_input(bytes.length);
      new Uint8Array(x.memory.buffer, at, bytes.length).set(bytes);
      const length = x.bell_call();
      const reply = JSON.parse(back.decode(new Uint8Array(x.memory.buffer, x.bell_output(), length)));
      if (reply.error) throw new Error(reply.error);
      return reply;
    };
  },
};
