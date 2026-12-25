// The measured results and the list of requests: both come from files that can
// be changed without touching the page (data/numbers.json as the lab writes
// it, data/sealed.json with the last judging on recordings no developer has
// seen, and data/asks.json).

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
  agents: "Claude Code、Codexなど",
  editors: "vimなどのエディター",
  programs: "ほかのプログラム",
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

/** One result with the word that says whether its target holds. */
function result(value, met) {
  return make("span", value, { class: met ? "met" : "missed" });
}

function visibleBar(group) {
  const bar = make("span", undefined, { class: "bar", "aria-hidden": "true" });
  const fill = make("i");
  fill.style.width = `${group.new.visible}%`;
  const goal = make("b");
  goal.style.left = `${TARGETS.visible}%`;
  bar.append(fill, goal);
  return bar;
}

/** The columns: title, a short title for a phone, and the nodes of a cell. */
const COLUMNS = [
  {
    title: "10ミリ秒以内に見えた打鍵",
    short: "10ミリ秒以内",
    cell: (group) => [result(`${share(group.new.visible)}%`, group.new.visible >= TARGETS.visible)],
    more: (group) => [visibleBar(group)],
  },
  {
    title: "違う文字(1,000打あたり)",
    short: "違う文字/千打",
    cell: (group) => [result(number(group.new.wrong, 1), group.new.wrong < TARGETS.wrong)],
  },
  {
    title: "漏れた文字",
    cell: (group) => [
      result(number(group.new.leaked), group.new.leaked <= TARGETS.leaked),
      ...(group.new.secret ? [make("small", ` / ${number(group.new.secret)}打`)] : []),
    ],
  },
  { title: "最終画面の差", cell: (group) => [result(number(group.new.final), group.new.final <= TARGETS.final)] },
  {
    title: "中央値 前の版 → 新しい版",
    cell: (group) => [`${number(group.old.median)} → ${number(group.new.median, 1)} ms`],
  },
];
/** On a phone these two stay in sight; the others open with the program. */
const SHORT = COLUMNS.filter(({ short }) => short);

const nameOfGroup = (group) => PROGRAMS[group.id] ?? group.name;

function tableOf(groups) {
  const table = make("table");
  const head = make("tr");
  head.append(...["プログラム", ...COLUMNS.map(({ title }) => title)].map((title) => make("th", title, { scope: "col" })));
  table.append(make("thead"), make("tbody"));
  table.tHead.append(head);
  for (const group of groups) {
    const row = make("tr");
    row.append(make("th", nameOfGroup(group), { scope: "row" }));
    for (const { cell, more } of COLUMNS) {
      const place = make("td");
      place.append(...cell(group), ...(more?.(group) ?? []));
      row.append(place);
    }
    table.tBodies[0].append(row);
  }
  return table;
}

/** The same for a phone: a line for each program, and the rest behind it. */
function listOf(groups) {
  const list = make("div", undefined, { class: "groups" });
  const head = make("div", undefined, { class: "line head" });
  head.append(...["プログラム", ...SHORT.map(({ short }) => short)].map((title) => make("span", title)));
  list.append(head);
  for (const group of groups) {
    const one = make("details");
    one.open = group.id === "all";
    const line = make("summary", undefined, { class: "line" });
    line.append(make("strong", nameOfGroup(group)));
    for (const { cell } of SHORT) {
      const place = make("span");
      place.append(...cell(group));
      line.append(place);
    }
    const rest = make("dl");
    for (const { title, cell } of COLUMNS.filter(({ short }) => !short)) {
      const pair = make("div");
      const value = make("dd");
      value.append(...cell(group));
      pair.append(make("dt", title), value);
      rest.append(pair);
    }
    one.append(line, visibleBar(group), rest);
    list.append(one);
  }
  return list;
}

const phone = matchMedia("(max-width: 679px)");

/** Shows the groups in the form that fits the screen, now and when it turns. */
function drawGroups(place, groupsNow) {
  const draw = () => place.replaceChildren(phone.matches ? listOf(groupsNow()) : tableOf(groupsNow()));
  phone.addEventListener("change", draw);
  draw();
  return draw;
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
  const results = make("div");
  const chosen = () => choices.find(([id]) => id === select.value)[2];
  const draw = drawGroups(results, chosen);
  const show = () => {
    said.textContent = finding(chosen());
    draw();
  };
  select.addEventListener("change", show);
  show();

  const all = data.nets[0].groups.find((group) => group.id === "all");
  const notes = [
    `開発に使った録画${number(data.sessions)}本(入力欄の${number(all.new.input_keys)}打)での結果です。合わせ込んだ相手なので、上の判定より良く出ます。`,
    `同じ録画を、前の版(${data.old.commit})と新しい版(${data.new.engine_commit})に流して比べました。前の版で10ミリ秒以内に見えた打鍵は最大${share(Math.max(...data.nets.map(({ groups }) => groups.find(({ id }) => id === "all").old.visible_percent)))}%です。`,
    "棒の縦線が目標の95%です。時間には、画面1回分の書き換え(8.3ミリ秒)を含みます。",
  ];
  place.append(said, field, results, make("p", notes.join(""), { class: "note" }));
}

/** The last judging on recordings that nobody who writes the engine has seen. */
export function showSealed(place, data) {
  const groups = data.groups.map(({ id, median, old_median, ...measured }) => ({
    id,
    old: { median: old_median },
    new: { ...measured, median },
  }));
  const results = make("div");
  const notes = [
    `開発する側に見せていない録画${number(data.sessions)}本を、${number(data.networks)}種類の回線に流した合計(入力欄の${number(data.input_keys)}打)です。`,
    `${number(data.programs_rated)}個のプログラムのうち${number(data.programs_below_90)}個で、見えた割合が90%を下回りました。`,
    `判定した版は${data.commit}、比べた前の版は${data.old_commit}です。中央値は、一番悪い回線での値です。`,
  ];
  place.replaceChildren(
    make("p", `${number(data.judging)}回目の判定(全${number(data.of)}回まで)。${finding(groups)}`, { class: "finding" }),
    results,
    make("p", notes.join(""), { class: "note" }),
  );
  drawGroups(results, () => groups);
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
