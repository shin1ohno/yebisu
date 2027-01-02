import { loadJudge } from "./judge.js";
import { FAULTS, Ipad } from "./ipad.js";
import { HANDS } from "./hands.js";
import { showItems } from "./items.js";
import { showQuestions } from "./questions.js";

const $ = id => document.getElementById(id);
const kana = $("kana"); // never leaves the document: that would end a conversion
const make = (tag, props = {}, ...children) => {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children.filter(child => child != null && child !== false));
  return node;
};
const started = performance.now();
const ms = () => Math.round(performance.now() - started);
const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
const wait = time => new Promise(done => setTimeout(done, time));

let judge;
let state;
let tape = [];
let order = []; // every gesture of the ten minutes
let first = 0; // where this run began in it
let playing = 0; // grows when a running demonstration must stop
const answers = {};

const ipad = new Ipad(record, draw);

function record(event) {
  const at = ms();
  tape.push([at, event]);
  tape = tape.slice(-200);
  step({ op: "event", event, ms: at });
}
function step(request) {
  const gesture = state?.gesture?.id;
  const attempt = state?.attempt;
  state = judge({ ms: ms(), ...request });
  for (const act of state.acts) ipad.act(act);
  if (state.gesture && order.length) $("jump").value = state.gesture.id;
  if (state.gesture?.id !== gesture || state.attempt !== attempt) {
    for (const key of Object.keys(answers)) delete answers[key];
    ipad.settle();
    if (state.stage?.id === "ime") ipad.upright();
    paint();
  }
}
function start(from = "") {
  playing++;
  ipad.demo = null;
  ipad.reset();
  tape = [];
  state = undefined;
  state = judge({ op: "start", from, ms: ms() });
  if (!order.length) order = state.gestures;
  first = Math.max(0, order.findIndex(gesture => gesture.id === from));
  if (state.stage?.id === "ime") ipad.upright();
  ipad.snapshot();
  for (const act of state.gesture.prepare ?? []) ipad.act(act);
  paint();
}

// ---- the terminal
const clip = text => make("span", { textContent: text });
function lineOf(shell, active) {
  const { text, at, status } = shell.current();
  const line = make("div");
  const mark = active && ipad.mark;
  const chars = [...text];
  line.append(clip(chars.slice(0, at).join("")));
  if (mark) {
    const [from, to] = mark.selected ?? [0, 0];
    line.append(make("span", { className: "mark" }, mark.text.slice(0, from),
      to > from ? make("b", { textContent: mark.text.slice(from, to), id: "clause" }) : "", mark.text.slice(to)));
  }
  line.append(make("span", { className: "cur", id: active ? "cursor" : "", textContent: chars[at] ?? " " }), chars.slice(at + 1).join(""));
  return status ? [line, make("div", { textContent: status })] : [line];
}
function paneOf(name, shell, active) {
  const pane = make("div", { className: `pane${active ? "" : " idle"}` });
  pane.append(...shell.lines.slice(-14).map(line => make("div", { textContent: line || " " })), ...lineOf(shell, active));
  pane.onpointerdown = event => {
    event.preventDefault();
    ipad.tap();
    kana.focus({ preventScroll: true });
  };
  return pane;
}
function draw() {
  const now = ipad.now;
  $("screen").classList.toggle("upright", !ipad.turned);
  const names = now.split ? ["p1", "p2"] : [now.focus];
  const panes = names.map(name => paneOf(name, now.panes[name], !now.popup && name === now.focus));
  $("panes").replaceChildren(...panes);
  if (now.popup) {
    const popup = paneOf("popup", now.popup, true);
    popup.classList.add("popup");
    $("panes").append(popup);
  }
  $("where").textContent = ipad.fence ? "入力は止まっています。端末をタップしてください" : `練習用ホスト · ${ipad.pane} · 接続中`;
  // The input field sits at the cursor, so the visitor's own candidate window opens there.
  const cursor = $("cursor")?.getBoundingClientRect();
  const area = $("panes").getBoundingClientRect();
  if (cursor) Object.assign(kana.style, { left: `${cursor.left - area.left}px`, top: `${cursor.top - area.top}px` });
  showCandidates();
  const low = cursor && cursor.top - area.top < area.height * 0.5;
  $("card").classList.toggle("low", Boolean(low));
}
// Only the demonstration draws a candidate window; a visitor's own input method brings its own.
function showCandidates() {
  $("cand")?.remove();
  if (!playing || !ipad.demo || !ipad.mark) return;
  const area = $("panes").getBoundingClientRect();
  const clause = ($("clause") ?? $("cursor")).getBoundingClientRect();
  const from = document.querySelector(".mark")?.getBoundingClientRect() ?? clause;
  const at = ipad.fault === "caret" ? from : clause;
  const box = make("div", { id: "cand", className: "cand" }, ...ipad.demo.map(text => make("span", { textContent: text })));
  $("panes").append(box);
  const top = at.bottom - area.top + 6;
  const up = top + box.offsetHeight > area.height;
  Object.assign(box.style, { left: `${Math.min(at.left - area.left, area.width - box.offsetWidth - 6)}px`, top: `${up ? at.top - area.top - box.offsetHeight - 6 : top}px` });
}

// ---- the card
const WORD = { pending: "まだ", undecided: "まだ", pass: "確認できた", fail: "違う" };
const SOURCE = { hand: "", eye: "（目で確かめる）", auto: "（アプリだけで確かめる）" };
// Why an attempt can no longer be settled, in the words of the app's card.
const STUCK = {
  left: "途中でほかの画面に移り、変換中の文が消えました。もう一度やってください。",
  unseen: "見ていなかったので、まだ決まりません。もう一度やると答えられます。",
  missed: "質問に答える前に画面が変わりました。もう一度やると答えられます。",
  unanswered: "操作は記録できています。あとは下の質問に答えてください。",
  nothing: "この操作はまだ記録にありません。手順を見て、もう一度操作してください。",
  rounds: "反応がないと答えたものは、記録にも残っていません。ほかは記録できました。",
};
function paint() {
  const card = $("card");
  const gesture = state.gesture;
  if (!gesture) {
    const count = status => state.items.filter(item => item.status === status).length;
    card.replaceChildren(
      make("header", {}, make("span", { textContent: "ここまでが最初の10分です" })),
      make("div", {}, make("h3", { textContent: "記録が付きました" }),
        make("p", { textContent: `確認できた ${count("pass")}件、違った ${count("fail")}件、見ていない ${count("not_observed") + count("not_possible")}件。` })),
      make("p", { textContent: "これはブラウザでの試しなので、実機の結果としては数えません。" }),
      make("footer", {}, make("div", { className: "btns" }, make("button", { textContent: "はじめから", onclick: () => start() }))));
    return;
  }
  const minutes = Math.max(1, Math.round(state.secondsLeft / 60));
  const list = make("ol", {}, ...gesture.steps.map(text => make("li", { textContent: text.say ?? text })));
  const claims = make("ul", { className: "claims" }, ...state.claims.map(({ say, source, verdict }) =>
    make("li", { className: verdict.verdict }, make("em", { textContent: WORD[verdict.verdict] }),
      make("span", {}, say + SOURCE[source], verdict.verdict === "fail" ? make("small", { textContent: verdict.why }) : null))));
  const asks = (gesture.questions ?? []).filter(({ id }) => state.asked.includes(id)).map(question =>
    make("div", { className: "ask" }, make("p", { textContent: question.ask }),
      make("div", { className: "btns" }, ...question.choices.map(choice => make("button", {
        textContent: choice.label, className: answers[question.id] === choice.id ? "on" : "",
        onclick: () => { answers[question.id] = choice.id; step({ op: "answer", question: question.id, choice: choice.id }); paint(); },
      })))));
  const failed = state.standing === "failed";
  const stuck = STUCK[state.unsettled];
  const turn = /回転|横向き|縦向き|回し/.test(gesture.steps.map(text => text.say ?? text).join(""));
  const buttons = make("div", { className: "btns" },
    !failed && !stuck && make("button", { textContent: "操作したのに反応がない", onclick: () => { playing++; ipad.demo = null; step({ op: "nothing" }); paint(); focusInput(); } }),
    make("button", { textContent: "もう一度", onclick: () => { playing++; ipad.demo = null; step({ op: "again" }); focusInput(); } }),
    turn && make("button", { textContent: "iPadを回す", onclick: () => { ipad.rotate(); focusInput(); } }),
    failed
      ? make("button", { textContent: "失敗として記録して次へ", onclick: () => { playing++; ipad.demo = null; step({ op: "close", reason: null }); focusInput(); } })
      : make("button", { textContent: "今はできない", onclick: () => { playing++; ipad.demo = null; step({ op: "close", reason: "今はできない" }); focusInput(); } }));
  card.replaceChildren(
    make("header", {}, make("span", { textContent: `${state.stage?.title ?? ""} · ${first + state.at + 1} / ${order.length}` }), make("span", { textContent: `残り 約${minutes}分` })),
    make("div", {}, make("h3", { textContent: gesture.title }), list, gesture.text ? make("div", { className: "type", textContent: gesture.text }) : null),
    claims, ...asks, ...(stuck ? [make("p", { textContent: stuck })] : []), make("footer", {}, buttons));
}
const focusInput = () => kana.focus({ preventScroll: true });

// ---- what was recorded
function say({ k, ...event }) {
  const at = event.at && `${event.at.host}/${event.at.pane}`;
  switch (k) {
    case "mark": return ["変換中", event.selected && event.text ? `${event.text.slice(0, event.selected[0])}［${event.text.slice(...event.selected)}］${event.text.slice(event.selected[1])}` : event.text || "（空）"];
    case "commit": return [event.composing ? "確定" : "文字", `${event.text}${event.accepted ? "" : "　受け付けない"}`];
    case "discard": return ["破棄", { escape: "Escで取り消した", rotated: "回転で消えた" }[event.why] ?? "送り先が変わった"];
    case "candidate": return ["候補の位置", Math.abs(event.offered.x - event.painted.x) < 2 ? "描いた文節と同じ" : `描いた文節から ${Math.round(event.painted.x - event.offered.x)} pt ずれている`];
    case "key": return ["キー", `${event.chord} ${{ down: "押す", repeat: "繰り返し", up: "離す" }[event.phase]}`];
    case "received": return ["ホストが受信", `${at}　${event.what.text ?? (event.what.key ? `<${event.what.key.chord}${event.what.key.phase === "down" ? "" : `:${event.what.key.phase}`}>` : JSON.stringify(event.what))}`];
    case "geometry": return ["画面", event.width > event.height ? "横向き" : "縦向き"];
    case "host": return ["別の操作者", event.did];
    case "touch": return event.phase === "ended" ? ["タップ", "端末"] : null;
    case "answer": return ["回答", event.choice];
    default: return null;
  }
}
function showTape() {
  const rows = tape.map(([at, event]) => [at, say(event)]).filter(([, words]) => words).slice(-7);
  $("tape").replaceChildren(...rows.map(([at, [name, text]]) =>
    make("li", {}, make("time", { textContent: `${(at / 1000).toFixed(1)}秒` }), make("span", { textContent: name }), make("span", { textContent: text }))));
}

// ---- the visitor's hands
function listen() {
  let composing = false;
  const mine = () => { if (ipad.demo) { playing++; ipad.demo = null; } };
  kana.addEventListener("keydown", event => {
    mine();
    if (event.metaKey) return;
    if (composing || event.isComposing || event.keyCode === 229) return ipad.hold(event.key);
    if (ipad.key(event.key, { ctrl: event.ctrlKey, repeat: event.repeat })) event.preventDefault();
  });
  kana.addEventListener("keyup", event => ipad.key(event.key, { up: true }));
  kana.addEventListener("compositionstart", () => { composing = true; mine(); });
  kana.addEventListener("compositionupdate", () => setTimeout(() => {
    if (!composing) return;
    const from = kana.selectionStart;
    const to = kana.selectionEnd;
    ipad.setMark(kana.value, to > from ? [from, to] : null);
  }));
  kana.addEventListener("compositionend", event => {
    composing = false;
    if (event.data) ipad.confirm(event.data);
    else ipad.setMark("", null);
    kana.value = "";
  });
  kana.addEventListener("input", event => { if (!event.isComposing) kana.value = ""; });
  $("demo").onclick = demonstrate;
  $("restart").onclick = () => start();
  $("jump").append(...order.map(({ id, title }, index) => make("option", { value: id, textContent: `${index + 1}. ${title}` })));
  $("jump").onchange = event => { start(event.target.value); focusInput(); };
  $("fault").append(...Object.entries(FAULTS).map(([value, textContent]) => make("option", { value, textContent })));
  $("fault").onchange = event => { ipad.fault = event.target.value; };
}
async function demonstrate() {
  const run = ++playing;
  const pace = calm ? 0.4 : 1;
  const going = () => run === playing;
  $("demo").textContent = "お手本が動いています";
  while (going() && state.gesture) {
    const id = state.gesture.id;
    const hand = HANDS[id];
    if (!hand) break;
    if (state.standing === "failed") break;
    ipad.demo = [];
    await hand({
      ipad, going,
      wait: time => wait(time * pace),
      choose: (question, choice) => { answers[question] = choice; step({ op: "answer", question, choice }); paint(); },
    });
    for (let n = 0; n < 40 && going() && state.gesture?.id === id && state.standing !== "failed"; n++) await wait(100);
    if (state.gesture?.id === id) break;
    await wait(500 * pace);
  }
  if (going()) { ipad.demo = null; draw(); }
  $("demo").textContent = "お手本の手で進める";
}

try {
  judge = await loadJudge();
  start();
  listen();
  draw();
  // Repaint only when something can be seen to have changed: a button must not move under a finger.
  let shown = "";
  setInterval(() => {
    step({ op: "tick" });
    const face = JSON.stringify([state.claims, state.standing, state.at, state.attempt]);
    if (face !== shown) { shown = face; paint(); }
    showTape();
  }, 120);
} catch (error) {
  $("card").replaceChildren(make("p", { textContent: `判定器を読み込めませんでした（${error.message}）。下の一覧は使えます。` }));
}
showItems();
showQuestions();
