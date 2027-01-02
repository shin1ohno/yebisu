# Looking at files of the connected host

A small, read-only way to see what an agent made on the connected host: open a path from the terminal, or look around
in a folder. It never writes, uploads, edits or runs anything the person's files name. (herdr-app#958, #452, #228,
#1577, #91, #1049, #73.) What changed in a repository is another view, `shell/changes*`.

## What the person sees

| Way in | Result |
|---|---|
| Command-tap on a path in a terminal, or touch and hold it and tap **Show File** (docs/terminal-links.md) | The file in a sheet, at its line. Markdown has **Formatted** and **Source** |
| `files` typed in the command palette, then **Browse files** | The terminal's folder: names git ignores are left out, a tap opens a folder or a file |

There is no permanent button. For a terminal on another machine of a Herdr 2 core, the press says why it opens nothing.

## Parts

All in `crates/yebisu/src/host_files/`, except the sheet.

| Module | Responsibility | In → out |
|---|---|---|
| `path` | A path as an absolute (or `~/`) host path; shell quoting | text + folder → `HostPath` |
| `script` | The fixed shell scripts: read a file, list a folder | `HostPath` → script text |
| `ssh` | Runs one script on the host with a time, size and cancel bound | host + script → exit code + bytes |
| `reader` | One worker thread per open sheet, only the newest question waits and is answered | `Ask` → `Answer` |
| `text` | Makes host text safe to draw: no controls, no marks that reorder text | bytes → lines |
| `preview` | Picks the kind from the bytes and builds what is drawn | bytes → Markdown, text, picture, PDF, binary |
| `picture` | Checks a picture's size, then decodes it for the screen | bytes → texture |
| `markdown` | A bounded, non-recursive Markdown reader | text → blocks |
| `language`, `lexer` | Language by file name, then extension; colours for source lines | name + lines → spans |
| `listing` | The folder's rows without ignored names | script output → rows |
| `selection` | The lines or characters selected, and the text a copy of them has | places + lines → text |
| `shell/files_sheet` | The sheet: pages, Back, Refresh, Copy, keys | answers → screen |

They use what exists: `remote_sh::command` carries each script to any login shell; `sheprd_client::exec_ssh_stream` dials
with the same key, route and pinned host keys as every connection. `run_ssh_command` is not used because it stops at
64 KiB. Nothing here can trust a host. Tests replace SSH with `FilesSheetState::run`; `test_support::Host` runs the
scripts in this machine's `/bin/sh`, wrapped as the app sends them.

## Rules

- **Only after a tap.** A file is read when its path is tapped, a folder when it is opened and at Refresh, never by
  itself.
- **Off the UI thread.** Reading, parsing, colouring and image decoding run on the reader's thread. The UI only takes the
  latest answer.
- **Cancel.** A new question, Back or Close stops the command that runs. A late answer is dropped by its ticket.
- **Generation.** A reader belongs to one host and connection generation. An answer that arrives after a reconnect is
  refused; Refresh asks again on the new connection.
- **Bounds.** 8 MiB a file, 1 MiB and 50,000 lines of it as text, 2,000 characters a line, 24 megapixels an image, 2,000
  names a folder, 30 seconds a command, 32 pages behind Back. One table or
  code block of a document: 300 rows, 600 cells, 30,000 letters, as it is laid out whole. What is cut says so. A file is read as long as it was at
  first, so a log may grow; one that says it is empty, as those of `/proc` do, is not read.
- **Untrusted text.** Names, contents and errors pass `text` before they are drawn. Paths reach the host as single-quoted
  words of a fixed script.
- **Copy.** A tap selects a line, a second tap the lines up to it, a pointer drag characters; Copy or Command-C copies
  what the file has: tabs and no line numbers.
- **git runs nothing.** Only `git check-ignore` runs, with file-system monitor, hooks and every transport off. It
  gets five seconds: a repository can make it wait for ever with a pipe for `.gitignore`. Then nothing is left out.
- **Links.** Only an `http` or `https` address in a document is a link. A tap shows the whole address first; **Open in
  Browser** opens it. Pictures in Markdown are never fetched: their text is shown.

## Traps met

- A shell comment after `;;` on a one-line `case` swallows `esac`.
- `git --literal-pathspecs check-ignore` fails, and with stderr dropped it looks as if nothing were ignored.
- A picture painted with `paint_image` stays in the atlas until `Window::drop_image`.

## Weak or untested

- `ssh.rs` is only type-checked, and nothing here has run on an iPad. Whether closing the tunnel ends the command on the
  host is not known. Ending a tunnel may take up to 12 seconds, and the next question waits for it.
- Cancel stops the transfer, not parsing or decoding that has begun; the late answer is dropped.
- Scripts ran only with Linux's `/bin/sh` and git 2.43, not on macOS; a reviewer ran them with bash, BusyBox, ksh, yash and
  zsh, before the time limit of git was added.
- Someone who can write to the folder can put a pipe in the file's place between the check and the read, and hold one
  shell of the account; the app gives up after 30 seconds.
- Finger scrolling over selectable lines, VoiceOver, themes and app zoom were not looked at.

## Not built

- **PDF pages.** Drawing them needs PDFKit or Core Graphics calls, which are `unsafe` and so belong in herdr-uikit, or a
  PDF crate that is not in the lock file. The sheet names the file a PDF and gives its size.
- **Mermaid drawings.** They need a Mermaid renderer, which is not in the lock file. The block is shown as its source.
- **Same-host pictures** and relative links in a document, and a plain `[Image #1]` that has no link.
