# Remote scene: gallery mods and layouts on the iPad

Status: proposal, 2026-12-24. The owner has not approved this contract yet. It changes what travels on the
wire in option E (SH1-159): paint operations instead of `RenderSnapshot`. It does not change the decided
policy: mod code runs on the host, the iPad draws and takes input, and Herdr is not modified.

## Why paint operations

- **Whole windows.** A gallery layout replaces the window. Option E's design covers mods in the regions M1 to M6,
  not layouts; 951 of the 2,846 entries indexed on 2026-12-24 are layouts.
- **One runtime, not forty components.** The host lays out, measures, scrolls, animates and opens overlays with the
  code the official desktop app uses. The iPad needs eight kinds of paint operation instead of a port of
  gpui-base and `materialize` (about 125,000 lines).
- **Same fonts, same result.** Text arrives as glyph masks made by the host.

What it costs: scrolling needs one round trip, the picture is not editable by the iPad, and App Review may treat
the app as a remote desktop client (guideline 4.2.7). Regions and text travel beside the picture, so touch
correction and VoiceOver do not depend on pixels.

## Parts

| Part | Where | Responsibility |
| -- | -- | -- |
| `yebisu-scene-wire` | this repository, no GPUI | messages, limits, encoding, decoding, validation |
| `yebisu-scene-client` | this repository, no GPUI | link threads, bounded queues, latest-frame mailbox, tile store |
| `remote_scene` | crates/yebisu | paint a validated frame, touch, keys, IME, caret |
| remote platform | yebisu-modhost | a GPUI platform whose windows paint into this wire |
| `yebisu-modhost serve` / `attach` | yebisu-modhost | resident owner of the windows; `attach` relays stdio to it |

The host program builds the unmodified herdr-app source (a pinned git submodule) and replaces two of its
dependencies through Cargo's `[patch]`: `gpui-pre-platform` (the remote window) and `gpui-pre` (one addition:
notes on where a pointer acts and what text is painted).

## Envelope

Little-endian. `u32 length` of what follows, `u8 version = 1`, `u8 type`, `u16 flags`, `u32 epoch`, body.
Flag bit 0: the body is `u32 raw_length` and a raw deflate stream that inflates to exactly that length.
A new epoch (new client, new scale, new window size) empties tiles, paths and the base frame on both sides.

| Type | Direction | Body |
| -- | -- | -- |
| 1 `TILE` | host to client | `u32 id, u8 format (0 A8, 1 BGRA8 straight), u16 width, u16 height, bytes` |
| 2 `PATH` | host to client | id, fill rule, contours of lines and quadratic curves, relative to a whole-pixel origin |
| 3 `DROP` | host to client | tile ids, path ids |
| 4 `FRAME` | host to client | window id, frame id, base frame id, width, height, scale, masks, copy and literal segments |
| 5 `NOTES` | host to client | window id, frame id, regions (rect, kind bits), text lines (rect, UTF-8), caret, accepts-text |
| 16 `CONTROL` | both | one JSON object, at most 64 KiB, `{"t": ...}`, unknown `t` is ignored |
| 17 `ACK` | client to host | frame id |
| 18 `RESYNC` | client to host | reason; the host answers with a new epoch |

Paint operations: `FILL`, `QUAD`, `SHADOW`, `PATH`, `LINE`, `MASK`, `IMAGE`, `HOLE`, in paint order. Coordinates
are device pixels of the scale the client dictates. Clip rectangles are snapped by the host
(`ceil(v - 0.5)`), never antialiased. Colours are straight-alpha 8-bit sRGB.

## Control messages

Client to host: `hello` (size, scale, dark, locale, reduce motion, client version), `resize`, `press`, `release`,
`move`, `leave`, `scroll` (delta, phase), `long_press`, `key_down`, `key_up`, `modifiers`, `commit`, `marked`,
`unmark`, `clipboard` (answer), `visible`, `ping`, `gallery` (list, details, install, open, close, remove).

Host to client: `hello` (host version, herdr version, wire version), `window`, `closed`, `cursor`, `open_url`,
`open_file`, `clipboard_write`, `clipboard_read`, `notify`, `sound`, `pong`, `gallery` (answers), `error`.

- Coordinates in input are logical points of the window named by `win`.
- Input is first in, first out, and never dropped; moves and scroll deltas are merged before they are queued.
- Marked text stays on the iPad. The host is told only that a composition is open, and receives the commit
  (option E, gate G4). The composition is painted at the caret of the frame on screen.
- `open_url`, clipboard reads and `open_file` follow the rules decided for option E: shown to the person first,
  https only, reads asked every time.

## Flow and time

- At most two unacknowledged frames. After that the host keeps only the newest scene.
- Nothing is painted for a window that no client shows, and `is_active` follows the client, so a terminal shared
  with a desktop is not resized by an iPad that is asleep.
- `ping` every 5 s; a link without an answer for 15 s is closed and dialled again.

## Limits the receiver enforces

A whole message is validated before any of it is used. A violation drops the message and sends `RESYNC`; three
within a minute close the link.

| Field | Bound |
| -- | -- |
| message | `TILE` 17 MiB, `FRAME` 8 MiB, `NOTES` 1 MiB, `CONTROL` 64 KiB, inflated size included |
| width, height | 1 to 8192, equal to what the client asked for; scale 0.5 to 8 |
| tile | 1 to 4096 per side, 4 Mpx; 32,768 tiles and 192 MiB alive; ids are never reused within an epoch |
| operations | 65,536 per frame after copies; 4,096 segments; 4,096 masks |
| path | 4,096 segments, 1,024 contours; 1,024 alive |
| rectangles | within plus or minus 2^24; every float finite |
| shadow | sigma 0 to 256; summed area at most 16 windows |
| notes | 8,192 regions, 16,384 lines, 4 KiB per line |

## Not decided

1. Approval of this contract instead of `RenderSnapshot`.
2. Whether TestFlight builds may carry the gallery list (SH1-168).
3. Which host commands run without a question.
