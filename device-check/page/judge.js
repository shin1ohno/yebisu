// The judge of the device session: crates/yebisu-check compiled to WebAssembly.
// One JSON request in, one JSON reply out (judge/src/lib.rs).
export async function loadJudge(url = "judge.wasm") {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`judge: ${response.status}`);
  const { instance } = await WebAssembly.instantiate(await response.arrayBuffer(), {});
  const { memory, reserve, call, reply } = instance.exports;
  return request => {
    const bytes = new TextEncoder().encode(JSON.stringify(request));
    // The view is made after `reserve`, which may grow the memory.
    const at = reserve(bytes.length);
    new Uint8Array(memory.buffer, at, bytes.length).set(bytes);
    const length = call();
    const answer = JSON.parse(new TextDecoder().decode(new Uint8Array(memory.buffer, reply(), length)));
    if (answer.error) throw new Error(answer.error);
    return answer;
  };
}
