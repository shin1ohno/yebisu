// What the std of the browser build (patches/std.patch) asks of the page.
// A simulated or faster clock is a change to the first two functions.
export function now_ms() { return performance.now(); }
export function epoch_ms() { return Date.now(); }
export function random_u32() { return crypto.getRandomValues(new Uint32Array(1))[0]; }
// Called before a waiting thread leaves its stack; tools/stacks.js records it.
export function suspending() { globalThis.lab?.suspending?.(); }
export function none() {}
