// The page: one keyboard, two views, the controls and the readouts.

import init from "../term/term.js";
import { Keyboard } from "./input.js";
import { Lab } from "./lab.js";
import { fetchAll } from "./load.js";
import { FONT, Renderer } from "./render.js";
import { Player, parse } from "./replay.js";
import { showAsks, showNumbers, showSealed } from "./report.js";
import { Machine } from "./vm.js";
import { TRIES, perform } from "./tries.js";

const $ = (id) => document.getElementById(id);
const base = new URL("..", import.meta.url);
const file = (name) => new URL(name, base).href;
const load = async (name) => (await fetch(file(name))).json();

const area = $("keyboard");
const views = ["old", "new"].map((name) => ({
  name,
  screen: $(name).querySelector(".screen"),
  last: $(name).querySelector(".last"),
  list: $(name).querySelector("dl"),
  renderer: new Renderer($(name).querySelector("canvas"), name === "new" ? "#ff4f00" : "#c9ccd1"),
}));

const lab = new Lab({ wake, write: (bytes) => machine.input(bytes) });
const machine = new Machine({
  output(bytes) {
    if (!live()) return;
    const replies = lab.output(bytes);
    if (replies.length) machine.answer(replies);
  },
  tty: (state) => live() && lab.tty(state),
  done: (count) => live() && lab.done(count),
  failed: (reason) => fail(reason),
});

let ready = false;
let player = null;
let marked = "";
/** The view that was touched last: input method windows open at its caret. */
let anchor = views[1];
let size = { cols: 0, rows: 0 };
/** Counts what the visitor did, so that typing for them stops at once. */
let acts = 0;

const live = () => player === null;
const focused = () => document.activeElement === area;

// Time ----------------------------------------------------------------------

let timer = 0;
let frame = 0;

/** Looks at the lab again with the next picture of the display. */
function wake() {
  if (!frame) frame = requestAnimationFrame(show);
}

function pump() {
  player?.pump();
  lab.pump();
}

function plan() {
  clearTimeout(timer);
  let due = lab.clock.until(Math.min(lab.next(), player?.next() ?? Infinity));
  if (waitingSince() !== null || (player && lab.clock.rate > 0)) due = Math.min(due, 100);
  if (due === Infinity) return;
  timer = setTimeout(() => {
    pump();
    wake();
  }, due);
}

function show() {
  frame = 0;
  if (!ready) return;
  pump();
  if (lab.dirty || paint) {
    paint = false;
    lab.compose();
    for (const view of views) {
      view.renderer.draw(lab[view.name].shown, { focused: focused() && live(), marked });
    }
    lab.drawn();
    placeKeyboard();
  }
  if (lab.judge()) showReadouts();
  showState();
  plan();
}

/** Something beside the screens changed: focus, marked text, size. */
let paint = true;
function repaint() {
  paint = true;
  wake();
}

// Readouts ------------------------------------------------------------------

const ms = (value) => (value === null ? "–" : `${value.toFixed(value < 100 ? 1 : 0)} ms`);
const ROWS = [
  ["p50", "中央値"],
  ["p95", "95%点"],
  ["wrong", "違う文字"],
  ["same", "サーバーと"],
];
for (const view of views) {
  view.cells = Object.fromEntries(
    ROWS.map(([id, label]) => {
      const row = document.createElement("div");
      const [name, value] = [document.createElement("dt"), document.createElement("dd")];
      name.textContent = label;
      value.id = `${view.name}-${id}`;
      row.append(name, value);
      view.list.append(row);
      return [id, value];
    }),
  );
}

function put(element, value) {
  if (element.textContent !== value) element.textContent = value;
}

function showReadouts() {
  for (const view of views) {
    const numbers = lab[view.name].record.numbers();
    put(view.last, ms(numbers.last));
    put(view.cells.p50, ms(numbers.p50));
    put(view.cells.p95, ms(numbers.p95));
    put(view.cells.wrong, numbers.keys ? `${numbers.wrong} / ${numbers.keys}打` : "–");
  }
}

const waitingSince = () => (ready ? (lab.new.term.waiting_since() ?? null) : null);

function showState() {
  const now = lab.clock.now();
  const settled = lab.idle && !lab.dirty;
  for (const view of views) {
    const count = settled ? lab[view.name].shown.difference(lab.truths.screen) : null;
    put(view.cells.same, count === null ? "受信中" : count === 0 ? "一致" : `${count}文字違う`);
  }
  const since = waitingSince();
  const late = since !== null && now - since > lab.network.rtt + 450;
  const count = late ? lab.new.shown.unconfirmed() : 0;
  const seconds = late ? ((now - since) / 1000).toFixed(1) : "";
  put($("unconfirmed"), count ? `未確定 ${count}文字・${seconds}秒前から` : "");
  if (player) {
    $("position").value = player.end ? player.position / player.end : 0;
    const total = Math.floor(player.position / 1000);
    put($("clock"), `${Math.floor(total / 60)}:${String(total % 60).padStart(2, "0")}`);
    if (player.done && lab.clock.rate > 0) setPlaying(false);
  }
}

function clearReadouts() {
  if (!ready) return;
  lab.clearNumbers();
  showReadouts();
}

// Size ----------------------------------------------------------------------

const touch = matchMedia("(pointer: coarse)").matches;
/** Heights beside the rows of the terminals, in CSS pixels (css/page.css). */
const CAPTION = 34;
const PADDING = 20;
const KEYS = 56;
/** Less than this is a browser's own bar, not a software keyboard. */
const LEAST_KEYBOARD = 120;

/** How much a software keyboard leaves of the page, if one is known to be up. */
function heightAboveKeyboard() {
  const seen = window.visualViewport;
  if (!touch || !seen || !focused() || seen.scale > 1.01) return null;
  return window.innerHeight - seen.height > LEAST_KEYBOARD ? seen.height : null;
}

/** Rows of a terminal: what the page has room for, or what stays in sight. */
function rowsFor(cell, above) {
  const stacked = window.innerWidth < 680;
  const usual = stacked ? 11 : window.innerWidth < 1000 ? 17 : touch ? 14 : 20;
  if (above === null) return usual;
  const count = stacked ? 2 : 1;
  const room = above - KEYS - count * (CAPTION + PADDING) - 8 * count;
  return Math.max(4, Math.min(usual, Math.floor(room / count / cell)));
}

function layout() {
  const width = views[0].screen.clientWidth - PADDING;
  const above = heightAboveKeyboard();
  document.body.classList.toggle("typing", above !== null);
  const metrics = Renderer.measure(13);
  const rows = rowsFor(metrics.height, above);
  const height = rows * metrics.height;
  size = { cols: Math.max(20, Math.floor(width / metrics.width)), rows };
  if (player) {
    // A recording keeps its own size: smaller type, then a part of it.
    const { cols, rows: all } = player.recording.header;
    const small = Renderer.measure(Math.max(10, Math.min(13, (13 * width) / (cols * metrics.width))));
    // A little more height when the whole recording then fits.
    const room = all * small.height <= height * 1.15 ? all : Math.floor(height / small.height);
    const part = { cols: Math.min(cols, Math.floor(width / small.width)), rows: Math.min(all, room) };
    for (const view of views) view.renderer.layout(small, part.cols, part.rows);
  } else {
    for (const view of views) view.renderer.layout(metrics, size.cols, size.rows);
    if (ready && (lab.cols !== size.cols || lab.rows !== size.rows)) {
      lab.resize(size.cols, size.rows);
      machine.resize(size.cols, size.rows);
    }
  }
  repaint();
}

let resizing = 0;
function relayout() {
  clearTimeout(resizing);
  resizing = setTimeout(layout, 120);
}
const observer = new ResizeObserver(relayout);
// A software keyboard came, went or changed its height.
window.visualViewport?.addEventListener("resize", () => {
  clearTimeout(resizing);
  resizing = setTimeout(() => {
    layout();
    if (heightAboveKeyboard() !== null) $("pair").scrollIntoView({ block: "start" });
  }, 120);
});

// Typing --------------------------------------------------------------------

const keyboard = new Keyboard(area, {
  event(event, stamp) {
    if (!ready || !live()) return;
    acts++;
    lab.press(event, stamp);
  },
  marked(value) {
    marked = value;
    // Wide characters take two columns here too, so that the input method's
    // own window opens where the text on the terminal ends.
    const { metrics } = anchor.renderer;
    const wide = value && [...value].every((character) => character > "\u2e7f");
    area.style.letterSpacing = wide ? `${(2 * metrics.width * AREA_PX) / metrics.size - AREA_PX}px` : "0";
    repaint();
  },
  control: (on) => $("key-ctrl").setAttribute("aria-pressed", String(on)),
});

/**
 * The text area sits on the caret, in the size of the terminal's letters, so
 * that an input method opens its candidates next to it. Its own font stays at
 * 16 px and is scaled: Safari zooms into anything smaller.
 */
const AREA_PX = 16;
function placeKeyboard() {
  const { caret } = lab[anchor.name].shown;
  const { metrics, origin } = anchor.renderer;
  const scale = metrics.size / AREA_PX;
  const pair = $("pair").getBoundingClientRect();
  const canvas = anchor.renderer.canvas.getBoundingClientRect();
  const left = canvas.left - pair.left + Math.max(0, (caret?.x ?? 0) - origin.x) * metrics.width;
  const top = canvas.top - pair.top + Math.max(0, (caret?.y ?? 0) - origin.y) * metrics.height;
  const room = canvas.right - pair.left - left;
  Object.assign(area.style, {
    left: `${left}px`,
    top: `${top}px`,
    width: `${Math.max(metrics.width, room) / scale}px`,
    height: `${metrics.height / scale}px`,
    lineHeight: `${metrics.height / scale}px`,
    transform: `scale(${scale})`,
  });
}

const focusArea = () => area.focus({ preventScroll: true });

for (const view of views) {
  view.screen.addEventListener("click", () => {
    if (!live()) return;
    anchor = view;
    focusArea();
    if (touch) $("pair").scrollIntoView({ block: "start" });
    repaint();
  });
}
area.addEventListener("focus", repaint);
area.addEventListener("blur", () => {
  repaint();
  if (document.body.classList.contains("typing")) relayout();
});
for (const button of $("keys").querySelectorAll("button")) {
  // Keeps the focus, and with it the software keyboard, where it is.
  button.addEventListener("pointerdown", (event) => event.preventDefault());
  button.addEventListener("click", (event) => {
    focusArea();
    if (button.dataset.key) keyboard.tap(button.dataset.key, event.timeStamp);
    else keyboard.setControl(!keyboard.controlNext);
  });
}

for (const button of document.querySelectorAll("[data-try]")) {
  button.addEventListener("click", async () => {
    if (!live()) await choose("live");
    $("bench").scrollIntoView({ block: "start" });
    focusArea();
    // A clean start, whatever ran before.
    restart();
    const run = acts;
    await perform(TRIES[button.dataset.try], {
      rtt: () => lab.network.rtt,
      go: () => acts === run && live(),
      press: (event) => lab.press(event, performance.now()),
    });
  });
}

// Controls ------------------------------------------------------------------

function restart() {
  acts++;
  if (player) {
    player.restart();
    setPlaying(true);
  } else {
    lab.open(size.cols, size.rows);
    machine.session(size.cols, size.rows);
  }
  showReadouts();
  repaint();
}

function setPlaying(on) {
  lab.clock.setRate(on ? Number($("speed").value) : 0);
  $("play").textContent = on ? "止める" : player?.done ? "もう一度" : "再生";
  wake();
}

const recordings = new Map();

async function choose(id) {
  acts++;
  const session = recordings.get(id);
  $("source").value = id;
  if (session && !session.recording) {
    const [bytes] = await fetchAll([{ url: file(session.file), size: session.size ?? 0 }], progress("録画"));
    session.recording = parse(new TextDecoder().decode(bytes));
    say("");
  }
  // The clock runs at the real pace again before anything is planned on it.
  lab.clock.setRate(1);
  lab.truths.told = !session;
  player = session ? new Player(lab, session.recording) : null;
  $("transport").hidden = !player;
  put(
    $("hint"),
    player
      ? "録画した打鍵を、同じ回線ごしに両方へ流しています。自分で打つには「本物の Linux」を選んでください。"
      : "端末を押すと打てます。打った文字は両方に届きます。",
  );
  for (const button of $("keys").querySelectorAll("button")) button.disabled = Boolean(player);
  layout();
  restart();
}

$("rtt").addEventListener("input", () => {
  lab.network.rtt = Number($("rtt").value);
  put($("rtt-value"), `${lab.network.rtt} ミリ秒`);
  clearReadouts();
  remember();
});
$("quality").addEventListener("change", () => {
  lab.network.setQuality($("quality").value, lab.clock.now());
  clearReadouts();
  wake();
  remember();
});
$("stall").addEventListener("pointerdown", (event) => event.preventDefault());
$("stall").addEventListener("click", () => {
  lab.network.stall(lab.clock.now(), 2000);
  if (live()) focusArea();
  wake();
});
$("restart").addEventListener("click", () => {
  restart();
  if (live()) focusArea();
});
$("source").addEventListener("change", () => choose($("source").value).catch(fail));
$("play").addEventListener("click", () => {
  if (player.done) restart();
  else setPlaying(lab.clock.rate === 0);
});
$("speed").addEventListener("change", () => setPlaying(true));

/** The chosen line is kept in this browser only. */
const STORE = "typing-page";
function remember() {
  try {
    localStorage.setItem(STORE, JSON.stringify({ rtt: $("rtt").value, quality: $("quality").value }));
  } catch {
    // Without storage the page starts with its own values.
  }
}
function recall() {
  try {
    const kept = JSON.parse(localStorage.getItem(STORE) ?? "{}");
    if (kept.rtt >= 50 && kept.rtt <= 400) $("rtt").value = kept.rtt;
    if ([...$("quality").options].some((option) => option.value === kept.quality)) $("quality").value = kept.quality;
  } catch {
    // The same.
  }
  $("rtt").dispatchEvent(new Event("input"));
  $("quality").dispatchEvent(new Event("change"));
}

// Start ---------------------------------------------------------------------

function say(message) {
  $("loading").hidden = !message;
  put($("loading-text"), message);
  $("loading-bar").hidden = !message;
}

const mega = (bytes) => (bytes / 1e6).toFixed(1);
const progress = (what) => (done, total) => {
  $("loading").hidden = false;
  $("loading-bar").hidden = false;
  $("loading-bar").max = total || 1;
  $("loading-bar").value = done;
  put($("loading-text"), `${what}を読み込んでいます ${mega(done)} / ${mega(Math.max(done, total))} MB`);
};

function fail(error) {
  say(`動かせませんでした: ${error?.message ?? error}`);
  $("loading-bar").hidden = true;
}

/** The display's own pace, for the note on how times are read. */
function measureRefresh() {
  const times = [];
  const step = (at) => {
    times.push(at);
    if (times.length < 30) {
      requestAnimationFrame(step);
      return;
    }
    const gaps = times.slice(1).map((time, index) => time - times[index]).sort((a, b) => a - b);
    const gap = gaps[gaps.length >> 1];
    if (gap > 0) put($("refresh"), `この画面では最大${gap.toFixed(0)}ミリ秒`);
  };
  requestAnimationFrame(step);
}

async function start() {
  const reports = Promise.all([
    load("data/numbers.json").then((data) => showNumbers($("numbers"), data)),
    load("data/sealed.json").then((data) => showSealed($("sealed"), data)),
    load("data/asks.json").then((data) => showAsks($("asks"), data)),
    load("sessions/index.json").then(({ sessions }) => {
      for (const session of sessions) {
        recordings.set(session.id, session);
        $("source").add(new Option(`録画: ${session.title}`, session.id));
      }
    }),
  ]);
  const [manifest] = await Promise.all([
    load("manifest.json"),
    init({ module_or_path: file("term/term_bg.wasm") }),
    Promise.race([document.fonts.load(`13px ${FONT}`, "aあ│"), new Promise((done) => setTimeout(done, 1500))]).catch(() => {}),
  ]);
  put($("engine"), manifest.engine);
  layout();
  lab.open(size.cols, size.rows);
  ready = true;
  recall();
  showReadouts();
  repaint();
  await machine.load(manifest, progress("Linux "));
  say("");
  layout();
  restart();
  observer.observe($("pair"));
  if (!touch) focusArea();
  document.fonts.addEventListener("loadingdone", () => {
    for (const view of views) view.renderer.forget();
    layout();
  });
  measureRefresh();
  await reports;
}

// For the checks from outside (tests/check.cjs).
window.typingPage = { lab, machine, views, choose, isReady: () => ready };
start().catch(fail);
