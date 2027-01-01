// The try-it page: report, player, timeline and search over one real night.
"use strict";
{
  const $ = (id) => document.getElementById(id);
  const clock = (at, seconds) => new Date(at).toLocaleTimeString("ja-JP", { hour: "2-digit", minute: "2-digit", ...(seconds && { second: "2-digit" }), hour12: false });
  const element = (tag, props = {}, ...inside) => { const made = Object.assign(document.createElement(tag), props); made.append(...inside); return made; };
  const GROUPS = [["unwatched", "見張りが止まった時間", "failed"], ["waits", "あなたの返事待ち", "wait"], ["failed", "失敗", "failed"], ["stopped", "途中で止まった", "failed"], ["ended", "終わったが結果は不明", "other"], ["finished", "完了", "finished"], ["working", "作業中", "other"], ["other", "その他", "other"]];
  const COUNTS = [["waits", "返事待ち", "wait"], ["failed", "失敗", "failed"], ["finished", "完了", "finished"]];
  const STATES = { working: "作業中", waits: "返事待ち", idle: "待機", failed: "失敗", ended: "終了", gap: "記録なし" };
  const DAMAGE = { gap: "この時刻の出力は、すべては記録できていない可能性があります", unreadable: "この時刻の記録は読めません", unread: "この時刻に欠けがあるかどうかは、まだ分かりません" };
  let night, report, now = { uid: null, at: 0, span: [0, 0] }, playing = false, speed = 8, texts = [], painter;

  const terminal = (uid) => night.terminals.find((one) => one.uid === uid);
  const track = $("track"), head = track.querySelector("i");

  function show(note) {
    painter.draw(Engine.screen());
    const [from, to] = now.span;
    head.style.left = `${(100 * (now.at - from)) / Math.max(1, to - from)}%`;
    track.setAttribute("aria-valuenow", String(Math.round((now.at - from) / 1000)));
    track.setAttribute("aria-valuetext", clock(now.at, true));
    $("at").textContent = clock(now.at, true);
    $("needle").style.left = `${(100 * (now.at - report.from)) / (report.to - report.from)}%`;
    if (note !== undefined) { $("damage").textContent = note || ""; $("damage").hidden = !note; }
  }
  function seek(uid, at, seq, words) {
    const answer = Engine.call("seek", { uid, at: Math.round(at), seq: seq ?? null });
    if (uid !== now.uid) {
      now = { uid, at: answer.at, span: answer.span };
      const one = terminal(uid);
      $("name").textContent = one.name; $("program").textContent = one.program;
      profile();
      for (const lane of document.querySelectorAll(".lane")) lane.setAttribute("aria-current", String(lane.dataset.uid === uid));
    }
    now.at = answer.at; texts = answer.texts;
    painter.mark(words ? Engine.call("locate", { words }) : []);
    show(DAMAGE[answer.damage] ?? "");
  }
  function profile() {
    const board = track.querySelector("canvas"), scale = Math.min(devicePixelRatio || 1, 2), width = track.clientWidth, bars = Math.max(20, Math.floor(width / 4));
    board.width = width * scale; board.height = track.clientHeight * scale;
    const values = Engine.call("activity", { uid: now.uid, buckets: bars }), most = Math.max(1, ...values.map(([bytes]) => bytes)), pen = board.getContext("2d"), style = getComputedStyle(document.body);
    values.forEach(([value, gap], at) => {
      if (gap) { pen.globalAlpha = 0.35; pen.fillStyle = style.getPropertyValue("--red"); pen.fillRect((at * board.width) / bars, 0, Math.ceil(board.width / bars), board.height); }
      if (!value) return;
      pen.fillStyle = style.color;
      const tall = Math.max(0.06, Math.sqrt(value / most)) * board.height * 0.86; pen.globalAlpha = 0.55; pen.fillRect((at * board.width) / bars, board.height - tall, Math.max(1, board.width / bars - scale), tall);
    });
  }

  // Playing: recorded time runs `speed` times faster, and a stretch in which
  // nothing changes is passed in half a second.
  let before = 0, hurry = null;
  function frame(time) {
    if (!playing) return;
    const passed = Math.min(100, time - before); before = time;
    let to = now.at + passed * speed;
    if (hurry) { to = now.at + (hurry.to - hurry.from) * (passed / 500); if (to >= hurry.to) { to = hurry.to; hurry = null; } }
    const answer = Engine.call("advance", { to: Math.round(to) });
    now.at = answer.at; if (answer.changed) texts = answer.texts;
    if (!hurry && answer.next !== null && answer.next - now.at > 1500 * speed) hurry = { from: now.at, to: answer.next - 200 };
    show(DAMAGE[answer.damage] ?? "");
    if (answer.next === null || now.at >= now.span[1]) return play(false);
    requestAnimationFrame(frame);
  }
  function play(on) {
    if (on && now.at >= now.span[1]) seek(now.uid, now.span[0]);
    playing = on; hurry = null; $("go").textContent = on ? "止める" : "再生";
    if (on) { painter.mark([]); before = performance.now(); requestAnimationFrame(frame); }
  }

  // Everything that opens a moment of the recording is one of these.
  function opens(made, place, words) {
    made.type = "button";
    made.onclick = () => {
      play(false);
      document.querySelectorAll("#list [aria-current=true]").forEach((one) => one.removeAttribute("aria-current"));
      made.setAttribute("aria-current", "true");
      seek(place.uid, place.at, place.seq, words);
      if (matchMedia("(max-width:900px)").matches) $("play").scrollIntoView({ block: "start", behavior: "smooth" });
    };
    return made;
  }
  // A task: a few lines at first. Its button shows each of its sentences by itself.
  function task(one) {
    const own = one.terminal === one.task, spent = `${clock(one.from)}–${clock(one.until)}`, { short, whole } = Tasks.lines(report, one, clock);
    const name = element("h4", { textContent: one.task }, ...(own ? [] : [element("small", { textContent: one.terminal })]), element("small", { textContent: one.outcome === "waits" ? `${clock(one.until)} から` : spent }));
    const more = element("button", { className: "more", type: "button" }), box = element("div"), made = element("article", {}, element("div", { className: "head" }, name, more), box);
    const fill = (open) => {
      box.className = open ? "" : "few";
      more.textContent = open ? "閉じる" : whole.length > 1 ? `全 ${whole.length} 文` : "全文";
      more.setAttribute("aria-expanded", String(open)); more.setAttribute("aria-label", `${one.task}：${more.textContent}`);
      more.onclick = () => fill(!open);
      box.replaceChildren(...(open ? whole : short).map(({ said, quote, source, place, words, joined }) => opens(element("button", { className: joined ? "row joined" : "row" }, element("time", { textContent: clock(place.at) }), element("span", {}, element("span", { className: "said", textContent: said }), ...(quote ? [element("q", { textContent: quote })] : []), ...(source ? [element("small", { textContent: source })] : []))), place, words)));
    };
    fill(false);
    made.cut = () => { more.hidden = whole.length === short.length && ![...box.querySelectorAll(".said")].some((said) => said.scrollHeight > said.clientHeight + 1); };
    return made;
  }
  // Who waits, what failed, what is finished, when nobody supervised: before all else.
  function glance() {
    const { counts } = report, lines = [];
    for (const [kind, label, tone] of GROUPS) {
      const names = Tasks.names(report, kind, clock), number = counts[kind] ?? names.length;
      if (!number && !["unwatched", "waits", "failed"].includes(kind)) continue;
      const line = element("button", { type: "button", className: `sum ${number ? tone : "none"}` }, element("b", { textContent: number }), element("span", {}, label, element("small", { textContent: Words.some(names) })));
      line.onclick = () => document.querySelector(`#list h3[data-kind="${kind}"]`)?.scrollIntoView({ block: "start", behavior: "smooth" });
      lines.push(line);
    }
    const notes = [`コミット ${counts.commits} 件・プルリクエスト ${counts.pull_requests} 件`];
    if (night.tests) notes.unshift(`最後に失敗しているテスト：${night.tests.replaceAll("(said so)", "（本人の報告）")}`);
    return [...lines, ...notes.map((textContent) => element("p", { textContent }))];
  }
  // What Git has of the night, and whose own records were read: one line until opened.
  function beside() {
    const { repositories = [], unread = [], records = [], excluded = 0 } = report, parts = [], name = (uid) => terminal(uid)?.name ?? uid;
    const part = (title, brief, lines) => parts.push(element("details", {}, element("summary", {}, element("b", { textContent: title }), ` ${brief}`), ...lines));
    const line = (text, whose) => element("p", {}, ...(whose ? [element("b", { textContent: whose })] : []), text);
    if (repositories.length || unread.length || excluded) {
      const news = repositories.filter((one) => one.count || one.gone || one.changes || one.new || one.tags?.length), quiet = repositories.filter((one) => !news.includes(one)), sum = (of) => repositories.reduce((all, one) => all + of(one), 0);
      const open = sum((one) => (one.remote ? one.commits.filter((commit) => !commit.pushed).length : 0)), changes = sum((one) => one.changes ?? 0), lacks = unread.length + excluded;
      part("Git のいまの状態", [`コミット ${sum((one) => one.count)} 件`, open && `未プッシュ ${open} 件`, changes && `未コミットの変更 ${changes} 件`, lacks && `尋ねられなかったフォルダ ${lacks} 個`].filter(Boolean).join("・"), [
        ...news.map((one) => { const who = [...new Set(one.terminals.map(name))]; return line(Words.repository(one), `${one.folder}${who.length ? `（${who.join("、")}）` : ""}`); }),
        ...(quiet.length ? [line(`コミットも変更もなし：${Words.some(quiet.map((one) => one.folder))}`)] : []), ...unread.map((one) => line(Words.unread(one))), ...(excluded ? [line(Words.excluded(excluded))] : []),
      ]);
    }
    if (records.length) {
      const own = records.filter((one) => one.uid), others = records.filter((one) => !one.uid);
      part("エージェント自身の記録", [`${own.length} 件を端末と照合`, others.length && `${others.length} 件はどの端末にも出ていません`].filter(Boolean).join("・"), [
        ...(own.length ? [line(`照合できた記録：${own.map((one) => Words.record(one, name(one.uid))).join("、")}`)] : []),
        ...(others.length ? [line(`どの端末にも出ていない記録：${Words.some(others.map((one) => `${one.folder} ${clock(one.from)}–${clock(one.to)}`))}`)] : []),
      ]);
    }
    if (report.omitted_beside) parts.push(element("p", { className: "none", textContent: `長くなりすぎるため、この一覧の ${report.omitted_beside} 行は省きました。` }));
    return parts;
  }
  function morning() {
    const list = $("list"); list.replaceChildren(); $("glance").replaceChildren(...glance()); $("glance").hidden = false;
    for (const [kind, label, tone] of GROUPS) {
      const rows = report.rows.filter((one) => one.outcome === kind), title = element("h3", { className: tone, textContent: `${label}（${rows.length}）` });
      title.dataset.kind = kind;
      if (rows.length) list.append(title, ...rows.map(task));
    }
    if (report.missing.length) list.append(element("h3", { className: "failed", textContent: "記録に欠けがあるかもしれない時間" }), ...Tasks.interruptions(report).map((one) => element("p", { className: "gap" }, ...(Words.late(one) ? [] : [element("b", { textContent: `${clock(one.from)}–${clock(one.to)} ` })]), Words.missing(one))));
    else list.append(element("p", { className: "none", textContent: "この夜の記録に、欠けの申告はありません。" }));
    list.append(...beside());
    if (report.dropped) list.append(element("p", { className: "none", textContent: `証拠の画面を確かめられなかった ${report.dropped} 件は載せていません。` }));
    cuts();
  }
  // Only the width says whether three lines are all of it.
  const cuts = () => document.querySelectorAll("#list article").forEach((one) => one.cut());
  function find() {
    const words = $("q").value.trim(), out = $("found");
    if (!words) { out.textContent = ""; return morning(); }
    $("glance").hidden = true;
    const start = performance.now(), answer = Engine.call("search", { words, limit: 200 }), took = performance.now() - start;
    out.textContent = `${answer.more ? `${answer.counted ? "" : "約 "}${(answer.hits.length + answer.more).toLocaleString("ja")} 件のうち新しい ${answer.hits.length} 件` : `${answer.hits.length} 件`}・${took < 1 ? "1 ミリ秒未満" : `${took.toFixed(took < 10 ? 1 : 0)} ミリ秒`}`;
    $("list").replaceChildren(...answer.hits.map((hit) => {
      const line = element("q"), from = Math.max(0, hit.from - 60);
      line.append((from || hit.cut[0] ? "…" : "") + hit.text.slice(from, hit.from), element("mark", { textContent: hit.text.slice(hit.from, hit.to) }), hit.text.slice(hit.to, hit.to + 160));
      return opens(element("button", { className: "row" }, element("time", { textContent: clock(hit.at) }), element("span", {}, element("b", { textContent: terminal(hit.uid).name }), line)), hit, words);
    }));
    if (!answer.hits.length) $("list").append(element("p", { className: "none", textContent: "この記録の画面には出ていません。" }));
  }

  function lanes() {
    const box = $("rows"), span = report.to - report.from, percent = (ms) => `${(100 * ms) / span}%`;
    for (const lane of report.lanes) {
      const bar = element("div");
      for (const [state, from, to] of lane.spans) {
        const part = element("i", { className: state, title: `${clock(from)}–${clock(to)} ${STATES[state] ?? ""}` });
        part.style.left = percent(from - report.from); part.style.width = percent(to - from); bar.append(part);
      }
      const made = element("button", { className: "lane", type: "button" }, element("span", { textContent: terminal(lane.uid).name }), bar);
      made.dataset.uid = lane.uid;
      made.onclick = (event) => { const box = bar.getBoundingClientRect(), part = event.detail ? (event.clientX - box.left) / box.width : 0; play(false); seek(lane.uid, report.from + Math.max(0, Math.min(1, part)) * span); };
      box.append(made);
    }
    const step = [1, 2, 5, 10, 15, 30, 60, 120].find((minutes) => span / 60000 / minutes <= 9) * 60000, hours = $("hours");
    for (let at = Math.ceil(report.from / step) * step; at < report.to; at += step) { const mark = element("time", { textContent: clock(at) }); mark.style.left = percent(at - report.from); hours.append(mark); }
  }

  function controls() {
    $("go").onclick = () => play(!playing);
    const jump = (way) => { play(false); const { at } = Engine.call("event", { way }); if (at !== null) seek(now.uid, at); };
    $("back").onclick = () => jump("before"); $("next").onclick = () => jump("after");
    for (const one of document.querySelectorAll(".speed button")) one.onclick = () => { speed = Number(one.value); document.querySelectorAll(".speed button").forEach((other) => other.setAttribute("aria-pressed", String(other === one))); };
    const drag = (event) => { const box = track.getBoundingClientRect(), part = Math.max(0, Math.min(1, (event.clientX - box.left) / box.width)); seek(now.uid, now.span[0] + part * (now.span[1] - now.span[0])); };
    track.onpointerdown = (event) => { play(false); track.setPointerCapture(event.pointerId); drag(event); };
    track.onpointermove = (event) => { if (track.hasPointerCapture(event.pointerId)) drag(event); };
    track.onkeydown = (event) => { const step = { ArrowLeft: -5000, ArrowRight: 5000, PageDown: -60000, PageUp: 60000 }[event.key]; if (step) { event.preventDefault(); play(false); seek(now.uid, Math.max(now.span[0], Math.min(now.span[1], now.at + step))); } };
    $("q").oninput = find;
    document.querySelectorAll("[data-try]").forEach((one) => { one.onclick = () => { $("q").value = one.dataset.try; find(); $("q").focus(); }; });
    let wide = 0;
    const resized = new ResizeObserver(() => { if (now.uid && track.clientWidth !== wide) { wide = track.clientWidth; painter.forget(); profile(); show(); cuts(); } });
    resized.observe(track);
  }

  async function start() {
    const sizes = [0, 0];
    await Promise.all([Engine.open("recall.wasm", "night.json", (which, size) => { sizes[which] = size; $("got").textContent = `${((sizes[0] + sizes[1]) / 1048576).toFixed(1)} MB`; }), document.fonts.load('16px "M PLUS 1 Code"', "あa").catch(() => {})]);
    night = Engine.call("night"); report = night.report;
    $("wait").remove(); $("desk").hidden = $("lanes").hidden = false;
    for (const [kind, label, tone] of COUNTS) $("counts").append(element("div", { className: tone }, element("b", { textContent: report.counts[kind] }), element("span", { textContent: label })));
    painter = Terminal.painter($("glass"), (at) => texts[at] ?? "");
    controls(); morning(); lanes();
    const first = document.querySelector("#list .row");
    if (first) first.click(); else seek(report.lanes[0].uid, report.to);
    window.scrollTo(0, 0);
  }
  start().catch((error) => { const box = $("wait"); if (box) box.textContent = `記録を開けませんでした: ${error.message}`; });
}
