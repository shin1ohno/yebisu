# A forwarded port's page beside the terminal (herdr-app#853)

Status: designed on 2026-12-25, not built. Today **Open** on a forward shows
the page in Safari (`port-forward.md`). "Read" below means read in the pinned
sources; "to prove" means that only an iPad or the Simulator can say.

## Decision

One native `WKWebView` in the right dock beside the terminal, for the page of
one listening forward. It is not a browser: no address field, tabs, history or
bookmarks. It is not built yet, for the reasons in "Why it is open".

## What may load

The view belongs to one forward: its host, its remote port, and the local port
of its present `State::Listening`. The start address is
`http://127.0.0.1:<local>/`, as Safari gets it. One pure function, with no
WebKit type, decides every request the navigation delegate is asked about:
`(address, main frame or not, link pressed by the person, a new window, local
port or none) -> Load | Offer | Refuse`.

| Request | Answer |
|---|---|
| Scheme exactly `http`, host written exactly `127.0.0.1`, port exactly the forward's, no user name or password | Load |
| The same in a sub-frame, or as a redirect: each hop is asked again | Load |
| The page's own origin asks for a new window | Load in the same view, for a pressed link only |
| Another `http` or `https` address, pressed by the person in the main frame | Offer: not loaded; the link card of `terminal-links.md` names the whole address, and Safari opens it only after a tap on Open in Browser |
| The same from a script, a redirect, a form or a sub-frame | Refuse; one status line names the host, at most once per page |
| `about:blank` and `about:srcdoc` in a sub-frame | Load; they hold only what the page wrote |
| `data:`, `blob:`, `javascript:`, `file:`, `about:` elsewhere, `rdp:`, `ssh:`, any other scheme | Refuse; never handed to the system |
| A download, or an answer WebKit cannot show | Refuse, with a status line |
| Anything while the forward is not listening | Refuse |

The address is compared as WebKit's own parser serialises it, and an address
that does not have the exact form is refused, not repaired. The tests of the
function must hold at least these: `http://127.0.0.1@evil.example/`,
`http://127.0.0.1:3000@evil.example/`, `http://user@127.0.0.1:3000/`,
`http://127.0.0.1.evil.example:3000/`, `http://127.0.0.1:3001/`, no port,
port `03000` and `3000x`, `http://localhost:3000/`, `http://a.localhost:3000/`,
`http://[::1]:3000/`, `http://[::ffff:127.0.0.1]:3000/`, `http://2130706433:3000/`,
`http://0x7f.1:3000/`, `http://0177.0.0.1:3000/`, `http://127.1:3000/`,
`http://127.0.0.1.:3000/`, `http://0.0.0.0:3000/`, a backslash or a control
character before the host, `https` on the same port, and every scheme above.
`localhost` stays refused: it can mean `::1`, where the forward does not
listen. A development server that redirects to `localhost:<remote>` therefore
does not work in the view; Safari remains for it.

### What the delegate never sees

`WKNavigationDelegate` is asked about navigations only. An image, a script,
`fetch` and a WebSocket go out without a question, so the function alone does
not keep a page away from another forward's port, or from the network. That
needs a second fence, a `WKContentRuleList` that blocks every address but the
forward's `http` and `ws` origin. It is compiled for the port before the first
load, and without a compiled list nothing loads. To prove on a device: that it
stops `fetch`, `<img>`, WebSocket, `EventSource`, workers and `sendBeacon` to
a second listening forward. WebRTC is not known to obey such a list; if it
does not, the view needs JavaScript's `RTCPeerConnection` removed by a user
script, or the claim must be dropped here. Blocking the network also breaks a
page that loads fonts or scripts from a CDN, which many development pages do;
that is the owner's choice (question 2).

## What the page gets

- No script message handler, no user script (but the one above, if needed), no
  injected object. Nothing the page says reaches the terminal, a log or
  `qa.state`; the title shown is the forward's own text, not the page's.
- `WKWebsiteDataStore.nonPersistentDataStore`, a new one for each view.
  Cookies ignore ports, so two forwards on `127.0.0.1` with one store would
  share them, across hosts too. A login does not outlive the view. The report
  asks for a store that persists; that is not the default, and not built
  before the owner asks for it.
- Camera and microphone are refused in the UI delegate. This is necessary:
  yebisu's `Info.plist` has a microphone text for Compose, so WebKit would
  otherwise ask in yebisu's name. Location has no text in `Info.plist` and is
  refused by the system. JavaScript dialogs are answered with Cancel, and
  authentication challenges with the default handling, no stored credential.
- `NSAllowsLocalNetworking` in `Info.plist` is probably needed for plain
  `http` in `WKWebView`; `Info.plist` has no App Transport Security entry now
  (read). It must not become `NSAllowsArbitraryLoads`. To prove.

## When it closes

- Stop, an ended forward, a deleted host, or another local port: the view is
  removed and its store dropped.
- **Paused** (5 s after yebisu left the screen): removed too, and the dock says
  `Paused`. While the forward is closed another app can take the port, and a
  page left alive would talk to it. When the same forward listens again, the
  start address loads in a new view. Unsaved work in the page is lost.
- The key is the forward's worker, not only host and port: a forward that was
  stopped and started again is another one. `Forward` has no such number yet;
  it needs one, raised with each worker.
- It does not follow the terminal's connection generation: a forward has its
  own SSH connection. Showing another host hides the view.
- yebisu has no app lock today. The picture in the app switcher contains the
  page as it contains the terminal; a later lock must remove the view, not
  cover it.

## How it is drawn

GPUI draws the whole window into one Metal layer in one UIKit view (read:
herdr-uikit `window/lifecycle.rs`, `window/view.rs`). A web view is another
UIKit view, so it is wholly above or wholly below everything of GPUI.

- **Above** needs no change in a dependency (`qa_ax_native.rs` already adds a
  view to the window), but no menu, palette, toast or sheet can be drawn over
  it. The view must be hidden whenever one would touch it, and the dock is
  blank meanwhile. There is no one list to ask: `FrontLayers` knows part of
  the overlays, the others are plain `deferred` elements.
- **Below**, with a clear hole in GPUI's drawing, is what macOS Sheprd does and
  what the specification asks for: menus and the palette above the page. It
  needs herdr-uikit to let a touch in the hole through (`GpuiView` has no
  `hitTest:` or `pointInside:` of its own, so it takes every touch, read), and
  the root to leave the hole unpainted on a window that is not opaque.

Decision: **below**, after the change in herdr-uikit: a consumer-set list of
rectangles, in GPUI pixels, where `pointInside:withEvent:` answers false
unless an overlay covers the point.

- Place: the region of the right dock (`Region::M2`, `layout.rs`), which L0
  already withdraws when the window is narrow. In Split View, Slide Over and
  Compact there is no room: the row then has only Open (Safari).
- App zoom: the frame is GPUI pixels times the window's content scale, as the
  native inline field does it; the page's text follows with `pageZoom`.
- Frame and hole come from the same rectangle of the same frame.

## Keyboard

- A tap in the page makes WebKit's view first responder. herdr-uikit takes the
  responder back only when text input is requested (`Acquire`, read), so an
  ordinary frame does not steal it. The terminal must be told that its keys
  went elsewhere: a new `KeyOwner`, a retired composition, and no request for
  text input while it holds.
- The web view must not be a subview of GPUI's view. UIKit passes a key press
  up the responder chain, and a key typed into the page would then reach the
  terminal. It goes beside it, in the window. To prove with a hardware
  keyboard, with Japanese input, and with Esc, Tab and Control keys.
- A tap in the terminal, closing the view, or opening the palette gives the
  responder and the IME back to the terminal; nothing composed in the page is
  committed there. Application shortcuts of the menu bar stay the app's.
- The software keyboard's inset is applied by GPUI's layout to the window, so
  the dock shrinks with it; WebKit's own inset must not be added again.

## Entry

**Open beside terminal** in the forward row's existing long-press menu, under
Open, only while it listens, has room and is not port 3389. A tap on the row
still opens Safari. The dock has a 44 pt bar: `3000 on <host>`, Reload, Open in
Safari, Close. No setting.

## Dependencies

- `objc2-web-kit` is not in `Cargo.lock`. Version 0.3.2 on crates.io matches
  the locked `objc2` 0.6.5, `objc2-foundation` 0.3.2 and `block2` 0.6.2, but it
  does not help: its `WKWebView` is declared for macOS only, as a subclass of
  `NSView`, and it has no dependency on `objc2-ui-kit` (read in the published
  crate).
- So no new crate. The few classes are declared by hand in a new
  `crates/yebisu-native/src/web_bindings.rs`, as `bindings.rs` does for the
  photo picker, with WebKit linked as a framework. The lock file is unchanged.

## Why it is open

It is more than one working day, and the drawing needs a pinned fork:

| Part | Estimate for a person |
|---|---|
| herdr-uikit: touch through the hole, its probe tests, a new pin | 1 day |
| The policy function and the rule list text, with tests | half a day |
| Native part: bindings, three delegates, rule list, teardown | 1 day |
| Shell: dock, bar, menu, hole, forward identity, lifecycle, window tests | 1 day |
| Keyboard and IME hand-over, Simulator tests, the device rows below | 1 day |

A version drawn above GPUI would avoid the fork, but it is still about three
days, would blank the page at every menu, and would be thrown away. The policy
alone was not added: without the view nothing would call it.

## Tests when it is built

- Pure: the table and the hostile list above, and the rule list for a port.
- Window (the specification of #853): with a listening forward, long press,
  Open beside terminal: the dock's address is `http://127.0.0.1:{local}/`,
  `cx.opened_url()` is `None`, and the terminal pane is still attached. Then
  Stop, an ended forward, a pause and a forward started again on the same port
  each remove the view. The native part is behind a trait, as in
  `compose_sheet/services.rs`.
- Physical iPad:

| # | Do | Expect |
|---|---|---|
| W1 | Forward `python3 -m http.server`, Open beside terminal | The page loads over plain `http`; the terminal keeps running |
| W2 | A page with a link, a script redirect, an `<iframe>`, `window.open` and a download to another site | Only the pressed link raises the card; nothing leaves before Open in Browser |
| W3 | A page that tries `fetch`, `<img>`, WebSocket, a worker and WebRTC to a second listening forward | The second server logs nothing |
| W4 | Two hosts, each page sets a cookie | Neither server gets the other's; none after Close and Open |
| W5 | A page that asks for the camera, the microphone and the location | Refused without a system question |
| W6 | Hardware keyboard and Japanese input in the page, then a tap in the terminal | No key and no composed text reaches the terminal; its candidates are at its cursor again |
| W7 | The palette, a menu, the link card and a sheet over the page | Drawn above it; a tap on them does not reach the page |
| W8 | Split View, rotation, app zoom, software keyboard | The page fills its region exactly, or the region goes away |
| W9 | Home for 10 s and back; Stop while the page loads | `Paused`, then the page anew; the view is gone |

## Questions for the owner

1. May herdr-uikit get the touch-through rectangles? Without them there is no
   menu above the page.
2. May a page load scripts and fonts from the internet, as in Safari, or only
   from its own forward? The design says only its own forward.
3. May `Info.plist` get `NSAllowsLocalNetworking`, if a device shows that it
   is needed?
