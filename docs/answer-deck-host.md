# yebisu-ask: the answer deck's helper on a host

`yebisu-ask` runs as the PermissionRequest hook of Claude Code and puts each
question on yebisu's answer deck. `docs/answer-deck.md` is the contract between
the two. It needs Python 3.9 or later, Claude Code 2.0.45 or later and
herdr-core 0.1.13 (`hc` or `herdr-core` on PATH, in `~/.local/bin`,
`~/.cargo/bin`, `/opt/homebrew/bin` or `/usr/local/bin`).

## Install

    python3 host/build.py                              # makes target/yebisu-ask, one file
    scp target/yebisu-ask HOST:                        # to every host that runs agents
    ssh HOST ./yebisu-ask install --dry-run            # shows the change
    ssh HOST ./yebisu-ask install

`install` copies the file to `~/.local/share/yebisu-ask/yebisu-ask` and adds one
hook at the end of `hooks.PermissionRequest` in `~/.claude/settings.json` (or
under `CLAUDE_CONFIG_DIR`). It keeps every other setting, writes a `.bak` copy
beside the file first, and changes nothing when run again. To update, run
`install` from the new file: only the copied file changes, never the hook.
`uninstall` takes both out. Restart Claude Code sessions that were open during
`install`.

`yebisu-ask status` shows whether the hook is installed and herdr-core answers;
`yebisu-ask list` shows the questions on the deck.

## What changes for the agent

| Where | Effect |
|---|---|
| `claude -p`, and a host without a running `default` core outside Herdr | None: the hook ends at once without output |
| Claude Code | Its dialog appears as before. The first answer counts, from the terminal or the deck |
| Claude Code's subagents | They show no dialog while the hook waits. The deck can give the question back |
| Any failure of the helper | None: no output, so the agent's own dialog decides |

A question stays on the deck for 23 h 55 min. After that only the terminal has
it.

The deck offers a lasting permission only when the helper read its label from
the agent's own dialog and can account for every word of it with what Claude
Code itself suggested. Other lasting labels are listed as terminal only.

## What is stored where

| Place | Content | How long |
|---|---|---|
| herdr-core's documents, `~/.local/state/herdr-core/default/docs.json` on that host | The whole question: command, changed lines, plan, the agent's last message, paths, the dialog's text | While it is open. An answer replaces it |
| the same | What became of a question: a random id, choice, time and the digest of the card. Never the question, a text or the answers | Until the slot is needed again |
| `~/.local/state/yebisu-ask/log` | Times, slot numbers, kinds of failure; never question text | The last 512 KiB |
| `~/.local/state/yebisu-ask/locks/` | Empty files, one per slot and core | Stay |

The words of an answer are in docs.json from the moment yebisu writes them until
the helper takes them, usually well under a second.

Nothing leaves the host except to a client connected to its herdr-core. Changed
lines can contain secrets that are in the files. Every program that runs as the
same user can read these documents and could write an answer; the same programs
can already press keys in the terminal with `hc keys`.

## Tests

    python3 -I -B scripts/run-python-tests.py host/tests        # part of just test

The live suite runs the real CLI in a real herdr-core, each with a private home
and a scripted model on 127.0.0.1. No account is used and nothing is spent.

    cd host/tests/live
    YEBISU_HERDR_CORE_TEST_BINARY=/path/to/hc python3 -B -m unittest -v test_claude

`YEBISU_CLAUDE_TEST_BINARY` names another Claude Code than the one on PATH. Run
the suite for every new version: the deck stands on how it treats its hook,
`test_a_late_no_does_not_touch_the_next_question` first of all.
