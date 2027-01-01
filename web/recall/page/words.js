// The report's facts in Japanese. The report itself holds data and quotes, no prose.
"use strict";
const Words = (() => {
  const length = (ms) => { const minutes = Math.round(ms / 60000); return minutes < 1 ? `${Math.max(1, Math.round(ms / 1000))} 秒` : minutes < 60 ? `${minutes} 分` : `${Math.floor(minutes / 60)} 時間${minutes % 60 ? ` ${minutes % 60} 分` : ""}`; };
  const SILENCE = { waited: "人の返事を待っていました", failed: "エラーか上限で止まっていました", idle: "自分の番を終えていました", hung: "作業中と表示したまま動きませんでした", ended: "プログラムが終了していました" };
  const KINDS = { permission: "許可を求めています", question: "質問しています", auth: "サインインを求めています" };
  const count = (number, unit) => (number === null || number === undefined ? "" : ` ${number} ${unit}`);
  const FACTS = {
    unwatched: (f) => `${length(f.to - f.from)}のあいだ何も表示せず、その間 ${f.helpers.join("、")} が動いていました。${SILENCE[f.why] ?? "理由は表示されていません"}`,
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
    commit: (f) => `コミット ${f.id || "（番号は画面に出ていません）"} ${f.subject}`,
    pull_request: (f) => `${f.merged ? "マージ済みのプルリクエスト" : "プルリクエスト"} ${f.url}`,
    said: (f) => `最後の言葉：${f.text}`,
    said_not_done: (f) => `終わっていないと述べました：${f.text}`,
    done: () => "完了したと報告しました",
    idle: () => "結果を示さずに待機に戻りました",
    returned: () => "プロンプトに戻りました（終了コードは画面に出ません）",
    working: (f) => `作業中です${f.progress ? `（${f.progress}%）` : ""}${f.doing ? `：${f.doing}` : ""}`,
    silent: (f, clock) => `${clock(f.since)} から画面が変わっていません${f.whole === false ? "（記録のある範囲で）" : ""}`,
  };
  const CAUSES = { before_recording: "記録を始める前から動いていました", recorder_down: "記録プログラムが動いていませんでした", link_lost: "herdr-core との接続が切れました", core_restarted: "herdr-core が再起動しました", fell_behind: "出力が速く、記録が追いつきませんでした", storage_full: "ディスクに書けませんでした", paused: "記録を一時停止していました", host_down: "ホストが止まっていました", unexplained: "画面が食い違いました（原因は不明）", screens_only: "端末の大きさを変えないように、画面だけをときどき読んでいました" };
  return {
    length,
    fact: (fact, clock) => (FACTS[fact.is] ?? (() => "この版では言葉にできない事実です"))(fact, clock),
    missing: (one) => `${CAUSES[one.cause] ?? "記録がありません"}。${one.stretches > 1 ? `${one.stretches} か所、` : ""}合わせて ${length(one.ms)}。${one.lines === null ? "失われた行数は分かりません" : `失われた行は ${one.lines} 行です`}`,
  };
})();
