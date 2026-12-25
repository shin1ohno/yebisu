# Program farm

Starts real terminal programs in a clean, private home, for recordings of real
typing. No login, no question at the start, no real key, no network.

```sh
MOCK_PORT_FILE=/tmp/lab.url MOCK_LOG=/tmp/lab.log python3 mock_llm.py &
export LAB_MOCK_URL=$(cat /tmp/lab.url) LAB_RUN_DIR=$(mktemp -d)
LAB_VARIANT=twoline bash/run.sh          # or: hc run --bg --json -- env ... bash/run.sh
./check.py /path/to/herdr-core           # every entry of manifest.json, about 4 minutes
./check.py /path/to/herdr-core codex vim/rc claude/default/2.0.77
```

- `<id>/run.sh` needs an **empty** `LAB_RUN_DIR` and `LAB_MOCK_URL`. `LAB_VARIANT`
  and `LAB_VERSION` are optional; `manifest.json` lists them, with the text that
  means "ready", the keys that leave, the kind of cursor and the special keys.
- `password` with the variants `shell`, `nobody`, `zsh` and `fish` waits at a prompt,
  so that the command that asks is typed too: `read -s x`, `./mask '*'`, `./slow`,
  `./form`, `ssh -F ../ssh_config lab-host`, `sudo true`, `passwd`.
- `password` with `remote` has hosts that a key opens (`near`, `far`, `locked`) and
  scripts that break the connection; with `commit`, a git project that asks for a
  passphrase or a token around the editor; with `silent`, programs in 17 forms and
  9 languages that ask in the open and then once more, unseen, behind the same
  prompt.
- `fetch.sh` installs the extra Claude Code and Codex versions into `LAB_PROGS`
  (default `/tmp/typing-lab-progs`), outside the repository.
- `mock_llm.py` takes its speed, length and language from the environment; the
  list is at its top. `FINDINGS.md` says what each program draws.

## Real and mocked

Real: every program, its version, its screen, the Herdr 2 server, the sudo,
passwd, ssh and git prompts. ssh talks to a real sshd that is its own child, over
a pipe. sudo and passwd run as `nobody`, whose password is locked.

Mocked: the model. Claude Code and Codex stream a fixed text from `mock_llm.py`,
which also gives the session title and says "log in" to git. It is slower or
faster than a real model only as you set it, and it never asks for a tool.

## Isolation

- `lib.sh` starts each program with `env -i` and a short list of variables, in a
  mount namespace where `/home/claude` and `/root` are empty. That second part
  matters: Claude Code looks for a token at a fixed path under `/home/claude`,
  whatever HOME says. If the homes cannot be hidden, nothing starts, so the
  scripts need root.
- `HTTPS_PROXY` points at the mock, which refuses and logs the host. Codex asks for
  `raw.githubusercontent.com`; Claude Code 2.0.77 asks for `registry.npmjs.org`.
- `MOCK_LOG` says `"auth": "dummy"` for the made-up key and `UNEXPECTED` for any
  other. Stop a recording that shows `UNEXPECTED`.
- Codex's background daemon is off; it would outlive the terminal.

## Traps

- End a core with `hc server stop`. Killing it leaves `herdr-core hold`, which
  keeps the programs and starts a new core.
- `hc keys` knows names and ASCII letters only, no punctuation and no Japanese,
  and `hc send` pastes and presses enter. Both wait about 3 s after a viewer has
  typed. Type through an attached stream.
- `hc read` joins rows that the terminal wrapped, so it cannot show where a long
  line broke. Take rows from the stream.
- Needed packages on Ubuntu 24.04: zsh fish neovim openssh-client openssh-server
  bubblewrap zsh-autosuggestions zsh-syntax-highlighting (vim, nano, less, sudo,
  git and Node were there).
