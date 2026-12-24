// The page's own test: the demonstration's hands against the judge, without a
// browser. Everything must pass when the stand-in behaves, and every deliberate
// fault must fail at least one gesture.
//   node device-check/page/check.mjs OUT      (OUT from build.sh)
import { readFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const out = resolve(process.argv[2] ?? "target/page-site");
const load = name => import(pathToFileURL(join(out, name)).href);
const { Ipad, FAULTS } = await load("ipad.js");
const { HANDS } = await load("hands.js");
const { instance } = await WebAssembly.instantiate(await readFile(join(out, "judge.wasm")), {});
const { memory, reserve, call, reply } = instance.exports;

function judge(request) {
  const bytes = new TextEncoder().encode(JSON.stringify(request));
  const at = reserve(bytes.length);
  new Uint8Array(memory.buffer, at, bytes.length).set(bytes);
  const length = call();
  const answer = JSON.parse(new TextDecoder().decode(new Uint8Array(memory.buffer, reply(), length)));
  if (answer.error) throw new Error(answer.error);
  return answer;
}

// Every gesture of the page once; returns those that did not pass.
async function session(fault) {
  let clock = 0;
  let state;
  const step = request => {
    state = judge({ ms: clock, ...request });
    for (const act of state.acts) ipad.act(act);
  };
  const ipad = new Ipad(event => step({ op: "event", event }), () => {});
  ipad.fault = fault;
  state = judge({ op: "start", ms: 0 });
  const { acts } = state;
  ipad.snapshot();
  for (const act of acts) ipad.act(act);
  const missed = [];
  while (state.gesture) {
    const { id } = state.gesture;
    const going = () => state.gesture?.id === id;
    ipad.settle();
    ipad.demo = [];
    if (state.stage.id === "ime") ipad.upright();
    if (!HANDS[id]) throw new Error(`no demonstration for ${id}`);
    await HANDS[id]({
      ipad, going,
      wait: async time => {
        for (let passed = 0; passed < time; passed += 50) {
          clock += 50;
          if (going()) step({ op: "tick" });
        }
      },
      choose: (question, choice) => { if (going()) step({ op: "answer", question, choice }); },
    });
    for (let n = 0; n < 60 && going() && state.standing !== "failed"; n++) {
      clock += 100;
      step({ op: "tick" });
    }
    if (going()) {
      missed.push({ id, standing: state.standing, claims: state.claims.filter(claim => claim.verdict.verdict !== "pass") });
      step({ op: "close", reason: null });
    }
  }
  return missed;
}

let wrong = 0;
for (const fault of Object.keys(FAULTS)) {
  const missed = await session(fault);
  const failed = missed.filter(gesture => gesture.standing === "failed").map(gesture => gesture.id);
  const good = fault === "none" ? missed.length === 0 : failed.length > 0;
  wrong += good ? 0 : 1;
  console.log(`${good ? "ok   " : "WRONG"} ${fault}: ${missed.length ? missed.map(gesture => `${gesture.id} ${gesture.standing}`).join(", ") : "all gestures pass"}`);
  if (!good) console.log(JSON.stringify(missed, null, 1));
}
process.exit(wrong ? 1 : 0);
