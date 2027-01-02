{
  const $ = (id) => document.getElementById(id);
  const C = window.CONTENT;
  const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
  const OUTCOME = {
    applied: "ホストが受け取り、エージェントが再開しました。",
    started: "エージェントが再開しました。許可した処理を実行しています。",
    lost: "端末で先に答えられていました。この答えは使われていません。",
    unknown: "渡したあとの結果を確認できません。端末を見てください。",
    changed: "見ていた質問と、いま開いている質問が違います。答えは届いていません。",
    not_offered: "この質問にない答えです。届いていません。",
    needs_more_trust: "この答えには、アプリでのFace IDが要ります。届いていません。",
    unauthorized: "署名を確認できません。届いていません。",
    malformed: "形の正しくない要求です。届いていません。",
    host_unreachable: "ホストにつながりません。答えは届いていません。",
  };
  const CLOSED = {
    answered: "もう回答済みの質問です。答えは届いていません。",
    answered_at_terminal: "端末で回答済みの質問です。答えは届いていません。",
    expired: "期限の切れた質問です。答えは届いていません。",
    withdrawn: "取り下げられた質問です。答えは届いていません。",
    unknown_question: "ホストが知らない質問です。答えは届いていません。",
  };
  const say = (o) => (o.result === "closed" ? CLOSED[o.detail] : OUTCOME[o.result]) ?? o.result;

  $("phase").textContent = C.phase;
  $("figures").innerHTML = C.figures.map((f) => `<div><b>${esc(f.value)}</b><span>${esc(f.text)}</span></div>`).join("");
  $("todo").innerHTML = `<ol>${C.todo.map((t) => `<li>${t}</li>`).join("")}</ol>`;
  $("choices").innerHTML = C.choices.map((c) => `<div class="opt"><p><strong>${esc(c.title)}</strong><br>いまの設定：${esc(c.now)}</p><p>${esc(c.why)}</p></div>`).join("");
  $("open").innerHTML = C.open.map((t) => `<li>${esc(t)}</li>`).join("");
  $("foot").textContent = C.foot;
  $("screensnote").textContent = C.screensnote;
  $("shots").innerHTML = C.shots.map((s) => `<figure><img src="shots/${esc(s.file)}.webp" alt="${esc(s.text)}" class="${s.css ?? ""}" loading="lazy"><figcaption>${esc(s.text)}</figcaption></figure>`).join("");

  for (const button of document.querySelectorAll("[data-copy]")) {
    button.addEventListener("click", async () => {
      try { await navigator.clipboard.writeText($(button.dataset.copy).textContent); button.textContent = "コピーしました"; }
      catch { button.textContent = "選択してコピーしてください"; }
      setTimeout(() => { button.textContent = "コピー"; }, 2400);
    });
  }

  let call = null, scene = null, card = null, locked = true, worn = true, app = false, face = false, busy = false;
  let done = null, last = null, old = null, elsewhere = "";

  const show = (outcome) => { $("verdict").textContent = outcome ? say(outcome) : ""; };
  const log = (lines) => {
    for (const line of lines ?? []) {
      const { event, at_ms, seq, mono_ms, epoch, ...rest } = line;
      const item = document.createElement("li");
      const time = new Date(at_ms).toLocaleTimeString("ja-JP", { hour12: false });
      const facts = Object.entries(rest).filter(([, v]) => v !== null && v !== "").map(([k, v]) => `${k}=${String(typeof v === "object" ? JSON.stringify(v) : v).slice(0, 12)}`).join(" ");
      item.textContent = `${time} ${event} ${facts}`;
      $("record").prepend(item);
    }
  };

  const terminal = () => {
    $("term").innerHTML = scene ? scene.screen + (done ? `\n\n${done}` : "") : "  質問を選んでください。";
    const keys = card ? [["terminal", "端末で先に答える"]] : [];
    $("termkeys").innerHTML = keys.map(([id, label]) => `<button type="button" data-act="${id}">${label}</button>`).join("");
  };

  const numbered = (part) => part.choices.map((c, i) => `${i + 1}. ${c.label}`).join("\n");
  const allow = (c) => c.parts[0]?.choices.find((x) => x.effect === "allow");
  // The categories of docs/bell-contract.md, in their order: never an allowing action first.
  const actions = (c, where) => {
    const part = c.parts[0], out = [];
    if (!part) return [{ id: "open", label: "アプリで開く" }];
    if (c.reply !== "none") out.push({ id: "reply", label: where === "watch" ? "声で答える" : "文章で答える" });
    if (part.choices.some((x) => x.effect === "pick")) {
      part.choices.forEach((x, i) => out.push({ id: x.id, label: where === "app" ? x.label : String(i + 1), css: "yes" }));
      return out;
    }
    const yes = allow(c), no = part.choices.find((x) => x.effect === "deny");
    if (yes && (yes.need !== "presence" || where === "app")) out.push({ id: yes.id, label: yes.label, css: "yes" });
    else if (yes) out.push({ id: "open", label: "アプリで開く" });
    if (no) out.push({ id: no.id, label: no.label, css: "no" });
    return out;
  };
  const buttons = (c, where) => `<div class="acts">${actions(c, where).map((a) => `<button type="button" class="${a.css ?? ""}" data-where="${where}" data-act="${esc(a.id)}">${esc(a.label)}</button>`).join("")}</div><div class="say" id="say-${where}" hidden><input id="text-${where}" aria-label="返信" placeholder="${where === "watch" ? "（音声入力の代わり）" : "返信"}" maxlength="400"><button type="button" data-where="${where}" data-act="send">送る</button></div>`;
  const words = (c) => `<strong>${esc(c.title)}</strong>${esc(c.parts[0]?.text ?? "")}<pre>${esc(c.parts[0]?.choices.some((x) => x.effect === "pick") ? numbered(c.parts[0]) : c.body)}</pre>`;

  const fleet = () => {
    const waiting = card ? 1 : 0;
    return `<div class="fleet"><strong>${waiting ? "1件が待っています" : "全員作業中"}</strong>待機 ${waiting}・作業 ${3 - waiting}・完了 1<div class="bars">${card ? '<span style="background:#bf616a"></span>' : ""}${'<span style="background:#88c0d0"></span>'.repeat(3 - waiting)}<span style="background:#a3be8c"></span></div></div>`;
  };
  const phone = () => {
    const now = new Date();
    let notice = "";
    if (card) notice = `<div class="note"><header><span>yebisu・${esc(card.agent)}・${esc(card.place)}</span><span>今</span></header>${words(card)}${buttons(card, "phone")}</div>`;
    else if (elsewhere) notice = `<div class="note quiet"><header><span>yebisu</span><span>今</span></header>${esc(elsewhere)}</div>`;
    const body = app && card
      ? `<div class="app"><button type="button" class="back" data-act="close">ロック画面へ戻る</button><h4>${esc(card.title)}</h4><p>${esc(card.host_name)}・${esc(card.agent)}・${esc(card.place)}</p><p>${esc(card.parts[0]?.text ?? "")}</p><pre>${evidence()}</pre>${buttons(card, "app")}</div>` : "";
    $("phone").innerHTML = `<div class="clock">${now.getHours()}:${String(now.getMinutes()).padStart(2, "0")}</div><div class="day">${now.toLocaleDateString("ja-JP", { month: "long", day: "numeric", weekday: "long" })}</div>${fleet()}${notice}${body}`;
    $("lock").textContent = locked ? "ロック中" : "ロック解除済み";
    $("lock").setAttribute("aria-pressed", String(locked));
  };
  let proof = "";
  const evidence = () => proof.split("\n").map((l) => (/^\+/.test(l) ? `<span class="add">${esc(l)}</span>` : /^-/.test(l) ? `<span class="del">${esc(l)}</span>` : esc(l))).join("\n");
  const watch = () => {
    const now = new Date();
    $("watch").innerHTML = !worn ? `<div class="clock">🔒</div>`.replace("🔒", "—") + "<p>腕から外れてロック中。通知はiPhoneへ出ます。</p>"
      : card ? `${words(card)}${buttons(card, "watch")}`
        : `<div class="clock">${now.getHours()}:${String(now.getMinutes()).padStart(2, "0")}</div>${elsewhere ? esc(elsewhere) : "待っている質問はありません"}`;
    $("wrist").textContent = worn ? "腕に着けている" : "外している";
    $("wrist").setAttribute("aria-pressed", String(worn));
  };
  const attacks = () => {
    const list = [["old", "前の質問に答える", old], ["replay", "同じ答えをもう一度送る", last], ["swap", "質問が差し替わった直後に答える", card], ["stranger", "登録していない端末で答える", card], ["level", "Face IDを通したと偽る", card]];
    $("attacks").innerHTML = list.map(([id, label, ready]) => `<button type="button" data-act="${id}" ${ready ? "" : "disabled"}>${label}</button>`).join("");
  };
  const draw = () => { terminal(); phone(); watch(); attacks(); };

  const ask = (next) => {
    const reply = call({ do: "ask", agent: next.agent, place: next.place, payload: next.payload });
    if (card) old = card.question;
    scene = next; card = reply.card; proof = reply.evidence; done = null; elsewhere = ""; app = false; face = false;
    log(reply.record); show(null);
    for (const b of $("scenarios").children) b.setAttribute("aria-pressed", String(b.dataset.id === next.id));
    draw();
  };
  const settle = (reply, where) => {
    log(reply.record); show(reply.outcome);
    if (reply.outcome.result === "applied") {
      last = true; old = card?.question ?? old;
      const names = { phone: "iPhone", app: "iPhoneのアプリ", watch: "Apple Watch" };
      done = `<i>● ${names[where] ?? "端末"}から回答がありました。続けます。</i>\n${esc(reply.stdout)}`;
      elsewhere = `${names[where] ?? "端末"}で回答済み`; card = null; app = false;
    }
    draw();
  };
  const press = (where, answer, level) => settle(call({ do: "press", device: where === "watch" ? "watch" : "phone", surface: where === "app" ? "app" : "notice", level, question: card.question, ...answer }), where);

  const need = (id) => card.parts[0]?.choices.find((c) => c.id === id)?.need ?? "unlocked";
  const act = (id, where) => {
    if (id === "open") { locked = false; app = true; show(null); return draw(); }
    if (id === "close") { app = false; return draw(); }
    if (id === "reply") { $(`say-${where}`).hidden = false; $(`text-${where}`).focus(); return; }
    if (id === "terminal") {
      const reply = call({ do: "terminal", question: card.question });
      log(reply.record); old = card.question; done = "<i>● 端末で回答しました。続けます。</i>"; elsewhere = "端末で回答済み"; card = null; app = false; show(null);
      $("verdict").textContent = "端末で先に答えました。iPhoneとWatchの通知は「回答済み」に変わります。";
      return draw();
    }
    if (id === "old") return settle(call({ do: "press", device: "phone", surface: "notice", level: "unlocked", question: old, choices: ["c1"] }), "phone");
    if (id === "replay") { const r = call({ do: "replay" }); log(r.record); show(r.outcome); $("verdict").textContent = `同じ要求番号の再送です。最初の結果（${r.outcome.result}）を返すだけで、エージェントには1回しか渡しません。`; return; }
    if (id === "swap") { const r = call({ do: "swap", question: card.question, choices: ["c1"] }); log(r.record); card = r.card; proof = r.evidence; draw(); show(r.outcome); return; }
    if (id === "stranger") { const r = call({ do: "stranger", question: card.question, choices: ["c1"] }); log(r.record); show(r.outcome); return; }
    if (id === "level") { const r = call({ do: "forge_level", question: card.question, choices: ["c1"] }); log(r.record); show(r.outcome); return; }
    let answer, level;
    if (id === "send") {
      const value = $(`text-${where}`).value.trim();
      if (!value) return;
      answer = { text: value }; level = card.reply;
    } else { answer = { choices: [id] }; level = need(id); }
    if (where === "app") { if (level === "presence") { face = true; $("verdict").textContent = "Face IDで確認しました。"; } }
    else if (where === "phone" && level !== "locked" && locked) { locked = false; $("verdict").textContent = "ロックを解除してから送ります。"; }
    if (where === "watch" && !worn) return;
    press(where, answer, level);
  };

  document.addEventListener("click", (event) => {
    const button = event.target.closest("[data-act]");
    if (!button || !call || busy) return;
    try { act(button.dataset.act, button.dataset.where); } catch (error) { $("verdict").textContent = `このページの不具合です：${error.message}`; }
  });
  document.addEventListener("keydown", (event) => {
    if (event.key === "Enter" && !event.isComposing && event.target.id?.startsWith("text-")) act("send", event.target.id.slice(5));
  });
  $("lock").addEventListener("click", () => { locked = !locked; if (locked) app = false; draw(); });
  $("wrist").addEventListener("click", () => { worn = !worn; draw(); });
  $("scenarios").innerHTML = C.scenarios.map((s) => `<button type="button" data-id="${s.id}" aria-pressed="false">${esc(s.label)}</button>`).join("");
  $("scenarios").addEventListener("click", (event) => {
    const next = C.scenarios.find((s) => s.id === event.target.closest("button")?.dataset.id);
    if (next && call) ask(next);
  });
  $("storm").addEventListener("click", async () => {
    if (!call || busy) return;
    busy = true; $("storm").disabled = true;
    const sum = {}; let wrong = 0, steps = 0; const start = performance.now();
    for (let round = 0; round < 20; round++) {
      const r = call({ do: "storm", steps: 500 });
      steps += r.steps; wrong += r.wrong;
      for (const [k, v] of Object.entries(r.outcomes)) sum[k] = (sum[k] ?? 0) + v;
      $("stormout").textContent = `${steps.toLocaleString("ja-JP")}回…`;
      await new Promise((r) => setTimeout(r));
    }
    const ms = Math.round(performance.now() - start);
    const parts = Object.entries(sum).sort((a, b) => b[1] - a[1]).map(([k, v]) => `${k} ${v.toLocaleString("ja-JP")}`).join("、");
    $("stormout").textContent = `${steps.toLocaleString("ja-JP")}回（${ms.toLocaleString("ja-JP")}ミリ秒）。間違った質問へ届いた答えは ${wrong}件。内訳：${parts}`;
    busy = false; $("storm").disabled = false;
  });

  draw();
  Bell.load("bell.wasm").then((ready) => {
    call = ready;
    log(call({ do: "start", host: "pro-dev" }).record);
    ask(C.scenarios[0]);
  }).catch((error) => { $("term").textContent = `判定プログラムを読み込めませんでした：${error.message}`; });
}
