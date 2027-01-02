// Draws the view of yebisu-parity-web (CONTRACT.md) and sends it events. No rule lives here.
{
  const $ = i => document.getElementById(i), scr = $('screen')
  const esc = s => String(s ?? '').replace(/[&<>"']/g, c => `&#${c.charCodeAt(0)};`)
  const enc = new TextEncoder(), dec = new TextDecoder()
  const WORD = { needs: 'Needs you', error: 'Error', working: 'Working', done: 'Done', idle: 'Idle', none: '' }
  let w, view, at = 'list', shown = {}, ptr = null, field = ''
  const now = () => performance.now()
  const send = e => { const b = enc.encode(JSON.stringify(e)), p = w.play_alloc(b.length); new Uint8Array(w.memory.buffer, p, b.length).set(b); w.play_event(p, b.length, now()); w.play_free(p, b.length); draw() }
  const tap = id => send({ e: 'tap', id })
  const read = () => { const p = w.play_view(), n = new DataView(w.memory.buffer).getUint32(p, true); return JSON.parse(dec.decode(new Uint8Array(w.memory.buffer, p + 4, n))) }

  const map = (m, big) => `<span class="map${big ? ' big' : ''}" aria-hidden="true">${m.panes.map(p => `<i class="${esc(p.mark)}${p.focused ? ' f' : ''}" style="left:${p.x}%;top:${p.y}%;width:${p.w}%;height:${p.h}%"></i>`).join('')}</span>`
  const row = r => `<div class="rowwrap"><div class="under"><span class="l">${esc(r.lead)}</span><span class="t">Esc</span></div>
    <div class="row${r.current ? ' cur' : ''}${ptr && ptr.on === 'row:' + r.id ? ' drag' : ''}" data-row="${esc(r.id)}" role="button" tabindex="0" style="transform:translateX(${r.offset}px);padding-inline-start:${10 + r.depth * 16}px" aria-label="${esc(`${r.title}, ${WORD[r.mark]}${r.unread ? ', unread' : ''}${r.pinned ? ', pinned' : ''}, ${r.place}`)}">
    <span class="u${r.unread ? '' : ' off'}"></span><b>${r.depth ? '↳ ' : ''}${esc(r.title)}</b><span class="m ${esc(r.mark)}">${r.pinned ? '⌅ ' : ''}${r.esc ? (r.esc === 'sent' ? 'Esc sent' : 'Esc…') : esc(WORD[r.mark])}${r.progress == null ? '' : ` ${r.progress}%`}</span><small>${esc(r.detail || r.place)}</small></div></div>`
  const parts = {
    side: v => `<div class="seg"><button data-tap="sidebar:hosts" class="${v.tab === 'hosts' ? 'on' : ''}">Hosts</button><button data-tap="sidebar:inbox" class="${v.tab === 'inbox' ? 'on' : ''}">Inbox${v.unread ? `<em>${v.unread}</em>` : ''}</button><button data-tap="search:open" aria-label="Search terminals">⌕</button></div><div class="list">` +
      (v.tab === 'inbox' ? v.sections.map(s => `<div class="sec">${esc(s.title)}</div>${s.rows.map(row).join('')}`).join('')
        : v.hosts.map(h => `<div class="sec">${esc(h.name)} · ${esc(h.detail)}</div>${h.spaces.map(s => `<button class="space${s.current ? ' cur' : ''}" data-tap="space:${esc(s.id)}">${esc(s.name)}<small>${esc(s.detail)}</small><span class="maps">${s.tabs.map(t => map(t.map, 1)).join('')}</span></button>`).join('')}`).join('')) + '</div>',
    top: v => `<button class="tool back" data-at="list" aria-label="Back to the list">‹ 一覧</button><div class="tabs">${v.header.tabs.map(t => `<button class="tab${t.current ? ' on' : ''}" data-tap="${t.current ? 'map' : 'tab:' + esc(t.id)}">${map(t.map)}${esc(t.name)}</button>`).join('')}<button class="tool" data-tap="new-terminal" aria-label="New terminal">＋</button></div><span class="tool">${v.header.pane_index}/${v.header.pane_count}</span>`,
    term: v => v.panes.map(p => `<div class="pane${p.focused ? ' f' : ''}" data-pane="${esc(p.id)}" style="left:${p.x}%;top:${p.y}%;width:${p.w}%;height:${p.h}%"><h3><span class="dot ${esc(p.mark)}"></span>${esc(p.name)}</h3><pre>${p.lines.map((l, i) => {
      let col = 0; const c = p.cursor && p.cursor[0] === i ? p.cursor[1] : -1
      const s = l.map(x => { const st = `${x.c ? `color:${esc(x.c)};` : ''}${x.b ? 'font-weight:700;' : ''}${x.d ? 'opacity:.65;' : ''}${x.r ? 'background:#d8dee9;color:#101419' : ''}`; col += [...x.t].length; return `<span style="${st}">${esc(x.t)}</span>` }).join('')
      return s + (c >= 0 && p.focused ? '<span class="cur"> </span>' : '')
    }).join('\n')}</pre></div>`).join(''),
    bar: v => v.keys.map(k => `<button data-tap="key:${k.id}" class="${k.on ? 'on' : ''}" aria-label="${esc(k.name)}">${esc(k.label)}</button>`).join('') + `<button data-tap="keys:edit">キー列を編集</button><button class="go" data-tap="compose:open">作成</button>`,
    toast: v => v.banner ? `<button class="toast" data-tap="banner"><span class="dot ${esc(v.banner.mark)}"></span><b>${esc(v.banner.title)}</b><small>${esc(v.banner.detail)}</small></button>` : '',
    keyed: v => v.key_editor ? `<div class="sheet" role="dialog" aria-label="Key bar"><b>キー列の編集</b><div class="kgrid">${v.key_editor.keys.map(k => `<span><button data-tap="keys:left:${k.id}" aria-label="Move left">‹</button><b>${esc(k.label)}</b><button data-tap="keys:right:${k.id}" aria-label="Move right">›</button><button data-tap="keys:remove:${k.id}" aria-label="Remove">×</button></span>`).join('')}</div><b>追加できるキー</b><div class="kgrid">${v.key_editor.available.map(k => `<span><button data-tap="keys:add:${k.id}" style="padding:0 10px" aria-label="${esc(k.name)}">＋ ${esc(k.label)}</button></span>`).join('')}</div>${v.key_editor.full ? '<p class="why">列が一杯です。先に 1 つ外してください。</p>' : ''}<div class="acts"><button data-tap="keys:reset">初期の並び</button><button class="go" data-tap="keys:done">完了</button></div></div>` : '',
    find: v => v.search ? `<div class="sheet" role="dialog" aria-label="Search"><input id="q" type="search" placeholder="端末、エージェント、フォルダーを検索" autocomplete="off"><div class="hits">${v.search.hits.map(h => `<button data-tap="hit:${esc(h.key)}" style="padding-inline-start:${6 + h.depth * 16}px"><span class="dot ${esc(h.mark)}"></span>${esc(h.title)}<small>${esc(h.detail)}</small></button>`).join('')}</div><div class="acts"><button data-tap="search:close">閉じる</button></div></div>` : '',
    // The text itself is not part of the key, so typing (and the browser's IME) never redraws the field.
    comp: v => v.compose ? `<div class="sheet" role="dialog" aria-label="Compose"><textarea id="draft" placeholder="${esc(v.header.space)} に送る文章"></textarea>${v.compose.attachments.length ? `<div class="kgrid">${v.compose.attachments.map(a => `<span class="chip">${esc(a.name)}${a.state === 'loading' ? ' …' : ''}<button data-tap="attach-remove:${esc(a.id)}" aria-label="Remove ${esc(a.name)}">×</button></span>`).join('')}</div>` : ''}${v.compose.why ? `<p class="why">${esc(v.compose.why)}</p>` : ''}<div class="acts"><button data-tap="compose:photo">写真</button><button data-tap="compose:screenshot">画面写真</button><button data-say>音声の例</button><button data-tap="compose:return" aria-pressed="${v.compose.return_on}">改行も送る ${v.compose.return_on ? 'オン' : 'オフ'}</button><button data-tap="compose:close">閉じる</button><button class="go" data-tap="compose:send"${v.compose.can_send ? '' : ' disabled'}>送る</button></div></div>` : ''
  }
  const boxes = {}
  const put = (k, html) => { if (shown[k] !== html) { shown[k] = html; const list = boxes[k].querySelector('.list,.tabs'), y = list?.scrollTop, x = list?.scrollLeft; boxes[k].innerHTML = html; const n = boxes[k].querySelector('.list,.tabs'); if (n && list) { n.scrollTop = y; n.scrollLeft = x } } }
  function draw() {
    view = read()
    for (const k in parts) {
      if (k === 'find' && view.search && shown.find) { const q = $('q'), v = q?.value, f = document.activeElement === q, s = q?.selectionStart; const h = parts.find(view); if (h !== shown.find && !(q && q.dataset.ime)) { put('find', h); const n = $('q'); n.value = v ?? ''; if (f) { n.focus(); n.setSelectionRange(s, s) } } continue }
      if (k === 'comp' && view.compose && shown.comp) { const d = $('draft'), v = d?.value, f = document.activeElement === d, s = d?.selectionStart; const h = parts.comp(view); if (h !== shown.comp && !(d && d.dataset.ime)) { put('comp', h); const n = $('draft'); n.value = view.compose.text ?? v; if (f) { n.focus(); n.setSelectionRange(s, s) } } else if (d && !d.dataset.ime && d.value !== view.compose.text) d.value = view.compose.text; continue }
      put(k, parts[k](view))
    }
    if (view.compose && !field) { $('draft').value = view.compose.text; $('draft').focus({ preventScroll: true }) }
    if (view.search && field !== 'q') $('q')?.focus({ preventScroll: true })
    field = view.compose ? 'c' : view.search ? 'q' : ''
    boxes.term.classList.toggle('map-open', view.map_open); scr.dataset.at = at
    $('wire').innerHTML = view.wire.length ? view.wire.slice(-5).map(x => `<li><b>${esc(x.to)}</b> ${esc(x.shown)}</li>`).join('') : '<li>まだ何も送っていません。</li>'
  }
  const on = t => t.closest('[data-row]') ? 'row:' + t.closest('[data-row]').dataset.row : t.closest('.top') ? 'header' : null
  const point = (e, phase) => { const r = ptr.box; send({ e: 'pointer', on: ptr.on, phase, x: e.clientX - r.left, y: e.clientY - r.top, width: r.width }) }
  function bind() {
    scr.innerHTML = '<div class="side" id="p-side"></div><div class="main"><div class="top" id="p-top"></div><div class="term" id="p-term"></div><div class="bar" id="p-bar"></div></div><div id="p-toast"></div><div id="p-keyed"></div><div id="p-find"></div><div id="p-comp"></div>'
    for (const k in parts) boxes[k] = $('p-' + k)
    scr.addEventListener('pointerdown', e => { const o = on(e.target); if (!o || e.button) return; const el = e.target.closest('.rowwrap,.top'); ptr = { on: o, id: e.pointerId, box: el.getBoundingClientRect(), x: e.clientX, y: e.clientY, far: false }; point(e, 'start') })
    addEventListener('pointermove', e => { if (!ptr || e.pointerId !== ptr.id) return; if (Math.hypot(e.clientX - ptr.x, e.clientY - ptr.y) > 8) ptr.far = true; point(e, 'move') })
    const up = (e, phase) => { if (!ptr || e.pointerId !== ptr.id) return; const p = ptr; point(e, phase); ptr = null; swallow = p.far; if (p.on !== 'header' && !p.far && phase === 'end') at = 'term'; draw(); setTimeout(() => swallow = false, 0) }
    let swallow = false
    addEventListener('pointerup', e => up(e, 'end')); addEventListener('pointercancel', e => up(e, 'cancel'))
    scr.addEventListener('click', e => {
      if (swallow) return
      const b = e.target.closest('[data-tap],[data-at],[data-say],[data-pane]'); if (!b || e.target.closest('[data-row]')) return
      if (b.dataset.at) { at = b.dataset.at; return draw() }
      if ('say' in b.dataset) { const t = 'テストも追加して'; let n = 0; const go = () => { n += 2; send({ e: 'dictate', text: t.slice(0, n), final: n >= t.length }); if (n < t.length) setTimeout(go, 130) }; return go() }
      if (b.dataset.pane) { tap('pane:' + b.dataset.pane); return scr.focus({ preventScroll: true }) }
      if (b.disabled) return
      const id = b.dataset.tap; if (/^(space|tab|hit|banner)/.test(id)) at = 'term'
      tap(id)
      if (id === 'compose:photo' || id === 'compose:screenshot') send({ e: 'attach', name: id.endsWith('photo') ? 'IMG_0412.jpg' : 'screenshot.png', bytes: 482113, screenshot: id.endsWith('shot') })
    })
    scr.addEventListener('compositionstart', e => e.target.dataset.ime = 1)
    scr.addEventListener('compositionend', e => { delete e.target.dataset.ime; edit(e.target) })
    const edit = t => { if (t.dataset.ime) return; if (t.id === 'draft') send({ e: 'compose_text', text: t.value }); if (t.id === 'q') send({ e: 'query', text: t.value }) }
    scr.addEventListener('input', e => edit(e.target))
    scr.addEventListener('keydown', e => {
      if (e.isComposing) return
      if (e.target.id === 'draft') { if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) tap('compose:send'); else if (e.key === 'Escape') tap('compose:close'); else return; return e.preventDefault() }
      if (e.target.id === 'q') { if (e.key === 'Escape') { tap('search:close'); e.preventDefault() } return }
      if (e.target.dataset.row && (e.key === 'Enter' || e.key === ' ')) { at = 'term'; tap('row:' + e.target.dataset.row); return e.preventDefault() }
      if (e.target !== scr || e.metaKey || e.ctrlKey || e.altKey) return
      const K = { Enter: 'enter', Backspace: 'backspace', Escape: 'escape', ArrowUp: 'up', ArrowDown: 'down', ArrowLeft: 'left', ArrowRight: 'right' }
      if (K[e.key]) send({ e: 'press', key: K[e.key] }); else if ([...e.key].length === 1) send({ e: 'type', text: e.key }); else return
      e.preventDefault()
    })
    $('reset').onclick = () => { at = 'list'; tap('reset') }
  }
  $('hints').innerHTML = ['行を右へスワイプ: 既読、もう一度でピン留め', '行を左へスワイプ: そのエージェントに Esc', '選択中のタブの地図を押す: 全ペインを表示', '上の帯を左右にスワイプ: 隣のペインへ', '「作成」: 文章と写真を 1 回の貼り付けで送信', '「キー列を編集」: 並べ替え、追加、削除', '⌕: どの端末へも移動'].map(t => `<li>${t}</li>`).join('')
  async function start() {
    const r = await fetch('play.wasm.txt'); if (!r.ok) throw Error('module')
    const bytes = Uint8Array.from(atob((await r.text()).trim()), c => c.charCodeAt(0))
    w = (await WebAssembly.instantiate(bytes, {})).instance.exports
    w.play_start(now()); bind(); draw(); setInterval(() => { if (!document.hidden && w.play_tick(now()) && !ptr) draw() }, 250)
  }
  start().catch(() => { scr.innerHTML = '<p class="boot">画面を読み込めませんでした。ページを開き直してください。</p>' })
}
