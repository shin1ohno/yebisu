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

`serve` runs once per user, on a private Unix socket. `yebisu-modhost attach --proto 2` starts it when none runs and
relays its own stdin and stdout to it. `serve` starts the window program in an app home of its own
(`~/.config/herdr-app-ipad`) and starts it again when it ends. The link stays open meanwhile, so `pong` and the answers
of the gallery still come; input means nothing then. So that the picture does not look live, `serve` sends `closed` for
every window that the client takes for open, once the client has acknowledged the last picture. When the window is
there again, `serve` closes the link without an `error`: the client keeps its picture and dials again. A client that
comes while the window is still starting gets its last picture, if the size is the same, then the same `closed`, and is
dialled anew in the same way. A window that ends five times within two minutes stays down until a client comes or
something of the gallery is taken out: the client gets an `error`, mostly after that `closed`, and the link stays open
for the gallery.

The host program builds the unmodified herdr-app source (a pinned git submodule) and replaces two of its
dependencies through Cargo's `[patch]`: `gpui-pre-platform` (the remote window) and `gpui-pre` (two additions:
notes on where a pointer acts and what text is painted, and a question which shortcut a key is). As it is herdr-app
with another screen, its process is called `herdr-app` too: tools that mods start look for that name. The path of the
program, `status` and the logs say that it is yebisu's.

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
- **Deltas** refer to the last acknowledged frame of the same window and size. The client keeps the last eight lists
  of a window, or two if they are very long. `ACK` also acknowledges every earlier frame.
- **Masks** are a table per frame that starts as the base's; runs replace entries. A copied operation keeps its mask
  index and moves by whole pixels, so scrolling sends one copy and the new row.
- **Groups.** An operation can start a draw-order group. A painter that sorts within a group (GPUI does, by kind)
  must not sort across the mark. The host sets it where a batch of the scene begins.
- **Matrices** of `MASK` are relative to the top-left corner of the operation, so a moved icon keeps its matrix.
- **Sizes** are 1/16 px steps for radii, border widths and sigma; positions are whole pixels.
- **`NOTES`** use device pixels, like the operations. They come before the `FRAME` whose id they carry and are handed
  over with it, so the caret and the picture agree. Alone, with the id of the last frame, they replace its notes; a
  frame without them keeps the ones before. After the first of an epoch they may be told by the last ones of the window,
  whether their frame was acknowledged or not: runs that stay or move by whole pixels, and what is new.
- **The encoder tidies a scene first**: it joins the five pieces GPUI makes of a rounded quad, removes what paints
  nothing and clips that cut nothing, and leaves out single operations a receiver would refuse. So one broken
  operation of a mod costs itself, not the frame.

## Control messages

Client to host: `hello` (size, scale, dark, locale, reduce motion, client version), `resize`, `appearance` (dark,
reduce motion), `press`, `release`, `move`, `leave`, `scroll` (delta, phase), `long_press`, `key_down`, `key_up`,
`modifiers`, `commit`, `marked`, `unmark`, `paste`, `clipboard` (answer), `browse`, `picked`, `notify_open`, `visible`,
`ping`, `gallery` (list, details, install, approve, open, close, remove, stop, start).

Host to client: `hello` (host version, herdr version, wire version), `window`, `closed`, `cursor`, `scroll_edge` (a
step moved nothing, so momentum ends), `open_url`, `open_file`, `clipboard_write`, `clipboard_file`, `clipboard_read`,
`notify`, `notify_end`, `badge`, `sound`, `sound_end`, `pick`, `folder`, `content` (answers `fetch`), `pong`, `gallery`
(answers), `error`.

- The fields are the serde types in `yebisu-scene-wire/src/control.rs` and `gallery.rs`. A `gallery` request has an
  `id` that its answers repeat, and `op`. A list has at most 200 entries; the host shortens texts so that a page fits.
- The size in `hello` and `resize` is device pixels, so a frame can be compared with it exactly.
- `window` (title, main) comes before the first frame of a window, `closed` before the next frame of another.
- Window numbers go up in the order in which the windows open, and are not used again. So the number says what lies
  on top. The order of the `window` messages does not: a covered window is announced only once it is seen.
- Coordinates in input are logical points of the window named by `win`.
- Input is first in, first out, and never dropped; moves and scroll deltas are merged before they are queued.
- Marked text stays on the iPad. The host is told only that a composition is open, and receives the commit
  (option E, gate G4). The composition is painted at the caret of the frame on screen.
- `error` means that there is no window, or none any more for this client. A message that is too long to be sent is never
  an `error`: its texts are cut, or a `notify` says what was left out.
- `open_url`, clipboard reads and `open_file` follow the rules decided for option E: shown to the person first,
  https only, reads asked every time.
- `open_file` (path, reveal) is the one message for everything that opens a place in the host's files, whether the app or
  a program such as `open` asks. The path is absolute. Without `reveal` the thing itself is meant: a file, or, where
  the path ends with `/`, a folder. With `reveal` it is the folder the thing lies in, with the thing marked. A
  `file://` address comes as `open_file` too, never as `open_url`.
- `badge` (text) is what the app's icon shows, at most 64 bytes; an empty text clears it. The last one counts. A new link
  starts without a badge, and the host sends the one that stands right after its `hello`. An iPad's icon shows numbers
  only; for any other text the client shows that there is something. Herdr itself has a badge on macOS only and drops
  it elsewhere, so a Linux host does not send one yet.

### What the host does with them

- **The pointer.** GPUI's pointer is always somewhere, a finger is not. So the host keeps a pointer per window: a touch
  first moves it there, and there it stays until the next touch or `leave`. What shows only on hover is therefore on
  screen after a tap, and can be tapped next. The client sends no `move` before a `press`. A press meets the picture
  the finger saw: what appears because the pointer arrived cannot be hit before the next picture. A `release` waits
  for the picture its `press` asked for, even if both arrive together.
- **`long_press`** moves the pointer too. Then it is a right click where something handles the right button (region
  bit `MENU`). Where nothing does, or nothing came of it, it is GPUI's own long press, which shows a tooltip until the
  next touch. If nothing takes that either, it is a right click after all.
- **Room to scroll.** The regions of scroll containers say in which directions there is more (`MORE_ABOVE`, `_BELOW`,
  `_LEFT`, `_RIGHT`). A step of a fling with no room is answered by `scroll_edge`; the client can also see it coming.
  Things that scroll by rules of their own have no such bits: there an unchanged picture is the edge.
- **Text.** `commit` goes into the text field. Where none has the keyboard, a single character is a key: mods have
  shortcuts of one letter. A `key_down` types its `text` if nothing handled the key, neither Control nor Command is
  held and no composition is open. `paste` first becomes the host's clipboard; into a terminal it goes the terminal's
  own way, so that several lines do not run one by one.
- **Windows.** The newest ordinary window is `main` and covers the ones before it, which are then neither painted nor
  active. When it closes, the one below becomes `main` again; it is announced then if this client has not heard of it
  yet; meanwhile it is hidden. Popups keep their own size and leave the window below visible. The front window has the
  keyboard.
- **Who looks.** `visible` is about the client, not about one window: after `visible: false` nothing is shown until
  `visible: true`, whichever windows open, close or come to the front meanwhile. Without a client, and while it is
  false, a window is like one of a desktop whose person works in another app: not active, but not hidden. So nothing
  is marked as seen, and mods notify, many of them only then. The app paints it when something changed, at most once a
  second, because mods find out about things while they are painted; nothing of it is encoded or sent. When the client
  goes, buttons and keys it held are let go outside the window, so nothing is clicked. The newest client wins; the one
  before gets an `error` as its last message and is closed.
- **While nobody is there** the last `notify` or `notify_end` of each tag is kept, 32 of them, and sent right after the
  next `hello`; those of the host's programs too, which then also run themselves. A `badge` stands until it is replaced.
  Everything else of that time is not sent later.
- **Command** is on an iPad's keyboard what Control is on that of a PC, and apps know it as "secondary": Command on a
  Mac, Control elsewhere. On a host that is no Mac, a key pressed with Command therefore finds the app's shortcut for
  Control and that key, if there is none for Command itself. Only shortcuts are found that way. A key without one stays
  what it is, but has no text, as on a Mac. So a program in a terminal never gets a letter or a Control letter that
  nobody typed. The shortcuts that a terminal has for itself, which type, are not found either. Scripts that look at the
  modifiers of a key hear Command.
- **A popup of the app** that names no place opens where the last `press` was, as in the official app.
- **Pickers.** `pick` asks for files, folders or the place of a new file on the host. The client browses with `browse`
  and `folder` (folders first, by name, in pages that fit a message) and answers `picked` with absolute paths, or none
  if the person cancelled. A picker stays open while no client is there and is asked for again on the next link.
- **A folder to look at.** `browse` with the `id` 0 belongs to no picker. It is answered like the others, but only for
  a folder that an `open_file` of this connection named (with `reveal` the one the thing lies in) and for what lies below
  it. Links count as what they lead to, so none leads out. For any other path the `folder` has no entries and an `error`,
  and `parent` is left out where asking for it would end like that. The last 64 folders count.
- **Clipboard.** What the app or a program of the host copies goes to the client as `clipboard_write`. Programs that
  read the clipboard ask the client (`clipboard_read`). The app itself has to read at once and gets what was last
  copied on the host, answered or pasted. A picture, and a text above one message, comes as `clipboard_file`: the
  client gets the contents with `fetch`. X11's primary selection never leaves the host.
- **Programs of the host** (`open`, `pbcopy`, `notify-send` ...) are replaced by yebisu-modhost's shims, which connect
  to the same socket. Without a client they run the real program. A player runs as long as its sound; stopping it sends
  `sound_end`. Programs in a terminal are children of Herdr's core, not of the window, and are not replaced.
- **Debug protocol.** A client whose first byte is `{` and whose third is not 0 speaks JSON lines
  (`host/remote-window/src/debug.rs`). Its frames went through the encoder and the decoder of this wire. With such a
  tool, and only then, the app waits (250 ms at most) until a picture has left, so an answer never overtakes it.

### The gallery

`yebisu-modhost serve` answers these messages itself; the windows never see them. All others pass through it unchanged.

- **Reading runs nothing.** `list` is the official index, kept on the host and asked for again at most once an hour.
  `details` fetches the entry's files at the indexed commit and says what reading them tells: the programs its code
  starts, the hosts it names, whether it writes files, the programs it wants on the host. For a missing one the host
  shows the command of its own package manager, or that of the entry's documents, and never runs it. Reading takes at
  most 20 seconds; an entry that takes longer, or brings more than 150 mods, is refused.
- **Approval.** `install` answers `approval` unless the person approved exactly this content. The client shows its
  `statement`, `needs` and `facts` and sends `approve` with their `hash`. The hash covers everything that would be
  installed, parts from other repositories included, so an update asks again. Where a step runs a command or copies a
  file, the commits of all these repositories are in it too, because a command can run any file of them: then every new
  commit asks again. Before the approval nothing of the entry is copied to where the app loads code from. An approved
  entry has the full power of the host's user; there is no sandbox, and the statement says so.
- **The card is whole, or there is none.** In an `approval` no `command`, `file`, `folder` or `difference` of
  `facts.steps` is ever cut, and a character that would not be seen stands there as `\u{…}`. If they do not fit into one
  message, the answer is `failed` and nothing can be approved. So a client shows all steps of an `approval`, and each of
  these texts to its end. `needs` names them in words, may be shortened, and is not enough to approve.
- **The state of a step** follows from what lies there now and from what is allowed now. It is `done` only for this very
  content and only while that lies there; if somebody took it away it is `waiting`, and `install` puts it back without a
  question. It is `asks` where the content is approved and a change of it to a file of the person is not, for example
  because they wrote something of their own there since. What an entry has in place is allowed, whatever other entries
  add or take away below it: it is not asked for again, and comes back after a `stop`. Only where another entry added
  something to a file that is as a whole of this one it asks, because to write that file again would take the other's
  part away. So an `approval` of content that is approved has a step that `asks`, and one of other content has only
  steps that wait or that the host will not do. In an `approval` a step that is `done` and runs nothing has no
  `difference`, because a yes changes nothing there; `details` say what it did.
- **The card says what will be written,** with the names that the mods of the entry get on this host: a hook that runs a
  file of a mod stands there with the folder that this mod will have. If such a name changes before the answer, the
  `hash` is another one and the card comes again. An entry keeps its names over updates and while it is stopped.
- **The card of an update.** An update takes the installed version back. So a change to a file of the person is shown
  from that file as it is without the installed version, and each step is `waiting`, also where the installed version
  has the same. Its `why` says whether the installed version has the same there or something else, whatever brought
  that: a file, a folder, a script or a setting. Its `difference` ends with how the two differ: the file, the hook, or
  each file of a folder that is another one, is new or goes. Where that is no text or too long, `why` says that it
  cannot be shown, and the step is done all the same, because nothing of the person is lost there. What the host cannot
  know, such as what a script will make, it does not say. One approval is enough. Another question comes only if a
  script changes one of the person's files in a way that they did not allow before, or if such a file changed since the
  card.
- **An update is all or nothing.** What can be checked, such as a file that another entry has in the same place, is
  checked first: `install` is `failed` then, before a card and before any step, and `notes` of `details` say why. The
  new version is made ready beside the one that runs, which takes the room of both for that time. If the update is
  refused, fails, is called off or is cut by the end of `serve`, the home folder, the approval and the mods are those of
  the version before, and the text of `failed` says so. It fails too if its steps could not be taken to their end; a
  step that ran and failed is told and holds nothing up, as ever. If the version before cannot be brought back, the text
  of `failed` says that and why, the entry shows as `stopped` in the list, and the first of the `notes` in the facts of
  `details` and `approval` says it until it runs again. `start` tries it again. A version that was taken out on the way
  comes in again after the others, so in a file that several entries change its part can have another place than before.
- **Steps.** Some entries need more than their files: packages, a build, their own install script, a file in the home
  folder, a hook in an agent's settings. Reading finds these. `facts.steps` shows each with the whole text that would
  run, the file that would come or change, or what would come into an agent's settings. What a script does that is run
  stands in its repository and not on the card. After the approval the host runs the commands once for each version, in
  order, each with a time limit and a log. They run in a folder of the entry with a copy of its repository, and `HOME`
  leads to a folder there, so what they install for the user lies there. They find the person's programs in the `PATH`,
  and Herdr's own (`herdr`, `herdr-app`, `herdr-core`, `hc`) where a shell of a host with Herdr has them, in the `PATH` and
  in `~/.local/bin`; `herdr-app` is the window's program where the person has none. What stands in that folder are small
  scripts that start the real ones, so writing over them changes nothing of the person's. Programs the steps made come
  last in the `PATH` of the window. A command whose program is on the host already is not run. What a command loads from the network is in no
  hash, and the statement says so.
- **Rights of a step.** They are those of the host's user. On Linux no program below a step can get more
  (`no_new_privs`), by whichever path `sudo` or its like is called; programs from snap do not start there for the same
  reason, and the outcome says so. On macOS only stand-ins for them come first in the `PATH`: a `sudo` that is called by
  its path runs, and works where it asks for no password. A service that acts for the user, such as Docker, is open to a
  step on both.
- **A step that fails** is told in `notes`, with the end of what it said and where the log is, and its `state` is
  `failed`. The entry opens all the same. `install` tries only the failed ones again.
- **Files of the person.** What has to lie in the home folder is linked or written there when the entry comes in, and
  goes with `stop` and `remove`. A link leads to a file of the entry, so what somebody writes into that goes with it.
  The files that a shell reads by itself, such as `~/.zshenv`, and the settings and notes of the agents are no links:
  what others added to one of these stays when the entry goes. A file that is there and would change is shown as a
  `difference` first and a copy of it is kept; it comes back to the last space. If somebody else changed it since, what
  the entry brought is taken out of it where that can be told. What cannot be shown whole as a difference is not
  changed: a file that is no text, is over 4 MiB or would differ by more than 16,000 bytes, and a link to something that
  is not there. The step is then `failed` already on the card, and its `outcome` says why. Only what was shown is ever
  written over: a file that changed in between stays.
- **What cannot be put back is kept for good.** If the person changed such a file so that nobody can tell what the entry
  did, or took it away, or if it cannot be read or written, the file stays as it is then, or the approved version takes
  its place. What it was before the entry came lies from then on in the folder `kept` of the entry, in
  `~/.local/state/yebisu-modhost/setups/<entry>/kept/<name>.<number>`, and `notes` name that place. The host never
  deletes or changes anything in `kept`, over no `stop`, `stop` without a key, update, restart or `remove`, in whatever
  order: only the person does, once they have what they want of it. The entry's folder stays for that long also when the
  entry is gone, and `notes` of `remove` and `details` name `kept` as long as something is in it. The script that runs
  two status lines, the one that was there and that of the entry (`both-status-lines.sh` in the folder of the entry),
  goes with the entry where the status line is still the one that the host wrote. Where the person made something else
  of that line, the script stays in the same way, because their line may run it.
- **What a script left.** A script works on copies of the agents' settings and notes. If it changed one, the entry is
  installed without that, and `install` then answers `approval` with the difference and the state `asks`. What is added
  is what the script added, to the file as it is then. Other files that it made in its home folder come into the
  person's without a question, because nobody can know them before. So `notes` of `done`, and those of `details` from
  then on, name them, first those that run by themselves at a login or in every shell. If that takes more than 60 notes,
  the last of these says how many more files there are, how many of them run by themselves if not all of those are
  named, and which file of the host has the whole list. Folders that others use
  too, such as `~/.config` or `~/.claude/skills`, are real ones, in which only what the entry brought is a link, so what
  the person puts there stays. Any other file that is there already stays as it is, whatever a script made, and `notes`
  name both.
- **Two entries in one file.** Each is a layer on what was there. One goes alone, in any order; the others stay, and
  after the last one the file is as it was. Where several bring the same file, link or hook, it goes with the last of
  them.
- **`facts.yours`** are lines of the documents about what only the person can do, such as an account or a key;
  `facts.left_out` are commands that are no step, each with the reason.
- **The files of an entry** are listed once, and reading, hashing, comparing and installing go by that list. Links
  inside a repository are followed, and the files they lead to stand in their place, also in a folder that a step puts
  somewhere. Links that lead out of it, or nowhere, are taken out when it is fetched. A repository may have 100,000
  files and folders and 1 GiB, where an empty one counts as 4 KiB; one entry may look at 60,000 names and bring 1 GiB,
  however many ways its links make.
- **Two entries** share a mod folder only if every file in it is the same, no other name had to be written into it, and
  no step of the second one runs a command, which could change it. A file beside the mods has one place for all entries:
  if something else is there, an entry that brings another one is refused, except for pictures, sounds and fonts, where
  the first one stays.
- **Placement** follows fixed rules, without an AI. `ways` of `done` are the ways to open the entry, the best first.
  Parts that an entry's own files say are in a repository outside the gallery come from there, at the commit its link
  leads to now; `facts.others` and `needs` name both.
- **`stop`** takes the entry's code out of the app and ends the window's processes, and the step that runs for it;
  approval and files stay, and `start` brings it back without asking. Without a key it does this for all entries and
  keeps new ones from starting. Then no mod runs but those that Herdr ships: all others, the person's own and what mods
  wrote there, are put aside in `mods-stopped` and come back with `start`. Herdr's own are put aside too, because it
  writes them anew and would keep and run a changed copy, and the window goes back to a layout of Herdr's. What could
  not be taken back then comes as `progress`, because `all` has no notes, and is in the log.
- **Before an entry is installed,** while its steps run or it waits for another one, `stop` and `remove` with its key
  call that off: the step ends, nothing is installed, and the answer is `done` with a note. The `approve` that was under
  way is `failed`. An approval counts from the moment in which everything is in, so what was called off, failed or was
  cut is asked for again. The same calls off an update, and then `stop` stops the version before. After a `stop` without
  a key a first installation is installed, but stopped, and an update whose steps were ended by it is `failed`.
- **What `stop` ends** are all programs below the window or with its mark, and everything below a step or with the mark of
  that. They have ended when the answer comes. On Linux that holds for those that detached themselves, and for those that start themselves
  anew when they are told to end. Not ended are the core and what runs in its terminals; a program that another service
  of the computer started for the entry (cron, systemd, launchd); and on macOS one that left the tree and the mark of
  the window, or the tree and the group of a step. Where the core runs below the window, as on a Linux without a user
  manager of systemd, a program that left its terminal is known by the name of a terminal in its environment. One that
  forbids reading that, such as ssh-agent, stays, unless it was seen below the window. On Linux a small program of the
  host, the keeper, holds together what is below the window or a step. Code of an entry can end it, because it runs as
  the same user. Then the host ends at once what is in the group of the keeper, what has the mark in its environment, and
  what is below that; a program that had left the group and dropped the mark goes on, and no `stop` finds it. An approved
  entry has the rights of the person, so one that means to go on can: in a terminal, by a service, by passing itself off
  as one of these, by ending its keeper as said, or by ending `serve` itself. So a client says that no mod of the gallery runs, and not that nothing of it does.
- **`remove`** undoes everything the installation wrote, and forgets the approval. What the entry's mods saved in the
  app home stays, and `notes` say where. So does what the host keeps of the person's. Terminals they opened are Herdr's
  and stay too.
- **Ending the window.** Herdr cannot unload code. So `stop`, `remove` and an update end the window and start it again;
  a first installation does not. The answer comes over the link that asked, before that link closes.
- **At every start** `serve` compares what it installed in the app home with what is approved, installed and not
  stopped, and takes out the rest before the window starts. What was cut on its way in is taken out of the app home and
  the home folder, and what was installed before comes in again. It does not look whether a mod changed files since, its
  own or others: an approved mod has the rights of the person, so it could leave code anywhere, and no start could tell
  that from the person's own work. Removing and installing an entry writes its files anew.
- `progress` may come any number of times before the last answer. One `install`, `approve` or `start` works at a time
  and others wait, which can take long while an entry is built. `details` have a queue of their own, `open` and `close`
  another one, and `list`, `stop` and `remove` never wait for that. An entry's files are made ready beside the app's, so
  `stop` and `remove` wait for a few names to change and for a step to end, which is forced after half a second and
  waited for no longer than 10 s. What the host looks at after the steps has a limit too: 300,000 names, and no link is
  followed. What was being installed meanwhile is then not started. A request goes on when the link ends, and its
  outcome shows in the next `list`.
- **New entries** are read, and their mods loaded once, by `yebisu-modhost refresh`; `tried` of a `list` item says what
  came of it. Nobody approved them, so their code runs only in an isolation without the person's files and without a
  network (bubblewrap, or a program the person names). Where there is none, they are read and not run.

## Flow and time

- At most eight unacknowledged frames, over all windows, and more than two only while all of them together are below
  16 KiB. So a list follows a finger without gaps where the way is long, and a thin line does not fill with old pictures.
  After that the host keeps only the newest scene. The client acknowledges a frame when it has painted it, when nobody
  will paint it because its window is covered or closed, and not when a newer one takes its place: the `ACK` of the newer
  one covers it. So a screen that stands still stops the host after a few frames. A ninth unacknowledged frame is a
  violation.
- No picture is made of a window that no client shows, and `is_active` follows the client. A terminal that a desktop
  shows too has the size for the window that was opened, resized or typed in last. Painting one that nobody looks at
  does not change it.
- `ping` every 5 s; a link without an answer for 15 s is closed and dialled again. Any byte counts as an answer: a
  large picture on a slow link holds up the `pong`. It is the same the other way: `serve` hangs up on a client that said
  nothing for 15 s only if it took nothing for as long either. The window program leaves this to `serve`.
- With one picture at a time on their way, windows take turns: the one that waited longest goes first.

## The client's rules

`yebisu-scene-client` holds them; its tests run them over a socket pair, and `tests/host.rs` runs them by hand against
the windows of yebisu-modhost.

- **Reconnecting.** The first `hello` has epoch 1, and epochs go on counting over later connections. So an epoch and a
  tile id name the same pixels for as long as the app runs, and textures can be cached by them. Waits double from 1 s
  to 30 s. An untrusted or refused key, a missing host program and another wire version wait for the person instead.
  So does a host that says `error` and closes right after it, or two devices would take the session from each other
  for ever. When nothing can be sent any more, the client still reads to the end of the stream, for at most 2 s, so a
  tap at that moment does not hide the `error`.
- **Input belongs to a picture.** It goes to the connection the picture came from. What was not sent when that
  connection ended is lost, never sent to the next one, and so are answers to questions of an earlier connection:
  `clipboard_read` and `pick` of one that ended are not shown any more. The old picture stays on the screen, dimmed,
  and takes no input.
- **Queues.** 256 input messages may wait; one more ends the connection. 256 events may wait for the UI; then the
  client reads no further. `RESYNC`, `ACK` and `ping` pass the input. A `commit` or `paste` above one message goes as
  several.
- **Windows.** They are stacked by number. The newest `main` window with a picture covers those below it, later ones
  lie on top, each in the middle of the surface. Only a window that is under the finger, or in front for keys, gets
  input. The last picture of a covered window is kept: if it looks the same when it is seen again, no new one comes.

### What a finger means

The regions of the picture decide, without a round trip. In herdr-app 0.1.21 the window's root, every dock and every
bar hears raw presses, and mods build sliders, boards and dividers from raw presses, never from drags. So:

- A region with raw presses only, no hover style, and something else to press inside is *ground*. It does not count as
  hit. A terminal or a text field (wheel and focus) is never ground.
- **Tap.** What hits a control is sent as it is. Otherwise every control counts as at least 44 points wide and high,
  and a large one as 8 points larger; the tap goes to the one it is deepest in. It never goes into a popup from outside
  (the tap closes it), to something covered, or to a divider.
- **Pan.** A region that drags, a divider or track (at most 20 points thick, or up to 8 points beside it) and a region
  with raw presses where nothing scrolls are dragged. Everything else scrolls, rows of a list included. A finger that
  rests and then moves drags anywhere; one that rests and lifts is a `long_press`.
- **Modifiers a finger does not have.** Shift, Control, Option and Command on yebisu's key row: one tap arms one for
  the next tap or key, a second locks it, a third releases it. They are in `mods` of every pointer and key message
  and are announced with `modifiers`. An armed one ends after the `release`, `long_press` or `key_up`; scrolling does
  not use it up. Those of a hardware keyboard add to them.
- **Keys that are held.** Escape, Tab, Return and the arrows are down while the finger is: `key_down`, repeats after
  0.4 s every 60 ms, `key_up`. Of several held keys the last one repeats.
- **Typing without a text field.** Where the host reports none, characters go as `key_down` and `key_up` with their
  text. In a field they go as `commit`, except one character while a modifier is latched, which is a shortcut. Finished
  text of more than 48 characters is no typing and goes as `commit` in any case.
- **The keyboard by hand.** The software keyboard is up while the host reports a text field. A button puts it up where
  there is none, for mods that listen for keys; then it stays until the person puts it away. Put away while a field
  has it, it stays away until a field gets the keyboard anew or the person taps one. The keyboard's own key for that
  does the same.
- Another window, a lost link and leaving the surface let go of all of them. Only what is down on a hardware keyboard
  is still down in the next window.

## The surface in yebisu

`crates/yebisu/src/remote_scene` paints and listens, `shell/remote_window.rs` puts it in place of the terminal's screen.
What it decides:

- **Opening.** "Open desktop window" in the menu of a saved host, in the menu bar or by a long press on its row, connected
  or not: the link is one of its own. Close in the bar leads back to the terminal; the windows go on on the host. One
  window is open at a time, and none opens over a sheet.
- **Off.** Settings, Connection, "Desktop windows" turns all of it off, the mods in it with it: an open window closes, the
  menu item says why it cannot be chosen, and nothing is dialled. On is the default. It stops nothing on the host.
- **Painting.** GPUI 0.3.12 draws the operations through its public calls, each group in a layer of its own, clips a
  quarter pixel inside the edge so that rounding never adds a pixel. Its tests paint recorded frames both ways and
  allow one step of a colour channel.
- **Masks.** GPUI has no public call for a tinted mask. A mask becomes a small picture for each colour, with the
  coverage in its alpha: exact, and it can be let go of, which an SVG sprite cannot. A recorded session of herdr-app
  needs 743 such pictures for 460 masks, 0.9 MB, at most 615 in one frame; two gallery layouts 849 and 921. Turned masks
  are sampled on the CPU and have a budget of their own, because a spinner needs a new one for every picture. All
  textures together may take 96 MiB; what does not fit is left out of the picture, not the picture.
- **Outlines** are filled on the UI thread, at most 16,384 segments for one picture; the rest comes with the next one.
- **Size.** The room below yebisu's bar and above the key row and a docked keyboard. The host is asked for another size
  once it has been the same for 150 ms. A floating keyboard changes nothing.
- **Fling.** The iPad computes momentum. After `scroll_edge` a step goes to an empty scroll container behind the
  picture, which cannot move either, and GPUI ends the fling.
- **Compositions** are painted at the caret of the picture on the screen, and candidate windows are placed from what
  was painted. Where the host names no caret, the place is the lower left corner of the window.
- **Keys.** While the surface has the focus, every key goes to the host, yebisu's own shortcuts too; Control-Space
  stays the system's. Command-V and the paste key of the row send `paste` with the iPad's clipboard. A sheet of yebisu
  above the surface has the keys until it closes. The terminal behind it gets none, and has them again afterwards.
- **Questions of the host** are cards above the picture, which takes no input meanwhile: `open_url` (https only, the
  address is shown, and one with characters that hide or reorder others is refused), `clipboard_read`. Four may wait; more
  are answered with no. `clipboard_write` goes to the iPad's clipboard, `notify` to yebisu's own notice.
- **A window that is `closed`** while no other is open leaves its last picture on the screen, dimmed and without input,
  with words that say so. So a host that shows a kept picture while its window starts again sends `closed` for that window
  once the picture is acknowledged, and ends the link when the new window is there. An `error` is no word for it: where it
  is the last one before the link ends, yebisu waits for the person instead of dialling again.
- **An `error` on a link that stays open** means that the window has stopped. The picture is dimmed and the host's words
  are shown with it until a newer picture comes, also where the window was `closed` before, or never came. "Try Again"
  dials anew, which makes the host start its window again.
- **Choosing files.** A `pick` brings up a sheet of yebisu's own over the host's files, once no finger is down: folders
  first, 44-point rows, a search in the folder, the folders of earlier choices, a mark for each thing that may be chosen. A
  press on a name enters a folder or marks a file; only the button answers, once the sheet could be read, and Cancel
  always works. Paths are made of the folder that was asked for and the name in the row; a name with a slash, `.` and `..`
  are no rows. A letter in a name that hides, or turns the ones around it, is shown as a mark. The word that the host wants
  on the button is shown as the host's word, not on the button. 20,000 entries of a folder are read, 1,000 chosen at most.
  The sheet stays when the link breaks, and goes when the next link shows a picture without asking again. After any
  answer, a Cancel too, the next `pick` comes as a card first, which leaves "Close" free, until the person presses
  something in the host's window: so a host that asks again and again does not keep them in there.
- **A note of yebisu** with words of the host waits while a question is there, and a question under any note is not read.
- **Showing files.** `open_file` is a question first, with the name and the whole place. Then a folder opens the same sheet,
  which answers nothing there, and asks with `browse` and the `id` 0, because no `pick` is open. A file opens in a sheet of
  its own. What it is, is told from its first bytes, never from its name: a text (its first MiB, every letter that hides
  shown as a mark), a PNG, JPEG, GIF or WebP up to 12 MiB, unpacked on a worker, one at a time in 192 MiB. A PDF and
  everything else is only handed on: "Share" gives a copy, 32 MiB at most, to the system's share sheet. The copy has the
  name that the person saw, with the marks of letters that hide, so its type is the one that was read; a name that is too
  long gets "…" before its own ending. Nothing is run and there is no web view. Questions of the host wait while the
  person looks at a file.
- **Limits for pictures,** those of the gallery too: at most 8,192 pixels each way, and 192 MiB for unpacking with all
  that the decoder keeps meanwhile. That is reckoned before anything is unpacked. So a JPEG that comes in passes and a
  WebP are refused above about 16.7 million pixels, and a WebP with more than about 390 KB that are packed without loss.
  Of a moving picture the first one is shown.
- **`clipboard_file`** is fetched, 12 MiB at most, and goes to the iPad's clipboard as a text or a picture, unless something
  newer was copied meanwhile or the link has ended.
- **Sounds** are `done`, `blocked`, or a file of the host that is fetched, 3 MiB at most: WAV or MP3, anything else is the
  sound for `done`. One at a time, 15 seconds, eight in a minute, as loud as the person has set for yebisu's own, not in
  quiet hours and not while the app is behind. They are of the kind that silent mode leaves out and that lets music of other
  apps go on. `sound_end` ends the one that plays.
- **`notify`** is a note in yebisu with the host's name while the app is in front; a press on it answers `notify_open`. Behind,
  it goes to iPadOS if the person has chosen notifications of the system, and only until iPadOS suspends the app, which
  it does within a minute: then nothing is heard from the host before the return. `notify_end` takes either away.
- **VoiceOver.** While somebody listens (`Window::is_a11y_active`) the front window's lines of text and everything that can be
  pressed become elements of GPUI with a role, a label and a place, from the notes of the frame on the screen; a press
  there is an ordinary press on the picture. On iPadOS nobody listens yet. The pinned herdr-uikit (70a6c3a) lacks what
  GPUI's `PlatformWindow` has for it: `a11y_init`, which takes the callbacks to start, act and stop, `a11y_tree_update`, which
  gets the tree of AccessKit, and `a11y_update_window_bounds`. It would have to keep `UIAccessibilityElement`s of that tree
  on its view, tell UIKit when they change, and turn on with `UIAccessibility.isVoiceOverRunning`. Without that VoiceOver
  reads nothing of yebisu at all, its own sheets included.
- **`badge`** is the number on yebisu's icon, 1 for any other word, where the person allows badges. It goes when the window
  is closed, and when a new link shows a picture without having said it again.
- **Leaving the screen.** While iPadOS lets the links live on, the host hears `visible` off; after that the link ends and
  the last picture stays, dimmed. On the return the link is dialled at once.
- **The host's program** is looked for by name, then in `~/.local/bin`, `~/.cargo/bin`, `/opt/homebrew/bin` and
  `/usr/local/bin`. Exit status 127 means that there is none, and yebisu says so; it never installs it. Another status
  than 0 is an error, and yebisu dials again. Where the last words of the program say that it does not speak the protocol,
  yebisu asks for an update of both and waits. Its words themselves are not shown.

`YEBISU_REMOTE_SCENE_QA=<file>` in a Simulator build plays a recording from a stand-in host inside the app
(`remote_scene/replay.rs`). `cargo run -p yebisu-scene-wire --example record-scene -- <out.scene> <out.json>` makes one
from the fixture, and `just ios-remote-scene` runs the check.

## The gallery screen in yebisu

`crates/yebisu/src/gallery.rs`, only in builds with the Cargo feature `gallery-list`. It is no default, and builds for
TestFlight and the App Store ask for no feature. `scripts/ios/gallery_absent.py` reads the finished program and refuses it
if the module's marker is in it, or `herdr.dev` in any build; `distribution.py` asks it after the build and again before
signing. `just ipad-gallery` builds the owner's own. Without the feature a remote window has no gallery button, and
nothing else is different. What it decides:

- **Place.** "Gallery" in the bar of a remote window is the only way in. The screen lies over that window and uses its
  link, because the host takes one client. The window below hears neither fingers nor keys meanwhile. Close leads back,
  and the gallery keeps its place until the window is closed.
- **Source.** Every row, text and picture comes from the host. The app holds no catalogue and no address of one.
- **The list** is asked for in pages of 50, only where it is looked at, one question at a time. Letters typed while the
  host answers go into the next search. A composition is searched for once it is finished. Old rows stay, paler, until
  newer ones are there.
- **Reading** follows the entry on the screen: entries that were passed over while the host fetched another are not asked
  for. The picture comes with `fetch`, at most 12 MiB, is unpacked like a file that is shown, and is kept no larger than
  shown.
- **Deeds** (install, approve, open, close, remove, stop, start) go one at a time and are never repeated by themselves. If
  the link ends before the answer, the person is told so, and the next list says what came of it.
- **Approval.** The card says "runs with full power on" and yebisu's own name of the host, then everything the host said
  about it, uncut, and the sum of the files. Only its button sends `approve`, with that very `hash`, and not within
  0.6 s after the card came up, so a second tap on "Install" approves nothing. No key does it. Nor does the button work
  before the end of the card was on the screen: a card that is longer says that there is more below, keeps its thumb, and
  has a button "Read On" that scrolls. A name has a line of its own; above 40 letters it is shortened there and stands
  whole in the text. When the app comes back to the screen, or a card that lay above this one goes, the 0.6 s begin anew.
  Other content than approved comes back as a new card that says so.
- **A second approval,** for what a script wants to change or for a file that is another one by now, says that it is
  another question than the first one and names the steps that wait. First stands what it asks for (`asks`), then what
  the host still does, last what it has done, each with its state. No step with a change to show is called done on a
  card, and the card of an update does not say that its steps come before the entry first opens.
- **An address of an entry,** such as the one "Files from" leads to, is opened by no press on the card or the page. The
  press brings up the card for links, which shows the whole address that would be opened, and only its button opens it,
  after the same 0.6 s. The approval card below it is then read anew.
- **Setting up.** What the host does once before an entry first opens (`steps`) stands on the approval card, because the
  answer is for it too, and on the page with what came of it: all of a command, the folder, the file it makes, and how a file
  of the person changes, line by line. A letter that hides is a mark there, and room that the rest could be hidden behind,
  more than four empty lines or 24 spaces, is said in words. Below it stands what only the person can do (`yours`) and what
  the host leaves out (`left_out`). A missing program, a step that failed and one that waits for an approval are named at
  the top of the page, and "Set Up Again…" sends `install`, which tries only these again. A host that sends none of this shows none.
- **Reasons.** What the entry wants and the host has not, and a try of the host that failed, stand above everything else on
  its page, with the command from its documents. A refusal is shown in the host's words.
- **Stop All** is always on the screen. It waits for nothing but a connection, also while something is installed.
- **What the app may say.** After Stop All: no mod of the gallery runs; not that nothing of them does. On the card: the
  approval is for these files and commands, and not for what a command loads from the network; no step can become an
  administrator only where the host is a Linux. A step that is `failed` on the card is one that the host will not do, with
  its `outcome` as the reason, which the card shows too. The `notes` of `done` and `details` are shown whole: they alone tell what a script put into
  the home folder.
- **Texts of the host** are plain text. Letters that hide or reorder others are shown as a replacement character
  (U+FFFD); so are, in a command, every space that a shell does not take for one, and one behind a `\` at the end of a
  line. At most five letters without a width stand on one letter, further ones are marks. Commands, paths and names are
  read from left to right, from the first letter to the last, whatever script they are in. One list of such letters
  (`remote_scene/letters.rs`) serves the gallery, the files and the addresses.
- **Look.** The sheet of Settings, list and entry side by side from 760 points on, one of them below that. Everything a
  finger presses is 44 points high. It has light colours too, unlike yebisu's other sheets, because the host's window
  follows the system's appearance as well.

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
| all operations of a frame, copies included | 256 windows of painted pixels; 262,144 path segments, those of an outline each time it is painted; 16,384 different pairs of a coverage tile and a colour |
| line | 1 to 256 px thick |
| gradient | angle within 3,600 degrees; stops within 1,000 and at least 1e-4 apart |
| pattern | stripe period and checker cell 1 to 4,096 px |
| matrix | entries within 64, translation within 2^20, determinant at least 1e-6 |
| notes | 8,192 regions, 16,384 lines, 4 KiB per line, inside the window |
| badge | 64 bytes |

Painted pixels of an operation are those of the box around it inside its clip; for an outline its points count, not the
bounds the host names.

The host shrinks a picture above the tile limit and sends a path above its limits as a tile. Where all operations
together are above a bound, it leaves out the ones at the back, so what lies on top stays. The numbers live in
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
host; 65,000 operations took about 50 ms and 15 ms. Not measured: the iPad.

### Over SSH, 2026-12-25

The whole path on one Linux machine: this surface in GPUI's test window (1194 by 834 points at scale 2), yebisu's own SSH
client (`herdr-ssh`, with a software key in the place of the iPad's), OpenSSH 9.6, `attach`, `serve`, herdr-app 0.1.21 with
herdr-core 0.1.23 and mods of the gallery in a sandbox. Two network namespaces, joined by a program that holds back IP
packets, are the line, so TCP is real. Four cores, busy with other work (load 4 to 23). "Painted" is GPUI's drawing, 1 ms
after decoding; the GPU and the wait for the display are not in it, and nothing here was measured on an iPad.

Milliseconds, median / 95th percentile of 100, from the lifted finger or the letter to the painted picture, with the
host's processes ahead of the other work. Without that the medians were mostly up to 1.8 times as long, at worst 4 times.

| Added round trip | 0 | 20 | 60 | 120 |
| -- | -- | -- | -- | -- |
| tab: next picture | 7 / 21 | 28 / 45 | 67 / 73 | 127 / 136 |
| tab: the other terminal is there | 30 / 60 | 53 / 96 | 88 / 93 | 150 / 166 |
| row of the sidebar: the other space is there | 31 / 56 | 51 / 83 | 88 / 98 | 150 / 163 |
| button of a mod: its new state is there | 30 / 50 | 51 / 69 | 89 / 108 | 152 / 162 |
| letter in a mod's text field | 12 / 29 | 29 / 49 | 70 / 92 | 131 / 146 |
| letter in a terminal of the window | 23 / 35 | 42 / 57 | 82 / 90 | 142 / 149 |
| list behind a finger of 1,000 points/s; as many points | 9 / 22 | 40 / 74 | 79 / 112 | 134 / 152 |
| pictures a second of that list | 62 | 46 | 41 | 37 to 51 |
| dialling to the first picture | 197 | 387 | 851 | 1,663 |

Bytes a second on the line at 60 ms, IP and SSH included, before and after `NOTES` were told by the ones before and light
pictures went ahead:

| | Before | Now |
| -- | -- | -- |
| nothing happens: a terminal; four mods | 24; 84 | 24; 57 |
| an agent writes 25 words a second below a spinner | 62,000 | 8,900 |
| a build prints 20 lines a second | 31,500 | 9,300 |
| a program prints without end | 131,000 | 182,000, 45% more pictures |
| scrolling | 50,000 | 30,000, 37% more pictures |
| one tap | 1,250 to 2,100 | 700 to 1,100 |

The iPad sends 34 to 40 bytes a second while nothing happens. On a line of 1 Mbit/s a letter beside a program that prints
without end takes 173 / 202 ms, as before (152 / 236).

**yebisu's own terminal** against 2c5fd08, 13 runs of 300 letters each in turns: key to drawn echo 3.87 ms (2c5fd08:
3.88), 95th percentile 6.45 (6.23), CPU per letter 2.71 ms (2.67). After a remote window was open and closed: 3.78 ms, 2.70
ms. While one is open the terminal gets no keys. CPU of yebisu while nothing happens, 60 s each: 2c5fd08 0.25 to 0.33% of
a core, the branch 0.28 to 0.32%, with a remote window that shows four mods 0.28 to 0.32%. On the host the window takes
1.4%, `serve` 0.04%, and without a client 1.1 to 1.2%.

**When something breaks**, at 60 ms:

| | What the person sees | Comes back by itself |
| -- | -- | -- |
| no packet for 5 s | "Waiting for the host" in the bar after 3 to 5 s; a tap is done late | 0.2 to 4 s after the line |
| no packet for 60 s | after 12 to 15 s the picture is dimmed: "The host does not answer." | 2 s after the line, 18 s after 68 s; at most about 30 s |
| the connection's sshd killed | after 1 s, dimmed: "The host cannot be reached." | 3 s after the kill |
| sshd gone for 20 s | the same | 13 s after it is there again |
| no `yebisu-modhost` | "yebisu-modhost is not installed on this host." | no, "Try Again" |
| one that serves single mods only (stand-in) | "yebisu and yebisu-modhost do not fit together. Update both." | no, "Try Again" |


## Not decided

1. Approval of this contract instead of `RenderSnapshot`.
2. Whether TestFlight builds may carry the gallery list (SH1-168).
3. Which host commands run without a question.
