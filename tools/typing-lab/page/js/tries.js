// Types for the visitor, at a person's pace, through the same path as a key.

import { key, text } from "./input.js";

/** Letters, names of keys, pauses in ms, and whole Japanese commits. */
export const TRIES = {
  shell: [700, ..."ls -l", "Enter", 700, ..."echo ", ["こんにちは、"], ["ブラウザーの中の"], ["Linuxです"], "Enter"],
  vim: [
    700, ..."vim memo.txt", "Enter", 2000, "i", 200, ..."buy milk ", ["と牛乳"], ..." today",
    "Backspace", "Backspace", ..."ay", 300, "Esc",
  ],
  password: [700, ..."read -s", "Enter", 700, ..."correct horse", 700, "Enter"],
};

const NAMES = new Set(["Backspace", "Enter", "Esc"]);
const sleep = (time) => new Promise((done) => setTimeout(done, time));

/** `on.go()` turns false when the visitor does something themselves. */
export async function perform(steps, on) {
  for (const step of steps) {
    if (typeof step === "number") {
      await sleep(step + on.rtt());
    } else {
      const commit = Array.isArray(step);
      await sleep(commit ? 420 : 70 + Math.random() * 110);
      if (!on.go()) return;
      on.press(commit ? text(step[0]) : NAMES.has(step) ? key(step) : text(step));
    }
  }
}
