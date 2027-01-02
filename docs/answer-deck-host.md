# yebisu-ask: the answer deck's helper on a host

`yebisu-ask` puts the questions of Claude Code and Codex on yebisu's answer deck.
`docs/answer-deck.md` is the contract between the two. It needs Python 3.9 or
later, herdr-core 0.1.13 (`hc` or `herdr-core` on PATH, in `~/.local/bin`,
`~/.cargo/bin`, `/opt/homebrew/bin` or `/usr/local/bin`), Claude Code 2.1.195 or
later, and Codex 0.165.0 or later with its app-server daemon.

- For Claude Code it is the PermissionRequest hook: one small process beside each
  waiting question.
- For Codex it is `yebisu-ask watch`: one process per user, a client of Codex's
  own daemon. It never starts that daemon.

## Install

    python3 host/build.py                              # makes target/yebisu-ask, one file
    scp target/yebisu-ask HOST:                        # to every host that runs agents
    ssh HOST ./yebisu-ask install --dry-run            # shows the change
    ssh HOST ./yebisu-ask install

`install` copies the file to `~/.local/share/yebisu-ask/yebisu-ask` and adds one
hook at the end of `hooks.PermissionRequest` in `~/.claude/settings.json` (or
under `CLAUDE_CONFIG_DIR`). It keeps every other setting, writes a `.bak` copy
beside the file first, and changes nothing when run again. Then it

- runs Claude Code (from 2.1.286 on, where `claude -p` runs this hook) once in
  an empty folder with a stand-in for its model on 127.0.0.1, to see that the
  hook runs. Your other user hooks may run too in that moment. No account is
  used;
- says which agents can reach herdr-core from their sandbox;
- starts `yebisu-ask watch` in the background, in place of an older one.

To update, run `install` from the new file: only the copied file changes, never
the hook. `--dry-run` and `status` name the helper's build by the start of its
SHA-256. `uninstall` takes everything out; hosts that share one settings file lose
the hook together. Restart Claude Code sessions that were open during the first
`install`. After a reboot, `yebisu-ask watch --detach` starts the watch again.

A command given to ssh gets a short PATH. `install` therefore also looks for
`claude` in `~/.local/bin`, `~/.claude/local`, `/opt/homebrew/bin` and
`/usr/local/bin`, and prints which one it checked. If yours comes from nvm or the
like, or if you set CLAUDE_CONFIG_DIR in your shell, run `install` in a terminal
on that host.

`install` and `status` warn when `disableAllHooks`, or `allowManagedHooksOnly` in
the managed settings, keeps the hook from running. They do not see the same key
in a project's own settings, where `/hooks` writes it, or in settings managed
elsewhere.

`yebisu-ask status` shows what is installed, whether the versions are inside the
limits and what answers; `yebisu-ask list` shows the questions on the deck.

## What changes for the agent

| Where | Effect |
|---|---|
| `claude -p` | None: the hook ends at once without output |
| Claude Code while no `default` core runs | None: its dialog appears as before. The hook waits beside it and puts the question up when a core comes |
| Claude Code | Its dialog appears as before. The first answer counts, from the terminal or the deck |
| Claude Code's subagents | They show no dialog while the hook waits. The deck can give the question back |
| Codex | Its dialog appears as before. The first answer counts |
| Any failure of the helper | None: the agent's own dialog decides |

A Claude Code question stays on the deck for 23 h 55 min. After that only the
terminal has it.

- The deck offers a lasting permission only when the helper read its label from
  the agent's own dialog and the label names exactly the rule that Claude Code
  would store. In 2.1.358 a quarter of the recorded labels name a wider rule, such
  as `terraform *` for one exact command. Those stay in the terminal.
- Lasting permissions are offered from 2.1.286 to 2.1.358 only. To move a limit:
  record the version with `scripts/ask-corpus`, run the live suite against it,
  then change `host/yebisu_ask/versions.py`.
- In 12 of 2,524 recorded questions Claude Code had not started its hook one
  second after the dialog opened, and never did. The machine was busy; the cause
  is open. Such a question has no card. yebisu's notice for a blocked terminal
  covers it.

## Recommendations

Off until you write `~/.config/yebisu-ask/config.json` on the host:

    {"recommend": {"enabled": true, "exclude_paths": ["~/work/private"],
                   "model": null, "max_per_day": 60, "max_usd_per_run": 0.20}}

When a question has been open for a minute, one `claude -p` run per host at a
time reads the repository and proposes an answer, with your account. It can use
Read, Grep and Glob there and nothing else: no commands, writes, web, MCP
servers, hooks or saved session.
`max_usd_per_run` is given to Claude Code as `--max-budget-usd`.

An excluded repository is recognised in its worktrees, clones and links too. When
the question's folders, files or command touch one, or a copy of one lies inside
the repository that would be read, there is no run. Neither is there when git
cannot tell, as for a shallow clone, or when looking takes more than 10 s. If an
entry does not exist, no question of that host gets a run.

## What is stored where

| Place | Content | How long |
|---|---|---|
| herdr-core's documents, `~/.local/state/herdr-core/default/docs.json` on that host | The whole question: command, changed lines, plan, the agent's last message, paths, the dialog's text | While it is open. An answer replaces it |
| the same, `yebisu-ask-NN-r` | The recommendation | As long as its question is open |
| the same | What became of a question: a random id, choice, time and the digest of the card. Never the question, a text or the answers | Until the slot is needed again |
| `~/.local/state/yebisu-ask/log` | Times, slot numbers, kinds of failure; never question text | The last 512 KiB |
| `~/.local/state/yebisu-ask/locks/` | Empty files, one per slot and core | Stay |
| `~/.local/state/yebisu-ask/recommended` | Today's date and number of runs | Until the next run |

The words of an answer are in docs.json from the moment yebisu writes them until
the helper takes them, usually well under a second.

Nothing leaves the host except to a client connected to its herdr-core, and to
your Claude account when recommendations are on. Changed lines can contain
secrets that are in the files. Every program that runs as the same user can read
these documents and could write an answer; the same programs can already press
keys in the terminal with `hc keys`.

## Tests

    python3 -I -B scripts/run-python-tests.py host/tests        # part of just test

The live suite runs the real CLIs in a real herdr-core, each with a private home
and a scripted model on 127.0.0.1. No account is used and nothing is spent.

    cd host/tests/live
    YEBISU_HERDR_CORE_TEST_BINARY=/path/to/hc YEBISU_CODEX_TEST_BINARY=/path/to/codex \
      python3 -B -m unittest -v test_claude test_codex test_recommend

`YEBISU_CLAUDE_TEST_BINARY` names another Claude Code than the one on PATH. Run
the suite for every new version: the deck stands on how it treats its hook,
`test_a_late_no_does_not_touch_the_next_question` and
`test_a_late_lasting_yes_does_not_reach_the_next_questions` first of all.
