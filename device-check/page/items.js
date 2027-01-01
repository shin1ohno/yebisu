// Every observation of the written checks, with its state and evidence.
const $ = id => document.getElementById(id);
const make = (tag, props = {}, ...children) => {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children.filter(child => child != null && child !== false));
  return node;
};
export const STATES = {
  proven: "機械で証明済み", passed: "実機で合格", failed: "実機で不合格", session: "手で確かめる",
  automatic: "実機で自動", host: "ホストが要る", planned: "手が要る（案内は未作成）", to_prove: "証明を作る", decision: "判断が要る", retired: "対象外（理由つき）", open: "仕分け中",
};
const TOPICS = {
  ime: "日本語入力", keyboard: "キーボード", shortcut: "ショートカット", touch: "指の操作", selection: "選択", clipboard: "コピーと貼り付け",
  image_paste: "画像の貼り付け", menu: "メニュー", layout: "配置", render: "描画", board: "ホスト一覧", search: "検索", palette: "パレット", settings: "設定",
  panes: "ペイン", hosts: "ホスト", ssh: "SSH", keys: "鍵", lifecycle: "中断と復帰", reconnect: "再接続", navigation: "移動", find: "端末内検索",
  links: "リンク", scrollback: "履歴", logging: "記録", signing: "署名", performance: "速さ", theme: "配色", notification: "通知",
};
const PAGE = 60;

export async function showItems() {
  let rows;
  try {
    rows = await (await fetch("items.json")).json();
  } catch {
    $("list").replaceChildren(make("p", { textContent: "一覧を読み込めませんでした。ページを開き直してください。" }));
    return;
  }
  const count = Object.fromEntries(Object.keys(STATES).map(state => [state, rows.filter(row => row.s === state).length]));
  const steps = new Set(rows.map(row => row.p)).size;
  const share = number => `${(100 * number / rows.length).toFixed(1)}%`;
  $("total").textContent = `文書の${steps}手順は、単一の観察にすると${rows.length.toLocaleString("ja")}件です。`;
  for (const [id, states] of [["f-machine", ["proven"]], ["f-hand", ["session", "host", "planned"]], ["f-device", ["passed"]]]) {
    $(id).textContent = states.reduce((sum, state) => sum + count[state], 0).toLocaleString("ja");
  }
  const most = Math.max(...Object.values(count));
  let state = "";
  let shown = PAGE;
  const bars = Object.entries(STATES).filter(([key]) => count[key]).map(([key, label]) => {
    const button = make("button", { type: "button" }, make("span", { textContent: label }),
      make("i", { className: `s-${key}` }), make("span", { textContent: `${count[key].toLocaleString("ja")}件 ${share(count[key])}` }));
    button.children[1].style.width = `${100 * count[key] / most}%`;
    button.setAttribute("aria-pressed", "false");
    button.onclick = () => {
      state = state === key ? "" : key;
      for (const other of bars) other.setAttribute("aria-pressed", String(other === button && state !== ""));
      list();
    };
    return button;
  });
  $("bars").replaceChildren(...bars);
  $("topic").append(...Object.entries(TOPICS).filter(([key]) => rows.some(row => row.t.includes(key))).map(([value, textContent]) => make("option", { value, textContent })));
  const list = (keep = false) => {
    if (!keep) shown = PAGE;
    const words = $("find").value.trim().toLowerCase().split(/\s+/).filter(Boolean);
    const topic = $("topic").value;
    const found = rows.filter(row => (!state || row.s === state) && (!topic || row.t.includes(topic))
      && words.every(word => `${row.i} ${row.j} ${row.q} ${row.h} ${row.f}`.toLowerCase().includes(word)));
    $("found").textContent = `${found.length.toLocaleString("ja")}件`;
    $("list").replaceChildren(...found.slice(0, shown).map(entry));
    $("more").hidden = found.length <= shown;
  };
  const entry = row => {
    const facts = [["原文", row.q], ["出典", `${row.f}　${row.h}`],
      row.e && ["証拠", row.e.join("\n")], row.b && ["壊し方", row.b], row.g && ["確かめる動作", row.g.join("、")],
      row.a && ["同じ内容の項目", row.a], row.d && ["決めてほしいこと", row.d], row.r && ["実機の結果", row.r], row.n && ["記録した値", row.n], row.w && ["理由", row.w]].filter(Boolean);
    const details = make("details", { className: "item" }, make("summary", {},
      make("span", { className: `tag t-${row.s}`, textContent: STATES[row.s] }), make("span", { textContent: row.j }), make("small", { textContent: row.i })));
    details.addEventListener("toggle", () => {
      if (details.open && details.children.length === 1) {
        details.append(make("dl", {}, ...facts.flatMap(([name, text]) => [make("dt", { textContent: name }), Object.assign(make("dd", { textContent: text }), { style: "white-space:pre-line" })])));
      }
    });
    return details;
  };
  $("find").oninput = () => list();
  $("topic").onchange = () => list();
  $("more").onclick = () => { shown += PAGE; list(true); };
  list();
}
