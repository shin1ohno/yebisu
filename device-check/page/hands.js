// The demonstration's hands, one per gesture of the first ten minutes. They
// only press, convert, turn and tap; what comes of it is up to the iPad and the
// judge. The conversions are what the iPad's own input method offers for these
// readings.
const KEY = 55; // milliseconds between two keys

async function type(hand, text, pace = KEY) {
  for (const key of text) {
    if (!hand.going()) return;
    hand.ipad.key(key);
    await hand.wait(pace);
    hand.ipad.key(key, { up: true });
  }
}
async function press(hand, key, options = {}) {
  hand.ipad.key(key, options);
  await hand.wait(90);
  hand.ipad.key(key, { ...options, up: true });
  await hand.wait(160);
}
// Romaji keys go to the input method; the marked text grows as it does on the iPad.
async function compose(hand, kana, clauses, { select, candidates = [] } = {}) {
  let shown = "";
  for (const letter of kana) {
    if (!hand.going()) return [];
    shown += letter;
    hand.ipad.setMark(shown, [shown.length, shown.length]);
    hand.ipad.held.add("k");
    await hand.wait(70);
    hand.ipad.key("k", { up: true });
  }
  await hand.wait(350);
  if (!clauses) return [0, 0];
  const text = clauses.join("");
  hand.ipad.setMark(text, [0, clauses[0].length]);
  await hand.wait(450);
  let from = 0;
  for (let index = 0; index <= select; index++) {
    if (!hand.going()) return [];
    if (index === select) hand.ipad.demo = candidates;
    hand.ipad.setMark(text, [from, from + clauses[index].length]);
    await hand.wait(350);
    from += clauses[index].length;
  }
  await hand.wait(700);
  return [from - clauses[select].length, from];
}
async function confirm(hand) {
  if (!hand.going()) return;
  const text = hand.ipad.mark?.text;
  hand.ipad.demo = [];
  if (text) hand.ipad.confirm(text);
  hand.ipad.held.add("enter");
  await hand.wait(80);
  hand.ipad.key("Enter", { up: true });
  await hand.wait(250);
}
// What a person in front of this iPad would answer about the candidate window.
const beside = hand => (hand.ipad.fault === "caret" ? "cursor" : "clause");
const lastLines = (hand, pane) => hand.ipad.shell(pane).lines;

export const HANDS = {
  "start.build": async hand => hand.wait(400),
  "keys.printf": async hand => {
    hand.ipad.tap();
    await type(hand, "printf 'M1-once\\n'z");
    await press(hand, "Backspace");
    await press(hand, "Enter");
    const lines = lastLines(hand, "p1");
    const output = lines.filter(line => line === "M1-once").length;
    hand.choose("lines", output > 1 ? "output_twice" : output ? "one_each" : "no_output");
  },
  "keys.text": async hand => {
    await type(hand, "fresh-156; Kilo (maru), ok?");
    hand.choose("typed", { drop: "missing", double: "doubled" }[hand.ipad.fault] ?? "each_once");
  },
  "keys.emoji": async hand => {
    hand.ipad.insert("🌙");
    await hand.wait(300);
  },
  "keys.cat": async hand => {
    await type(hand, "nekox");
    await press(hand, "Backspace");
    await press(hand, "Enter");
    for (const key of ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"]) await press(hand, key);
    await press(hand, "c", { ctrl: true });
    const rows = lastLines(hand, "p1").filter(line => line === "neko").length;
    hand.choose("neko", { 0: "none", 1: "one", 2: "two" }[rows] ?? "more");
    hand.choose("after", "prompt");
  },
  "keys.arrow_held": async hand => {
    hand.ipad.key("ArrowUp");
    await hand.wait(400);
    for (let n = 0; n < 18 && hand.going(); n++) {
      hand.ipad.key("ArrowUp", { repeat: true });
      await hand.wait(60);
    }
    hand.ipad.key("ArrowUp", { up: true });
    await hand.wait(500);
  },
  "keys.ctrl_held": async hand => {
    hand.ipad.key("g", { ctrl: true });
    await hand.wait(400);
    for (let n = 0; n < 7 && hand.going(); n++) {
      hand.ipad.key("g", { ctrl: true, repeat: true });
      await hand.wait(70);
    }
    // Control is up first, so the release of G carries no modifier.
    hand.ipad.key("g", { up: true, released: true });
    await hand.wait(300);
    await press(hand, "j");
  },
  "keys.escape": async hand => {
    await press(hand, "i");
    await press(hand, "k");
    await press(hand, "Escape");
    hand.choose("mode", hand.ipad.shell("p1").insert ? "insert" : "normal");
  },
  "ime.sentence": async hand => {
    await compose(hand, "きょうはにほんごをにゅうりょくする", ["今日は", "日本語を", "入力する"], { select: 1, candidates: ["日本語を", "二本後を", "ニホンゴを"] });
    const seen = beside(hand);
    await confirm(hand);
    hand.choose("candidates", seen);
    hand.choose("text", "whole");
  },
  "ime.rotate": async hand => {
    await compose(hand, "あしたはとうきょうへしゅっちょうする", ["明日は", "東京へ", "出張する"], { select: 1, candidates: ["東京へ", "投去へ", "トウキョウへ"] });
    const answers = {};
    for (const side of ["landscape", "portrait"]) {
      if (!hand.going()) return;
      hand.ipad.rotate();
      await hand.wait(1100);
      answers[side] = hand.ipad.mark ? beside(hand) : "missing";
    }
    await confirm(hand);
    hand.choose("landscape", answers.landscape);
    hand.choose("portrait", answers.portrait);
    hand.choose("text", answers.landscape === "missing" ? "neither" : "both");
  },
  "ime.emoji_clause": async hand => {
    await compose(hand, "かなえがおへんかん", ["かな", "😀", "変換"], { select: 1, candidates: ["😀", "笑顔", "えがお"] });
    hand.ipad.demo = [];
    hand.ipad.held.add("backspace");
    hand.ipad.setMark("かな変換", [2, 2]);
    await hand.wait(120);
    hand.ipad.key("Backspace", { up: true });
    await hand.wait(500);
    hand.ipad.setMark("かなも変換", [3, 3]);
    await hand.wait(500);
    await confirm(hand);
  },
  "ime.escape": async hand => {
    await compose(hand, "けしてください");
    if (!hand.going()) return;
    hand.ipad.held.add("escape");
    hand.ipad.setMark("", null);
    await hand.wait(90);
    hand.ipad.key("Escape", { up: true });
    await hand.wait(600);
    await press(hand, "Escape");
    hand.choose("text", "gone");
  },
  "ime.pane_switch": async hand => {
    await compose(hand, "ふるいきろく", ["古い", "記録"], { select: 1, candidates: ["記録", "基六"] });
    for (let n = 0; n < 120 && hand.ipad.mark && hand.going(); n++) await hand.wait(100);
    const gone = !hand.ipad.mark;
    await hand.wait(700);
    if (hand.ipad.fault === "leak") hand.ipad.confirm("古い記録");
    await press(hand, "Enter");
    hand.ipad.tap();
    await hand.wait(300);
    await compose(hand, "あたらしいぶんしょう", ["新しい", "文章"], { select: 1, candidates: ["文章", "分掌"] });
    await confirm(hand);
    hand.choose("text", gone ? "gone" : "old");
  },
  "ime.right_edge": async hand => {
    await compose(hand, "みぎはしまでながいぶんをへんかんしてみる", ["右端まで", "長い文を", "変換して", "みる"], { select: 1, candidates: ["長い文を", "永い文を"] });
    const seen = beside(hand);
    await confirm(hand);
    hand.choose("candidates", seen);
    hand.choose("text", "whole");
  },
};
