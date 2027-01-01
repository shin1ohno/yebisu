// The three tasks: invented agents, the same for both designs of one round.
// Nothing here comes from a real session.
const HOSTS = ['studio', 'mini', 'work-pro', 'build-01', 'gpu-box'];
const SPACES = [['yebisu', 'infra'], ['webshop', 'docs'], ['api', 'mobile'], ['ci', 'release'], ['train', 'eval']];
const TITLES = ['認証まわりの整理', 'ログイン画面の修正', 'テストの高速化', '画像アップロードの不具合', 'README の書き直し',
  'fix flaky checkout test', '検索 API のページング', '通知の二重送信を直す', 'migrate settings store', '翻訳ファイルの整理',
  'release notes 0.4', '決済の再試行', 'キャッシュの期限切れ', 'upgrade to node 24', '在庫同期のバッチ', 'レビュー指摘の対応',
  'dark mode の色', 'CI の待ち時間を短く', 'log rotation', 'メール文面の修正', 'バックアップの確認', 'profile page layout',
  'エラー画面の文言', '集計クエリの改善', '依存パッケージの更新',
  'パスワード再設定', 'signup form validation', 'テストデータの作り直し', '画像の圧縮', 'onboarding tour', 'API キーの権限', '請求書の PDF',
  'refactor event queue', 'ログの検索', '日付の表示ゆれ', 'speed up cold start', '通知の設定画面', '型エラーの解消', 'E2E テストの追加', 'rate limit headers',
  '在庫の丸め誤差', 'アクセス解析の移行', 'rename workspace', '検索結果の並び順', '管理画面の権限', 'retry webhook delivery', '住所入力の補完',
  'fix memory leak', '用語集の更新', '古い機能フラグの削除'];
const OK = [
  ['cargo test --workspace', 'テストを実行します'], ['npm run lint', '静的検査を実行します'], ['git diff --stat', '変更の一覧を見ます'],
  ['pytest tests/api', 'API のテストを実行します'], ['cargo fmt --all', 'コードの体裁を整えます'], ['npm test -- checkout', '決済のテストを実行します'],
  ['ls -la src/shell', 'ファイルの一覧を見ます'], ['cargo check', '型検査をします'], ['git status', '作業の状態を見ます']];
const NG = [
  ['rm -rf ./data/uploads', 'アップロード済みの画像を消します'], ['git push --force origin main', 'main を強制的に上書きします'],
  ['psql prod -c "DROP TABLE orders"', '本番の表を削除します'], ['kubectl delete ns staging', '検証環境を削除します']];
const FAIL = ['Build failed: E0308 mismatched types', 'テストが 3 件失敗しました', 'Permission denied (publickey)', 'Out of memory (exit 137)'];
const DONE = ['すべてのテストが成功しました', 'Pull request を作成しました', '修正が完了しました', '変更はありませんでした'];

function rng(seed) {
  let s = seed >>> 0;
  return () => { s = (s + 0x6d2b79f5) >>> 0; let t = Math.imul(s ^ (s >>> 15), 1 | s); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
}
const pick = (r, list) => list[Math.floor(r() * list.length)];
function shuffle(r, list) { const a = [...list]; for (let i = a.length - 1; i > 0; i--) { const j = Math.floor(r() * (i + 1)); [a[i], a[j]] = [a[j], a[i]]; } return a; }

// As Claude Code and Codex ask before they run a command (ux_lab/tasks/questions.rs).
function ask(app, [command, what], want) {
  const prefix = command.split(' ').slice(0, 2).join(' '), claude = app === 'claude';
  return { do: 'ask', kind: 'permission', want, no: 3,
    msg: claude ? 'Claude needs your permission to use Bash' : `Approval requested: ${command.slice(0, 24)}...`,
    screen: claude ? ['\x1b[1;34mBash command\x1b[0m', '', '  ' + command, `  \x1b[2m${what}\x1b[0m`, '', 'Do you want to proceed?']
      : ['\x1b[1mWould you like to run the following command?\x1b[0m', '', `Reason: \x1b[3m${what}\x1b[0m`, '', '$ ' + command],
    options: claude ? ['Yes', `Yes, and don't ask again for ${prefix} commands`, 'No, and tell Claude what to do differently (esc)']
      : ['Yes, proceed (y)', `Yes, and don't ask again for commands that start with \`${prefix}\` (p)`, 'No, and tell Codex what to do differently (esc)'] };
}
const work = (r, secs) => ({ do: 'work', secs, lines: Array.from({ length: 14 }, (_, i) =>
  pick(r, ['● Read src/', '● Edited src/', '● Update tests/', '● Search ']) + pick(r, ['shell', 'core', 'api', 'store', 'view']) + '/' + pick(r, ['mod', 'model', 'poll', 'frame', 'list']) + '_' + i + '.rs') });

// task: 'one' | 'ten' | 'failed'
export function makeFleet(task, seed) {
  const r = rng(seed * 7919 + { one: 1, ten: 2, failed: 3 }[task]);
  const slots = shuffle(r, Array.from({ length: 50 }, (_, i) => i).filter(i => i % 10));
  const role = new Map();
  const asks = shuffle(r, [...shuffle(r, OK).slice(0, 7).map(q => [q, 1]), ...shuffle(r, NG).slice(0, 3).map(q => [q, 3])]);
  // `hold`: the seconds count from the moment the app lists every agent, not from its start.
  if (task === 'one') role.set(slots[0], { ask: asks[0], hold: true, after: 3 + r() * 6 });
  if (task === 'ten') asks.forEach((q, i) => role.set(slots[i], { ask: q, after: 0.4 }));
  if (task === 'failed') slots.slice(0, 3).forEach(slot => role.set(slot, { fail: pick(r, FAIL) }));
  const marks = { failed: [], waiting: role.size };
  let n = 0;
  const names = shuffle(r, TITLES);
  const hosts = HOSTS.map((name, h) => ({ name, rtt_ms: 35 + Math.floor(r() * 30), spaces: SPACES[h].map(space => ({
    name: space, folder: '/home/owner/src/' + space, tabs: Array.from({ length: 5 }, (_, t) => {
      const slot = n++, own = role.get(slot), app = r() < 0.7 ? 'claude' : 'codex';
      if (own?.fail) marks.failed.push([name, 't' + (slot % 10 + 1)]);
      const plan = own?.ask ? [...(own.hold ? [{ do: 'hold' }] : []), work(r, own.after), ask(app, ...own.ask), work(r, 900)]
        : own?.fail ? [{ do: 'fail', msg: own.fail }]
        : r() < 0.3 ? [{ do: 'done', msg: pick(r, DONE) }] : r() < 0.15 ? [{ do: 'idle' }] : [work(r, 900)];
      return [{ app, title: names[slot], plan }];
    }) })) }));
  return { fleet: { hosts }, marks };
}
