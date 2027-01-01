// What the block of a task says: a few lines at first, and every sentence once it is
// open. The same rules as the iPad's (crates/yebisu/src/shell/night/told.rs).
"use strict";
const Tasks = (() => {
  const FEW = 4, MINUTE = 60000;
  // The commits that Git gives to this task, each with where it is now.
  const byGit = (report, row) => {
    const later = (at) => report.rows.some((one) => one.uid === row.uid && one.from > row.from && one.from <= at);
    const own = (one) => one.by === row.uid && one.at + MINUTE >= row.from && one.at <= row.until + MINUTE && !later(one.at);
    return (report.repositories ?? []).flatMap((repository) => repository.commits.filter(own).map((commit) => ({ commit, where: `${repository.folder}\n${Words.place(commit, repository)}` })));
  };
  const same = (a, b) => a && b && (a.startsWith(b) || b.startsWith(a));

  function lines(report, row, clock) {
    const speaks = row.facts.some(({ fact }) => fact.is === "said"), alone = row.outcome === "unwatched";
    const plain = [], dull = [], closing = [], earlier = [], commits = [], ends = [];
    row.facts.forEach((one, at) => {
      const { is, code } = one.fact;
      const list = is === "said" ? (alone ? plain : row.until - one.evidence.place.at < MINUTE ? closing : earlier) : is === "commit" ? commits : at && (is === "exited" || is === "ended") ? ends : is === "exited" && code === 0 && speaks ? dull : plain;
      list.push(one);
    });
    const line = ({ evidence }, said, quote = evidence.quote) => ({ said, place: evidence.place, words: evidence.quote, quote: quote && !said.includes(quote) ? quote : "", source: Words.source(evidence.by) });
    const fact = (one) => {
      const at = clock(one.evidence.place.at);
      if (alone && one.fact.is === "said") return line(one, Words.wentOn(one.fact.text, at), "");
      return line(one, ends.includes(one) ? Words.left(one.fact, at) : Words.fact(one.fact, clock));
    };
    const points = (list) => list.map((one, at) => { const { text, more } = Words.point(one.fact.text); return line(one, `${at ? "" : "最後の言葉："}${Words.andMore(text, more)}`, ""); });
    const inOne = (list) => { if (!list.length) return []; const all = list.map(({ fact }) => Words.point(fact.text)); return [{ ...line(list[0], `最後の言葉：${Words.andMore(all.map(({ text }) => text).join(" · "), all.reduce((sum, { more }) => sum + more, 0))}`, ""), joined: true }]; };

    const git = byGit(report, row), told = new Set();
    const each = git.map(({ commit, where }, at) => {
      const first = !at || git[at - 1].where !== where, known = commits.find(({ fact }) => !told.has(fact) && (same(fact.id, commit.id) || commit.was?.some((was) => same(fact.id, was))));
      const said = `${first ? Words.committed(where.split("\n")[1], git.length < row.commits) : ""}${Words.commit(commit)}`;
      if (known) told.add(known.fact);
      // Where it is says that Git knows it.
      return known ? { ...line(known, said, ""), source: "" } : { said, place: { uid: row.uid, at: commit.at }, words: "", quote: "", source: "" };
    });
    const others = commits.filter(({ fact }) => !told.has(fact)).reverse();
    const made = each.length ? [{ ...each[0], said: each.map(({ said }) => said).join("、"), joined: true }] : others.length ? [line(others[0], Words.committed("", others.length < row.commits) + others.map(({ fact }) => Words.made(fact)).join("、"), "")].map((one) => ({ ...one, joined: true })) : [];
    const waits = (report.answered ?? []).filter((one) => one.uid === row.uid && one.from >= row.from && one.from <= row.until);

    const whole = [...plain.map(fact), ...dull.map(fact), ...points(closing), ...points(earlier), ...waits.map((one) => line(one, Words.answered(one, clock), "")), ...each, ...others.map(fact), ...ends.map(fact)];
    const short = [...plain.slice(0, FEW).map(fact), ...inOne(closing.length ? closing : earlier), ...made].map((one) => ({ ...one, source: one.source === Words.source("status") ? one.source : "" }));
    return { short: short.length ? short : whole.slice(0, 1), whole };
  }

  // Since when it waits, why it failed, when nobody supervised.
  function why(report, row, clock) {
    const { fact } = row.facts[0] ?? {};
    if (row.outcome === "waits") return `${clock(row.until)} から`;
    if (row.outcome === "unwatched" && fact?.is === "unwatched") return `${clock(fact.from)}–${clock(fact.to)}、${Words.length(fact.to - fact.from)}${unseen(report, row, fact)}`;
    if (row.outcome !== "failed" && row.outcome !== "stopped") return "";
    const again = report.rows.find((one) => one.uid !== row.uid && one.terminal === row.terminal && one.under === row.under && one.from >= row.until && ["finished", "waits", "working"].includes(one.outcome));
    return [Words.why(fact), again && `やり直して${again.outcome === "finished" ? "完了" : "続行中"} ${clock(again.until)}`].filter(Boolean).join("、");
  }
  function unseen(report, row, { from, to }) {
    const inside = report.missing.filter((one) => !Words.late(one) && (!one.uids.length || one.uids.includes(row.uid))).map((one) => [Math.max(one.from, from), Math.min(one.to, to)]).filter(([start, end]) => end - start >= MINUTE / 2).sort(([a], [b]) => a - b);
    let all = 0, last = 0;
    for (const [start, end] of inside) if (start > last) { all += end - start; last = end; }
    return all ? `、うち ${Words.length(all)}は記録なし` : "";
  }
  // The terminals with such a task, each once.
  function names(report, outcome, clock) {
    const all = new Map();
    for (const row of report.rows.filter((one) => one.outcome === outcome)) {
      const key = outcome === "unwatched" ? row : row.uid, known = all.get(key), reason = why(report, row, clock);
      if (!known) all.set(key, { name: row.terminal, times: 1, reason });
      else { known.times += 1; if (known.reason !== reason && outcome !== "waits") known.reason = ""; }
    }
    return [...all.values()].map(({ name, times, reason }) => { const more = [times > 1 && `${times} 件`, reason].filter(Boolean).join("、"); return more ? `${name}（${more}）` : name; });
  }
  // The gaps, those of one cause at one time as one: an interruption of the host
  // reaches its terminals one after the other. Late starts come last.
  function interruptions(report) {
    const all = [], near = 15000;
    for (const gap of report.missing.filter((one) => !Words.late(one))) {
      const one = all.find((known) => known.cause === gap.cause && known.from <= gap.to + near && gap.from <= known.to + near);
      if (!one) { all.push({ ...gap }); continue; }
      Object.assign(one, { from: Math.min(one.from, gap.from), to: Math.max(one.to, gap.to), stretches: Math.max(one.stretches, gap.stretches), ms: Math.max(one.ms, gap.ms), lines: one.lines === null || gap.lines === null ? null : one.lines + gap.lines });
      one.uids = one.uids.length && gap.uids.length ? [...new Set([...one.uids, ...gap.uids])] : [];
    }
    return [...all, ...report.missing.filter(Words.late)];
  }
  return { lines, names, interruptions };
})();
