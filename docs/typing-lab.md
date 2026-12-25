# Typing lab: how predicted echo is measured

`crates/yebisu-typing-lab` records real sessions of real programs on a real
Herdr 2 server, replays them behind a simulated network and scores what the
user would have seen. It is a host tool; the app does not contain it.

## A recording

One gzip-free JSON Lines file per session. Line 1 is the header, every later
line is an array whose first element names it. Times are microseconds since the
start, on the server's side of the network.

    {"v":1,"name":"claude-2.1.358-en-07","program":"claude","version":"2.1.358",
     "variant":"default","argv":["..."],"cols":100,"rows":40,"lang":"en",
     "typist":"aalto:100001","server":"herdr-core 0.1.13"}
    ["o", t, "<base64>"]           raw program output, as herdr-core streamed it
    ["i", t, {event}, {note}]      one input event written to the program at t;
                                   event = ClientPaneInputEvent as serde JSON;
                                   note.press = when the human pressed it (us),
                                   note.input = false for keys that are not typed
                                   into an input line (vim normal mode, menus)
    ["t", t, {"echo":bool,"canon":bool}]   the terminal's own ECHO/ICANON flags,
                                   read from its tty at every key and change
    ["f", t, "name"]               foreground process name, as the server reports
    ["s", t, cols, rows]           the terminal was resized
    ["z", t, "<sha256>", ["row", ...]]     the server's own final screen, as
                                   `hc read` prints it: rows the terminal wrapped
                                   are joined, empty rows at the end left out

## Replay

The program saw each key at its recorded time `t`, so the output that follows is
right for every network: only the client's clock moves. For a round trip `d`
with jitter, key `k` was pressed at `t_k - up_k` and output `o` reaches the
client at `t_o + down_o`. Both directions are ordered streams (TCP): a late
packet holds back all later ones, a lost one costs a retransmission timeout, a
stall holds everything for its length. The random numbers come from a seed in
the network profile, so a score repeats exactly.

Output runs through the same emulator the app uses (`sheprd-terminal`), then
through `yebisu_predict::Engine` as the app would call it.

## The truth for one key

`E_k` is the server's screen after key `k` and before key `k+1`. When the gap
between two keys is shorter than the program needs to redraw, the keys form a
group with one truth, `E` at the end of the group. Inside a group only the last
key is judged for visibility; every key is still judged for wrong characters.
The report states how many keys were grouped.

What the user should have seen between the keys of a group is derived from the
server's last screen of that group and the key log, never from the engine: when
every later key is plain text and exactly those characters stand before the
final caret on one row, the earlier state is that screen without them. A guess
must equal such a state in every cell. Where nothing can be derived the key is
**unjudged**: Enter at the end of a burst, text after the caret, or text from
before the burst that no longer stands where it stood, because a word that
wrapped was on the old row at first. The count of unjudged keys is printed
beside the wrong number. A guess that still shows an earlier key's
state is late, not wrong.

Screens are compared relative to the caret's row, because an input box moves up
or down when output arrives. The caret is the hardware cursor. When a program
hides it, the caret is the cell under the hidden cursor if that cell is in
reverse video or has a background that neither neighbour has; else the lone
reverse-video cell, or the only cell with a background of its own. Colours are
not compared; symbols are. Dim text to the right of the caret (a suggestion or a
placeholder) is not compared.

## The numbers

- **Input keys**: keys typed while an input line has the caret and that changed
  the line or moved the caret in the server's truth. Submit (Enter that sends)
  and Esc are not input keys. History, completion and word-delete are. A
  session with 20 or more typed characters of which fewer than half became
  input keys is named in a warning and counted beside the totals: most likely
  its caret was not found, and its score says little.
- **Visible in 10 ms**: at `press + 10 ms` the shown caret column and the shown
  caret row equal the truth, and so does every predicted cell.
- **Wrong**: between this key and the next, a predicted cell was shown whose
  symbol is not in the truth at that place. Shown per 1,000 input keys. An
  erased cell that should not be erased is wrong too. A wrong caret alone is
  counted apart.
- **Repair**: from the arrival of the first server frame that contains the key
  to the moment no wrong cell is left. Must be 0 frames.
- **Leaked**: any predicted non-blank cell for a key the terminal had ECHO off
  and ICANON on for, or in a session step marked secret. Must be 0.
- **Final screen**: the shown screen after the last output equals the server's
  own screen, cell by cell. Must be 0 differences. Variation selectors
  (U+FE0E, U+FE0F) are left out: they take no cell, and `hc read` drops them.
- **First correct pixel**: p50 and p95 of the time from press until the key's
  result stood on the screen.

The old version is scored with the same replay: no prediction, and its measured
added delay on each path.

## What is not a score

Generated key times and invented screens find bugs. Scores use text and key
times that people typed (Dhakal et al., "Observations on Typing from 136
Million Keystrokes", CHI 2018; research and non-commercial use, never committed
here) and real programs. Japanese commits are real sentences cut at the points
where a converter commits, with commit intervals drawn from the same typists.

## Is the scorer right?

`--engine oracle` knows every screen: it must reach 100 % visible and 0 wrong on
every recording and network. `--engine none` must reach about 0 %. `--engine
liar` shows a wrong letter now and then: every lie outside unjudged keys must
be found. A step marked secret whose characters the server itself showed is not
scored and is named on stderr; the terminal's own flags decide which keys are
secret.

## The sealed set

One separate runner owns recordings that nobody who changes the engine has
seen: other versions, themes, widths, languages, programs and typists. It
answers with pass or fail and totals, never with a session, a key or a screen.
