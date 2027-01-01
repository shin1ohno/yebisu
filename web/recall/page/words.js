// The report's facts in Japanese. The report itself holds data and quotes, no prose.
"use strict";
const Words = (() => {
  const length = (ms) => { const minutes = Math.round(ms / 60000); return minutes < 1 ? `${Math.max(1, Math.round(ms / 1000))} 秒` : minutes < 60 ? `${minutes} 分` : `${Math.floor(minutes / 60)} 時間${minutes % 60 ? ` ${minutes % 60} 分` : ""}`; };
  const SILENCE = { waited: "人の返事を待っていました", failed: "エラーか上限で止まっていました", idle: "自分の番を終えていました", hung: "作業中と表示したまま動きませんでした", ended: "プログラムが終了していました" };
  const KINDS = { permission: "許可を求めています", question: "質問しています", auth: "サインインを求めています" };
  const count = (number, unit) => (number === null || number === undefined ? "" : ` ${number} ${unit}`);
  const some = (names, most = 16) => `${names.slice(0, most).join("、")}${names.length > most ? `、ほか ${names.length - most} 件` : ""}`;
  // An agent's words without the marks for bold letters and code, and how many more
  // points the recorder left out behind them (`…+3`).
  const point = (text) => { const [, words, more] = /^(.*?)(?: …\+(\d+))?$/s.exec(text); return { text: words.replace(/^[# ]+/, "").replaceAll("**", "").replaceAll("`", ""), more: Number(more ?? 0) }; };
  const andMore = (text, more) => (more ? `${text}${text.endsWith("…") ? "" : " …"} ほか ${more} 点` : text);
  const made = (id, subject) => `${id ? id.replace("..", " から ") : "（番号は画面に出ていません）"} ${subject}`.trim();
  const FACTS = {
    unwatched: (f) => `${length(f.to - f.from)}のあいだ何も表示せず、その間 ${f.helpers.join("、") || "手伝いの端末"} が動いていました。${SILENCE[f.why] ?? "理由は表示されていません"}`,
    blocked: (f) => `${KINDS[f.kind] ?? "止まっています"}${f.said ? `：${f.said}` : ""}`,
    asks: (f) => `質問に返事がありません：${f.question}${f.choices?.length ? `（${f.choices.join("／")}）` : ""}`,
    error: (f) => `エラーを報告しました：${f.said}`,
    limit: (f) => `上限に達しました：${f.said}`,
    exited: (f) => `終了コード ${f.code} で終わりました`,
    closed: (f) => `作業の途中で閉じられました（終了コード ${f.code}）`,
    ended: (f) => (f.signal ? `シグナル ${f.signal} で終わりました（${f.reason}）` : `終わりました（${f.reason}）`),
    interrupted: () => "人が中断しました",
    tests: (f) => (f.ok && f.passed === 0 ? `${f.tool}：テストは 1 件も実行されていません` : `${f.tool} のテストは${f.ok ? "成功" : "失敗"}しました。${[count(f.failed, "件失敗"), count(f.passed, "件成功")].filter(Boolean).join("、")}`),
    build: (f) => (f.ok ? `${f.tool} のビルドは成功しました` : `${f.tool} のビルドは失敗しました${f.errors ? `（エラー ${f.errors} 件）` : ""}`),
    ran_again: (f) => `あとでもう一度実行しましたが、結果は画面に出ていません：${f.command}`,
    commit: (f) => `コミット ${made(f.id, f.subject)}`,
    pull_request: (f) => `${f.merged ? "マージ済みのプルリクエスト" : "プルリクエスト"} ${f.url}`,
    said: (f) => { const { text, more } = point(f.text); return `最後の言葉：${andMore(text, more)}`; },
    said_not_done: (f) => `終わっていないと述べました：${f.text}`,
    done: () => "完了したと報告しました",
    idle: () => "結果を示さずに待機に戻りました",
    returned: () => "プロンプトに戻りました（終了コードは画面に出ません）",
    working: (f) => `作業中です${f.progress ? `（${f.progress}%）` : ""}${f.doing ? `：${f.doing}` : ""}`,
    silent: (f, clock) => `${clock(f.since)} から画面が変わっていません${f.whole === false ? "（記録のある範囲で）" : ""}`,
  };
  // The reason of an outcome in a few words, for the lines at the top.
  const WHY = {
    error: () => "エラー", limit: () => "上限に到達", said_not_done: () => "終わっていないと報告", closed: () => "途中で閉じられた", interrupted: () => "人が中断",
    exited: (f) => `終了コード ${f.code}`, ended: (f) => (f.signal ? `シグナル ${f.signal}` : f.reason), tests: (f) => `${f.tool} のテスト失敗`, build: (f) => `${f.tool} のビルド失敗`,
  };
  const CAUSES = { before_recording: "記録を始める前から動いていました", recorder_down: "記録プログラムが動いていませんでした", link_lost: "herdr-core との接続が切れました", core_restarted: "herdr-core が再起動しました", fell_behind: "出力が速く、記録が追いつきませんでした", storage_full: "ディスクに書けませんでした", paused: "記録を一時停止していました", host_down: "ホストが止まっていました", unexplained: "画面が食い違いました（原因は不明）", screens_only: "端末の大きさを変えないように、画面だけをときどき読んでいました" };
  const SOURCES = { status: "プログラム自身の報告", record: "エージェント自身の記録", git: "Git" };
  const WANTED = { permission: "許可", question: "回答", auth: "サインイン" };
  const UNREAD = { gone: "フォルダはもうありません", no_git: "Git が入っていません", unreadable: "Git で読めませんでした" };
  const late = (one) => one.cause === "before_recording" && one.ms < 1000;
  // On which branch a commit is, and how far it came.
  const place = (commit, { main, remote }) => [commit.branch ? `${commit.branch} ブランチ` : "消えたブランチ", main && commit.branch !== main && `${main} に${commit.merged ? "マージ済み" : "未マージ"}`, remote && (commit.pushed ? "プッシュ済み" : "未プッシュ")].filter(Boolean).join("、");
  return {
    length, some, point, andMore, late, place,
    fact: (fact, clock) => (FACTS[fact.is] ?? (() => "この版では言葉にできない事実です"))(fact, clock),
    why: (fact) => WHY[fact?.is]?.(fact) ?? "",
    source: (by) => SOURCES[by] ?? "",
    commit: (one) => `${one.id}${one.was?.length ? `（修正前は ${one.was.join("、")}）` : ""} ${one.subject}`,
    made: (fact) => made(fact.id, fact.subject),
    committed: (where, last) => `コミット${where ? `（${where}）` : ""}：${last ? "新しいものだけ、" : ""}`,
    answered: (one, clock) => `${WANTED[one.kind] ?? "人の返事"}を ${length(one.to - one.from)}待ち（${clock(one.from)}–${clock(one.to)}）、もらいました${one.said ? `：${one.said}` : ""}`,
    left: (fact, at) => (fact.is === "exited" ? `作業のあと、${at} に終了しました` : `作業のあと、${at} に端末が閉じられました`),
    wentOn: (text, at) => `${at} に次の知らせで再開しました：${text.replace(/^<hc>/, "")}`,
    missing: (one) => (late(one) ? `${one.stretches} 個の端末は、記録が始まる最大 ${one.ms} ミリ秒前から動いていました` : `${CAUSES[one.cause] ?? "記録がありません"}。${one.stretches > 1 ? `${one.stretches} か所、` : ""}合わせて ${length(one.ms)}。${one.lines === null ? "失われた行数は分かりません" : `失われた行は ${one.lines} 行です`}`),
    unread: (one) => `${one.folder || "フォルダ 1 つ"}：${UNREAD[one.why] ?? UNREAD.unreadable}`,
    excluded: (number) => `除外しているフォルダ ${number} 個には、Git で尋ねていません`,
    record: (one, name) => `${name}（${one.by_id ? "番号と、" : ""}${one.of} 文中 ${one.shown} 文が一致）`,
    // Everything about one repository in a line.
    repository: (one) => {
      const groups = new Map(), parts = [], older = one.count - one.commits.length, alone = one.commits.filter((commit) => !commit.by).length;
      for (const commit of one.commits) groups.set(place(commit, one), (groups.get(place(commit, one)) ?? 0) + 1);
      if (older > 0) parts.push(`古いコミット ${older} 件は省略`);
      for (const [where, number] of groups) parts.push(`コミット ${number} 件（${where}）`);
      if (alone) parts.push(alone === one.commits.length ? "記録した端末のものではありません" : `うち ${alone} 件は記録した端末のものではありません`);
      if (!one.count) parts.push("コミットなし");
      if (one.gone) parts.push(`どのブランチにもなくなったコミット ${one.gone} 件`);
      if (one.tags?.length) parts.push(`タグ ${one.tags.join("、")}`);
      if (one.changes) parts.push(`未コミットの変更 ${one.changes} 件：${one.changed.join("、")}${one.changes > one.changed.length ? " など" : ""}`);
      if (one.new) parts.push(`Git にない新しいファイル ${one.new} 件`);
      return parts.join("。");
    },
  };
})();
