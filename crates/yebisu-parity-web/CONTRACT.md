# Browser demo contract (crates/yebisu-parity-web <-> page/play.js)

The wasm module exports (C ABI, UTF-8 JSON in linear memory): `play_alloc(len) -> ptr`, `play_free(ptr, len)`,
`play_start(now_ms: f64)`, `play_event(ptr, len, now_ms: f64)`, `play_view() -> ptr` to `[u32 len][bytes]` (valid until the next call),
`play_tick(now_ms: f64) -> u32` (1 when the view changed). No imports.

## view()
{ "tab": "inbox"|"hosts", "unread": n,
  "sections": [{"title": "Needs you", "rows": [Row]}],          // inbox
  "hosts": [{"id","name","detail","spaces":[{"id","name","detail","needs":bool,"current":bool,"tabs":[{"id","name","current":bool,"map":Map}]}]}],
  "header": {"host","space","tabs":[{"id","name","current":bool,"map":Map}],"pane_index":1,"pane_count":3,"shift":pt},
  "panes": [{"id","x","y","w","h","name","mark","focused":bool,"lines":[[{"t":"text","c":"#rrggbb"|null,"b":bool,"d":bool,"r":bool}]],"cursor":[line,col]|null}],   // percent geometry
  "map_open": bool,
  "keys": [{"id":n,"label","name","on":bool}],
  "key_editor": null | {"keys":[{"id","label"}],"available":[{"id","label","name"}],"full":bool},
  "compose": null | {"text","attachments":[{"id","name","state":"loading"|"ready"|"failed"}],"return_on":bool,"can_send":bool,"why":""},
  "search": null | {"query","hits":[{"key","title","detail","depth":n,"mark"}]},
  "banner": null | {"id","title","detail","mark"},
  "wire": [{"to","shown"}],                                      // newest last, at most 8; control bytes shown as ESC, ^C, CR
  "notice": ""|"text" }
Row = {"id","title","place","detail","mark":"needs"|"error"|"working"|"done"|"idle"|"none","unread":bool,"pinned":bool,
       "progress":null|0..100,"depth":n,"helpers":n,"offset":pt,"open":null|"leading"|"trailing","lead":"Mark read"|"Pin"|"Unpin","esc":null|"sending"|"sent","current":bool,"kind":"claude"|"codex"|...}
Map = {"panes":[{"x","y","w","h","mark","focused":bool}],"count":n}                // percent; panes empty = show count

## event()
{"e":"tap","id":ID} with ID one of: row:<address>, read:<address>, pin:<address>, esc:<address>, tab:<id>, space:<id>, sidebar:inbox, sidebar:hosts,
  map, pane:<address>, key:<n>, compose:open, compose:close, compose:send, compose:discard, compose:return, compose:photo, compose:screenshot,
  attach-remove:<id>, search:open, search:close, hit:<key>, banner, keys:edit, keys:done, keys:reset, keys:add:<n>, keys:remove:<n>, keys:left:<n>,
  keys:right:<n>, new-terminal, reset
{"e":"pointer","on":"row:<address>"|"header","phase":"start"|"move"|"end"|"cancel","x":pt,"y":pt,"width":pt}   // a pointer that stays a tap acts as the tap
{"e":"type","text":"..."}            // typed into the focused terminal
{"e":"press","key":"enter"|"backspace"|"escape"|"tab"|"up"|"down"|"left"|"right"}
{"e":"compose_text","text":"..."}    // the whole text of the field after an edit
{"e":"compose_paste","text":"..."}
{"e":"attach","name":"photo.jpg","bytes":n,"screenshot":bool}
{"e":"dictate","text":"...","final":bool}
{"e":"query","text":"..."}
Every behaviour (grouping, unread, swipe thresholds, pane geometry, header paging, compose text, key encoding, search order) comes from
yebisu-parity; the web crate only glues modules together and keeps which view is open.
