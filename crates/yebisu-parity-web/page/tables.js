// Draws the summary, the owner's list, the feature table and the issue table from the JSON files beside the page.
{
  const $ = i => document.getElementById(i)
  const esc = s => String(s ?? '').replace(/[&<>"']/g, c => `&#${c.charCodeAt(0)};`)
  const F = { yes: ['yes', 'あり'], partial: ['partial', '一部'], no: ['no', 'なし'], doing: ['doing', '作業中'] }
  const S = { fixed: ['yes', '直して検査済み'], tested: ['yes', '正しいと検査済み'], had: ['yes', '元から正しい（既存の検査）'], untested: ['doing', '検査を作成中'], open: ['no', '未対応'], na: ['na', '対象外'], undecided: ['na', '判定中'] }
  const A = { 'ime-input': '日本語入力', 'hardware-keys': '外付けキーボード', 'key-bar': 'キー列', 'paste-clipboard': '貼り付け', compose: '作成', 'selection-copy': '選択とコピー', links: 'リンク', 'scroll-scrollback': 'スクロール', 'render-text': '文字の描画', images: '画像', 'terminal-protocol': '端末の制御', 'connection-ssh': '接続', 'reconnect-lifecycle': '再接続', 'host-key-auth': '認証', 'machines-discovery': 'マシンの追加', 'sidebar-inbox': '一覧', 'agent-status': 'エージェントの状態', 'notifications-sound': '通知と音', 'spaces-tabs': 'スペースとタブ', 'panes-layout': 'ペイン', 'shared-doc-sync': '配置の共有', 'resize-viewport': '端末の大きさ', 'palette-search': '検索', 'settings-theme': '設定と見た目', 'persistence-restore': '復元', performance: '速さ', 'accessibility-i18n': 'アクセシビリティ', mods: 'mod', 'files-handoff': 'ファイル', 'crash-robustness': '安定性', other: 'その他' }
  const load = f => fetch(f).then(r => { if (!r.ok) throw Error(f); return r.json() })
  const mark = x => `<span class="s ${x[0]}">${x[1]}</span>`
  let shown = 40
  Promise.all(['status.json', 'features.json', 'issues.json'].map(load)).then(([st, fs, is]) => {
    const n = f => fs.filter(f).length, c = s => is.filter(i => i.s === s).length
    $('summary').textContent = st.summary
    $('asks').innerHTML = st.asks.map(a => `<li><b>${esc(a.title)}</b>${esc(a.text)}${a.url ? ` <a href="${esc(a.url)}">${esc(a.link)}</a>` : ''}</li>`).join('')
    $('fsum').textContent = `公式の公開ページと更新履歴にある ${fs.length} 項目のうち、作業前から使えたのは ${n(f => f.base === 'yes')}、現在アプリで使えるのは ${n(f => f.now === 'yes')} です。`
    let ff = 'all'
    const feat = () => { $('ftable').innerHTML = fs.filter(f => ff === 'all' || (ff === 'left' ? f.now !== 'yes' : f.now === 'yes' && f.base !== 'yes')).map(f => `<tr><td>${esc(f.ja)}${f.url ? `<span class="sub"><a href="${esc(f.url)}">公式の説明</a></span>` : ''}</td><td>${mark(F[f.base])}</td><td>${mark(F[f.now])}</td><td>${esc(f.note)}</td></tr>`).join('') }
    $('ffilter').innerHTML = [['all', 'すべて'], ['new', '新しく使える'], ['left', '残り']].map(([k, t]) => `<button type="button" data-f="${k}" aria-pressed="${k === ff}">${t}</button>`).join('')
    $('ffilter').onclick = e => { const b = e.target.closest('[data-f]'); if (!b) return; ff = b.dataset.f; for (const x of $('ffilter').children) x.setAttribute('aria-pressed', x === b); feat() }
    feat()
    $('isum').textContent = st.issues
    $('istate').innerHTML = '<option value="">すべての状態</option>' + Object.entries(S).filter(([k]) => c(k)).map(([k, v]) => `<option value="${k}">${v[1]}（${c(k)}）</option>`).join('')
    $('iarea').innerHTML = '<option value="">すべての分野</option>' + Object.keys(A).filter(a => is.some(i => i.a === a)).map(a => `<option value="${a}">${A[a]}</option>`).join('')
    const issues = () => {
      const q = $('iq').value.trim().toLowerCase().split(/\s+/).filter(Boolean), s = $('istate').value, a = $('iarea').value
      const hit = is.filter(i => (!s || i.s === s) && (!a || i.a === a) && q.every(w => `#${i.n ?? ''} ${i.t} ${i.r} ${i.x ?? ''}`.toLowerCase().includes(w)))
      $('itable').innerHTML = hit.slice(0, shown).map(i => `<tr><td><a href="${i.n ? `https://github.com/herdrdev/herdr-app/issues/${i.n}` : esc(i.u)}">${i.n ? '#' + i.n : esc(i.app)}</a> ${esc(i.t)}<span class="sub">${esc(A[i.a] ?? '')}</span></td><td>${i.s === 'undecided' ? '判定中' : i.s === 'na' ? '対象外' : '該当'}</td><td>${esc(i.r)}${i.x ? `<span class="sub">検査: <code>${esc(i.x)}</code></span>` : ''}</td><td>${mark(S[i.s])}${i.d ? '<span class="sub">実機の確認が残る</span>' : ''}</td></tr>`).join('') || '<tr><td colspan="4">一致する課題はありません。</td></tr>'
      $('imore').hidden = hit.length <= shown
    }
    for (const i of ['iq', 'istate', 'iarea']) $(i).addEventListener('input', () => { shown = 40; issues() })
    $('imore').onclick = () => { shown += 80; issues() }
    issues()
    $('numbers').innerHTML = st.numbers.map(x => `<div><dt>${esc(x.name)}</dt><dd>${esc(x.value)}<small> ${esc(x.unit ?? '')}</small></dd></div>`).join('')
    $('rules').innerHTML = st.rules.map(p => `<p>${esc(p)}</p>`).join('')
  }).catch(() => { $('summary').textContent = '表のデータを読み込めませんでした。ページを開き直してください。' })
}
