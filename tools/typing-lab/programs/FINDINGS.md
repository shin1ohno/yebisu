# What the programs really draw

Observed on 2026-12-24 through a real Herdr 2 core (`hc 0.1.13`): one key at a
time on an attached stream, and the bytes that came back. Columns count from 0;
widths were 40, 50 and 80. "Time" is key to echo, median, on four shared cores;
Herdr is below 1 ms of it. Box wrapping in Claude Code was sampled only for
2.1.358 at 50 columns, in Codex not at all: another study covers it.

## Facts that hold for every program

- Herdr passes the program's bytes through unchanged, usually one frame per
  write. The first paint after attach is Herdr's own.
- Herdr's terminals have IUTF8 **off** (`stty -a`: `-iutf8`). In cooked mode one
  backspace on 語 removes one byte and moves the cursor one column. The rest of
  the letter stays in the line: `getpass` then fails to decode it, and
  `read -s` swallowed the next enter as part of the broken letter.
- Bracketed paste (`?2004h`) is on at every bash, zsh and fish prompt and off
  while a command runs, so it was off at all seven password prompts. It is also
  off where text does echo: `cat`, node, readline Python, git's user name.
  Off means "do not guess", not "password".
- The password prompts answered letters with **zero bytes**. git shows the user
  name and hides the password that follows, in the same program.
- `terminal.get` names the foreground program (`sudo`, `ssh`, `passwd`, `git`,
  `python3`, `vim`). For `read -s` it says `bash`, as at the prompt.
- Claude Code 2.1.x and Codex 0.170 and later report `idle`, `working`, `blocked`
  through Herdr (`status`). Claude Code 2.0.77 and Codex 0.150 do not.
- Application cursor keys (`?1h`) are on in vim, nvim, nano, less and the Python
  3.13 prompt, which ignored `ESC [ D`. Extended keys: Claude Code and Codex
  `CSI > 5 u`, nvim `> 1 u`, vim `> 4 ; 2 m`.

## Line editors (hardware cursor shown, main screen)

| | at the end | in the middle | backspace | last column filled | wide letter, one column left | time |
|---|---|---|---|---|---|---|
| bash | the letter | letter + tail, `\b`s back | `\b ESC[K` | `b SP \r`: next row at once | column cleared, letter on next row | 0.3–0.9 ms |
| zsh | the letter | the same | `\b SP \b` | the same, then `ESC[K` | last column is a **reverse** blank | 0.9 ms |
| zsh + plugins | often the last letter again, in colour | the same | the same | the same | the same | 4.8, p95 8 ms |
| fish 3.7 | letter + colour + `\r ESC[nC` | tail in colour | `\b ESC[K` | next row at once | blank, next row | 0.9, p95 1.9 ms |
| Python, readline | the letter | `ESC[nG`, letter + tail | `\r ESC[nG ESC[K` | `9 SP \b`: next row at once | not sampled | 0.5 ms |
| Python 3.13 | the **whole row** | whole row | whole row | a **`\`** there; the letter goes to the next row | the same `\` | 0.9 ms |
| node 22 | the letter | the whole line | the whole line | next row at once | the terminal wraps it | 0.8 ms |
| cat | the letter | arrows print `^[[D` | `\b SP \b` | the terminal's pending wrap | the terminal wraps it | 0.5 ms |

- All wrap by letter, start the next row at column 0, and use the full width
  (Python 3.13: one less, for the `\`).
- zsh draws the second letter by going back over the first (`\b e c`).
- Colours of earlier letters change: with zsh plugins and fish an unknown command
  word is red until a later letter makes it known. fish draws some letters plain
  first and recolours them in a second write.
- Ghost text: fish and zsh plugins show `echo hello from history` in bright black
  after the first `e`, cursor before it. A matching letter changes only the colour
  of its cell; another letter erases the rest of the row. node completes the same
  way (`conso` + `le`) and puts a result preview on the row **below**.
- zsh's right-hand clock goes when text comes near it and returns afterwards.

## Editors (hardware cursor shown, alternate screen)

- **vim, nvim, insert mode**: the letter at the cursor, between `?25l` and `?25h`;
  0.4–1.2 ms. In the middle: letter + tail. With a ruler every key, also a blank
  or an arrow, changes the line,column cells in the status row.
- Wrap by letter at the last column; the next row starts after the number gutter
  (4) or at 0. `linebreak` moves words. For one more row, rows below move down or
  the window scrolls; rows that do not fit show `@`. A wide letter with one
  column left puts a blue `>` there.
- Autoindent: a new row starts at the old indent, not at column 0.
- **Normal mode**: letters are commands (`x` deleted, `j` moved, `:` went to the
  last row). `-- INSERT --` on the last row is the only text sign. nvim also
  changes the cursor shape (`2 q` block, `6 q` bar); vim sent none.
- Escape answers after 26 ms (vim, insert), 51 ms (nvim), 1,001 ms (vim on the
  `:` row).
- **nano**: the letter; no wrap by default. At column width − 3 the row jumps
  sideways: redrawn as `<789AB`, cursor at column 6. The first change also writes
  `Modified` in the title row. ctrl+w opens a search row; ctrl+u pastes.
- **less**: only after `/`, `?` or `:` do letters appear, on the last row. Others
  scroll or do something else.

## Claude Code (box between two rules; the caret is a drawn reverse cell)

- 2.1.x hides the hardware cursor (`?25l`) but parks it exactly on the caret cell
  after each redraw. 2.0.77 parks it at column 0 **below** the box: only the
  reverse cell tells where the caret is.
- One key is one write inside `?2026h…l`: the letter, then the caret cell in
  reverse; 54–67 bytes, 3–4 ms, p95 5 ms. 2.0.77 redraws the whole box: 640 bytes,
  5–9 ms, and 14 ms with p95 47 ms while it works.
- The prompt is `❯` + **U+00A0**. Letters have the default colours.
- The first letter also clears ` · ? for shortcuts · …` in the row under the box;
  emptying the box brings it back. No placeholder was seen (2.1.358 also after a
  turn), but the launcher turns off extra traffic, so suggestions may be missing.
- At 50 columns text used columns 2–47; column 48 only ever held the caret: the
  width is columns − 4. A word that does not fit moves down whole, a longer one
  is cut, Japanese breaks between any letters. A blank in a full row moves the
  caret to the next row and is not drawn; more blanks send **no bytes at all**.
- A new row makes the box grow **upwards** in full screen (`default`): the caret
  row stays. In `inline` the box moves down whenever the answer above it grows.
- ctrl+u deletes to the start of the visual row and shows a hint above the box.
- `!` and `?` in the empty box are **not inserted**: `❯` becomes a pink `!`; `?`
  opens a panel and moves the box up 8 rows. `/` and `@` are inserted and draw a
  menu over the rows above (6–13 ms; the file list up to 56 ms).
- A paste of 4 lines becomes `[Pasted text #1 +3 lines]`. Enter answers after 36–66 ms.
- While an answer streams, keys cost the same. 2.0.77 shows it only when complete.

## Codex (shaded band; hardware cursor shown at the caret)

- The **first bytes after a key are often not the echo**. In full screen 0.180 and
  0.170 first send a write that only sets the cursor to its **old** place (about
  1.5 ms). The letter came at 3.2 ms (0.180), 2.2 (0.180 inline), 23 (0.170), 22
  (0.150). 0.180 then sends an empty write at 13 ms.
- The band's background is mixed from the one the viewer reports (`#1e1e2e` gave
  `#393947`). A guessed cell must keep it. 0.180 also sets the letter colour.
- Placeholder `Ask Codex to do anything`, dim, at the caret. The first letter blanks
  all 24 cells and the hint row at the bottom; deleting it brings both back.
- `!` and `?` in the empty box are not inserted; `›` becomes a red `!`. `/`, `@`, `$`
  are inserted and open a list above. `@` kept redrawing for 3 s (318 writes).
- ctrl+j adds a row upwards, continued at column 2. Pasted lines appear as they are.
