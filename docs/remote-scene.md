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
| `yebisu-scene-wire` | this repository, no GPUI | messages, limits, frame encoder and decoder, validation, JSON for tools |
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

The client numbers the epochs, upwards from 1: the envelopes of `hello`, `resize` and `RESYNC` carry the new one,
and the host answers in it. Messages of an older epoch are ignored, so what was on its way when something broke
does not count as broken too; a higher epoch than asked for is a violation. `CONTROL` is taken in any epoch, and
windows outlive epochs.

| Type | Direction | Body |
| -- | -- | -- |
| 1 `TILE` | host to client | one or more of `u32 id, u8 format (0 A8, 1 BGRA8 straight), u16 width, u16 height, bytes` |
| 2 `PATH` | host to client | one or more of id, fill rule, gradient box, contours of lines and quadratic curves, relative to a whole-pixel origin |
| 3 `DROP` | host to client | tile ids, path ids: no window shows them any more |
| 4 `FRAME` | host to client | window id, frame id, base frame id, width, height, scale, masks, copy and literal segments |
| 5 `NOTES` | host to client | window id, frame id, regions (rect, kind bits), text lines (rect, UTF-8), caret, accepts-text |
| 16 `CONTROL` | both | one JSON object, at most 64 KiB, `{"t": ...}`, unknown `t` is ignored |
| 17 `ACK` | client to host | frame id |
| 18 `RESYNC` | client to host | reason; the host answers with a new epoch |

Paint operations: `FILL`, `QUAD`, `SHADOW`, `PATH`, `LINE`, `MASK`, `IMAGE`, `HOLE`, in paint order. Coordinates
are device pixels of the scale the client dictates. Clip rectangles are snapped by the host
(`ceil(v - 0.5)`), never antialiased. Colours are straight-alpha 8-bit sRGB.

### Bodies

The byte layouts are in the module comments of `yebisu-scene-wire` (`frame_body.rs`, `op_codec.rs`, `tile.rs`,
`path.rs`, `notes.rs`, `message.rs`). What they decide beyond the table:

- **Ids** of tiles, paths and frames ascend within an epoch and are shared by all windows.
- **Deltas** refer to the last acknowledged frame of the same window and size. The client keeps the last two lists
  of a window. `ACK` also acknowledges every earlier frame.
- **Masks** are a table per frame that starts as the base's; runs replace entries. A copied operation keeps its mask
  index and moves by whole pixels, so scrolling sends one copy and the new row.
- **Groups.** An operation can start a draw-order group. A painter that sorts within a group (GPUI does, by kind)
  must not sort across the mark. The host sets it where a batch of the scene begins.
- **Matrices** of `MASK` are relative to the top-left corner of the operation, so a moved icon keeps its matrix.
- **Sizes** are 1/16 px steps for radii, border widths and sigma; positions are whole pixels.
- **`NOTES`** use device pixels, like the operations. They come before the `FRAME` whose id they carry and are handed
  over with it, so the caret and the picture agree. Alone, with the id of the last frame, they replace its notes; a
  frame without them keeps the ones before.
- **The encoder tidies a scene first**: it joins the five pieces GPUI makes of a rounded quad, removes what paints
  nothing and clips that cut nothing, and leaves out single operations a receiver would refuse. So one broken
  operation of a mod costs itself, not the frame.

## Control messages

Client to host: `hello` (size, scale, dark, locale, reduce motion, client version), `resize`, `appearance` (dark,
reduce motion), `press`, `release`, `move`, `leave`, `scroll` (delta, phase), `long_press`, `key_down`, `key_up`,
`modifiers`, `commit`, `marked`, `unmark`, `clipboard` (answer), `visible`, `ping`, `gallery` (list, details, install,
open, close, remove).

Host to client: `hello` (host version, herdr version, wire version), `window`, `closed`, `cursor`, `scroll_edge` (a
step moved nothing, so momentum ends), `open_url`, `open_file`, `clipboard_write`, `clipboard_read`, `notify`, `sound`,
`pong`, `gallery` (answers), `error`.

- The fields are the serde types in `yebisu-scene-wire/src/control.rs`. A `gallery` request has an `id` that its
  answers repeat, and `op`. A list has at most 200 entries; the host shortens texts so that a page fits.
- The size in `hello` and `resize` is device pixels, so a frame can be compared with it exactly.
- `window` (title, main) comes before the first frame of a window, `closed` before the next frame of another.
- Coordinates in input are logical points of the window named by `win`.
- Input is first in, first out, and never dropped; moves and scroll deltas are merged before they are queued.
- Marked text stays on the iPad. The host is told only that a composition is open, and receives the commit
  (option E, gate G4). The composition is painted at the caret of the frame on screen.
- `open_url`, clipboard reads and `open_file` follow the rules decided for option E: shown to the person first,
  https only, reads asked every time.

## Flow and time

- At most two unacknowledged frames, over all windows. After that the host keeps only the newest scene. The client
  acknowledges a frame when it has painted it or a newer one took its place.
- Nothing is painted for a window that no client shows, and `is_active` follows the client, so a terminal shared
  with a desktop is not resized by an iPad that is asleep.
- `ping` every 5 s; a link without an answer for 15 s is closed and dialled again.

## Limits the receiver enforces

A whole message is validated before any of it is used. A violation drops the message and sends `RESYNC`; three
within a minute close the link. An envelope whose version or length cannot be right closes it at once: the next
message cannot be found.

| Field | Bound |
| -- | -- |
| message | `TILE` 17 MiB, `PATH` and `FRAME` 8 MiB, `NOTES` 1 MiB, `DROP` 256 KiB, `CONTROL` 64 KiB, inflated size included |
| windows | 16 open |
| width, height | 1 to 8192, for the main window equal to what the client asked for; scale 0.5 to 8, for every window as asked |
| tile | 1 to 4096 per side, 4 Mpx; 32,768 tiles and 192 MiB alive; ids are never reused within an epoch |
| operations | 65,536 per frame after copies; 4,096 segments; 4,096 masks, inside the window |
| path | 4,096 segments, 1,024 contours, coordinates within 2^16; 1,024 paths and 262,144 segments alive |
| rectangles | within plus or minus 2^24; every float finite |
| shadow | sigma 0 to 256; summed area at most 16 windows |
| line | 1 to 256 px thick |
| gradient | angle within 3,600 degrees; stops within 1,000 and at least 1e-4 apart |
| pattern | stripe period and checker cell 1 to 4,096 px |
| matrix | entries within 64, translation within 2^20, determinant at least 1e-6 |
| notes | 8,192 regions, 16,384 lines, 4 KiB per line, inside the window |

The host shrinks a picture above the tile limit and sends a path above its limits as a tile. The numbers live in
`yebisu-scene-wire/src/limits.rs`; `tests/limits.rs` steps over each of them.

For tools, `scene-json` (an example of the crate) prints a recorded stream as the JSON lines the prototype's painter
reads.

## Measured

Frames recorded from herdr-app 0.1.21 in a 1194 by 834 window at scale 2, 2026-12-24 (`tests/recorded.rs`):

| | Bytes |
| -- | -- |
| prototype, JSON, per frame | about 120,000 |
| keyframe, 1,700 to 2,400 operations | 10,000 |
| delta: median, largest | 180 to 350, 3,900 |
| notes: median, largest | 1,600 to 2,300, 2,600 |
| all tiles of one session | 50,000 to 80,000 |
| keyframes of 711 gallery screens: median, largest | 9,900, 15,500 |

Encoding took 0.7 to 1.8 ms and decoding 0.2 to 0.5 ms per frame in a release build on a loaded four-core Linux
host; 65,000 operations took about 50 ms and 15 ms. Not measured: the iPad, and links with real delay.

## Not decided

1. Approval of this contract instead of `RenderSnapshot`.
2. Whether TestFlight builds may carry the gallery list (SH1-168).
3. Which host commands run without a question.
