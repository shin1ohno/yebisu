// The measured results and the list of requests: both come from files that can
// be changed without touching the page (data/numbers.json as the lab writes
// it, and data/asks.json).

const TARGETS = { visible: 95, wrong: 1, leaked: 0, final: 0 };

const PROGRAMS = {
  all: "すべて",
  claude: "Claude Code",
  codex: "Codex",
  vim: "vim",
  shells: "シェル",
  others: "ほかのエディターと入力欄",
  japanese: "日本語の確定文字",
  passwords: "パスワード入力の前後",
};
const KINDS = { lossy: "、揺れと損失1%", stall: "、ときどき停止" };

const make = (tag, text, attributes = {}) => {
  const element = document.createElement(tag);
  if (text !== undefined) element.textContent = text;
  for (const [name, value] of Object.entries(attributes)) element.setAttribute(name, value);
  return element;
};

const number = (value, digits = 0) =>
  Number(value).toLocaleString("ja-JP", { minimumFractionDigits: digits, maximumFractionDigits: digits });

/** 94.96 must not read as 95.0: a share is cut, never rounded up. */
const share = (value) => number(Math.floor(value * 10) / 10, 1);

function nameOf(net) {
  const kind = net.net.split("-")[1]?.split("@")[0];
  return `往復${net.rtt_ms}ミリ秒${KINDS[kind] ?? ""}`;
}

/** The worst of several measurements of one group, target by target. */
function worst(groups) {
  const most = (pick) => Math.max(...groups.map(pick));
  return {
    ...groups[0],
    old: { visible: most(({ old }) => old.visible_percent), median: most(({ old }) => old.first_ms_p50) },
    new: {
      visible: Math.min(...groups.map((group) => group.new.visible_percent)),
      median: most((group) => group.new.first_ms_p50),
      wrong: most((group) => group.new.wrong_per_1000),
      leaked: most((group) => group.new.leaked),
      final: most((group) => group.new.final_cells_guessed + group.new.final_cells_server),
      input: groups[0].new.input_keys,
      secret: groups[0].new.secret_keys,
    },
  };
}

function visibleCell(group) {
  const cell = make("td", undefined, { "data-label": "10ミリ秒以内に見えた打鍵" });
  const met = group.new.visible >= TARGETS.visible;
  const value = make("span", `${share(group.new.visible)}%`, { class: met ? "met" : "missed" });
  const bar = make("span", undefined, { class: "bar", "aria-hidden": "true" });
  const fill = make("i");
  fill.style.width = `${group.new.visible}%`;
  const goal = make("b");
  goal.style.left = `${TARGETS.visible}%`;
  bar.append(fill, goal);
  cell.append(value, bar);
  return cell;
}

function countCell(label, value, met, digits = 0, rest = "") {
  const cell = make("td", undefined, { "data-label": label });
  cell.append(make("span", number(value, digits), { class: met ? "met" : "missed" }));
  if (rest) cell.append(make("small", rest));
  return cell;
}

function bodyOf(groups) {
  const body = make("tbody");
  for (const group of groups) {
    const row = make("tr");
    row.append(
      make("th", PROGRAMS[group.id] ?? group.name, { scope: "row" }),
      visibleCell(group),
      countCell("違う文字(1,000打あたり)", group.new.wrong, group.new.wrong < TARGETS.wrong, 1),
      countCell("漏れた文字", group.new.leaked, group.new.leaked <= TARGETS.leaked, 0, group.new.secret ? ` / ${number(group.new.secret)}打` : ""),
      countCell("最終画面の差", group.new.final, group.new.final <= TARGETS.final),
      make("td", `${number(group.old.median)} → ${number(group.new.median, 1)} ms`, { "data-label": "中央値 前の版 → 新しい版" }),
    );
    body.append(row);
  }
  return body;
}

/** What the numbers say, in one sentence made from them. */
function finding(groups) {
  const all = groups.find((group) => group.id === "all") ?? groups[0];
  const misses = [
    all.new.visible < TARGETS.visible && `10ミリ秒以内に見えた打鍵は${share(all.new.visible)}%(目標95%)`,
    all.new.wrong >= TARGETS.wrong && `違う文字は1,000打に${number(all.new.wrong, 1)}回(目標1回未満)`,
    all.new.leaked > TARGETS.leaked && `パスワード入力で${number(all.new.leaked)}打の漏れ(目標0)`,
    all.new.final > TARGETS.final && `最終画面に${number(all.new.final)}文字の差(目標0)`,
  ].filter(Boolean);
  return misses.length ? `目標にはまだ届いていません。${misses.join("、")}です。` : "この条件では、すべての目標を満たしています。";
}

export function showNumbers(place, data) {
  place.replaceChildren();
  if (!data.nets?.length) {
    place.append(make("p", "まだ載せる結果がありません。実際のプログラムを録画して測ったあと、ここに表が出ます。"));
    return;
  }
  const choices = [
    ["worst", "すべての回線で一番悪い値", data.nets[0].groups.map(({ id }) => worst(data.nets.flatMap(({ groups }) => groups.filter((group) => group.id === id))))],
    ...data.nets.map((net) => [net.net, nameOf(net), net.groups.map((group) => worst([group]))]),
  ].map(([id, title, groups]) => [id, title, groups.toSorted((a, b) => (b.id === "all") - (a.id === "all"))]);

  const field = make("div", undefined, { class: "field" });
  const select = make("select", undefined, { id: "numbers-net" });
  for (const [id, title] of choices) select.append(new Option(title, id));
  field.append(make("label", "回線", { for: "numbers-net" }), select);
  const said = make("p", "", { class: "finding", role: "status" });
  const table = make("table", undefined, { class: "stack" });
  const head = make("tr");
  for (const title of ["プログラム", "10ミリ秒以内に見えた打鍵", "違う文字(1,000打あたり)", "漏れた文字", "最終画面の差", "中央値 前の版 → 新しい版"]) {
    head.append(make("th", title, { scope: "col" }));
  }
  table.append(make("thead"));
  table.tHead.append(head);
  const show = () => {
    const [, , groups] = choices.find(([id]) => id === select.value);
    said.textContent = finding(groups);
    table.tBodies[0]?.remove();
    table.append(bodyOf(groups));
  };
  select.addEventListener("change", show);
  show();

  const all = data.nets[0].groups.find((group) => group.id === "all");
  const notes = [
    `これは開発用の録画${number(data.sessions)}本(入力欄の${number(all.new.input_keys)}打)での結果で、最後の確認に使う未公開の録画の結果ではありません。`,
    `同じ録画を、前の版(${data.old.commit})と新しい版(${data.new.engine_commit})に流して比べました。前の版で10ミリ秒以内に見えた打鍵は最大${share(Math.max(...data.nets.map(({ groups }) => groups.find(({ id }) => id === "all").old.visible_percent)))}%です。`,
    "棒の縦線が目標の95%です。時間には、画面1回分の書き換え(8.3ミリ秒)を含みます。",
  ];
  place.append(said, field, table, make("p", notes.join(""), { class: "note" }));
}

export function showAsks(place, data) {
  place.replaceChildren();
  if (data.items?.length) {
    const list = make("ol");
    for (const item of data.items) {
      const line = make("li");
      line.append(make("h3", item.title));
      if (item.body) line.append(make("p", item.body));
      list.append(line);
    }
    place.append(list);
  }
  if (data.note) place.append(make("p", data.note, { class: "note" }));
}
