# Answer deck: contract between agent, host helper and yebisu

The deck shows the questions agents wait on, from every connected Herdr 2 host,
and delivers the owner's answer to that question and no other.
Baseline for comparison: 2c5fd08 (open each agent's terminal, press its keys).
The helper is described in docs/answer-deck-host.md.

## Decision: answers go to a request, not to a screen

Observed 2026-12-24 with Claude Code 2.1.358, Codex 0.180.0 and herdr-core
0.1.13, unless another version is named:

- Two parallel tool calls in Claude Code raise two dialogs one after another,
  both with `1. Yes` first. A `1` typed for the first can land on the second.
  No key can be made conditional on what is on the screen, so keys cannot meet
  "zero answers to the wrong question".
- Claude Code runs a `PermissionRequest` hook beside its dialog. The hook gets
  the whole tool input, and its output decides that one request. Output that
  comes after the terminal's own answer is discarded.
- Codex cannot be held in a hook. Its current models call tools from a script
  whose timer runs on while a hook waits: after 30 s the model was called
  again, the turn ended as `done`, and a late Yes still ran the command.
- Codex's app-server daemon sends a waiting request to every client that joined
  the thread, beside the terminal's own dialog, and takes one answer.
- `doc.set` writes only over the version it names.

So `yebisu-ask` on the host publishes each question as a versioned herdr-core
document, and yebisu writes the answer over exactly the version it drew. Herdr
is not modified, the deck never types a key, and agent state on the board still
comes only from reported fields (docs/p6-board.md).

A card exists only for a question put to the owner, never for a check that
comes before one (Codex's automatic reviewer).

## Processes on the host

| Process | Life | Does |
|---|---|---|
| hook | one Claude Code request | waits for the keeper's word, prints it, ends |
| keeper | the same request, until its final state | owns the slot, follows the agent's record, starts the recommendation |
| `yebisu-ask watch` | one per user, held by a lock | frees slots whose owner died; is the client of Codex's daemon |

- The keeper is double-forked into its own session with stdin, stdout and
  stderr on /dev/null. A child that is only `setsid` was killed with the hook on
  older versions, and one that holds the hook's output makes Claude Code drop
  the decision without a message.
- The hook prints, flushes and exits at once, and prints only a word that came
  whole. It also exits within a second when its stdout hangs up (POLLHUP or
  POLLERR, asked for with POLLOUT, because macOS reports neither on its own):
  that is how a killed agent shows. The keeper sees the hook's end as
  end-of-file on a pipe.
- A write of the question without a reply counts as written: its keeper stays
  with the slot and reads it on a new connection. The keeper also goes on trying
  for an hour to write a final state while the core is away.
- Whoever publishes a slot holds an exclusive file lock for it until the final
  state. A lock that can be taken means the owner is dead, after a kill or a
  reboot too. The lock files' folder comes from the user's home in the password
  database, not from the environment, and has a folder for each core id, because
  slot 7 of one core is not slot 7 of another.
- Any failure of the helper means "ask in the terminal": exit 0, no output.

Hook entry for Claude Code, frozen (command, matcher `*`, timeout); updates
change only the file behind it. It is the same on every host, because hosts may
share one settings file:

    /bin/sh -c 'p="$HOME/.local/share/yebisu-ask/yebisu-ask"; [ -r "$p" ] && exec python3 -I "$p" hook claude; exit 0'
    timeout 86400

`PermissionRequest` is the only event installed. An event name the installed
version does not know turned off the whole settings file on 2.0.45 and stops
newer versions at a warning screen. Nothing is installed below the oldest
version that passes the whole live suite, 2.1.195 (host/yebisu_ask/versions.py).
No hook is installed for Codex.

The keeper ends its hold 5 minutes before the timeout. The timeout is never
above 2147483 s: older versions then kill the hook at once.

### Reaching herdr-core

All documents are in the host's `default` session, whichever session the agent
runs in. The helper speaks to that core's own socket. Inside Herdr it finds it
beside the terminal's own socket (HC_TERMINAL_SOCKET), elsewhere by the same
rules as yebisu's `discover.py`; the socket takes the lines that `hc connect`
relays. So no connection of the helper can start a core: with `hc connect`, a
core that stopped between a check and the call would have come back.

It starts a core at most once, for the first publication from inside a Herdr
terminal when nothing listens. For that it runs `hc connect --session default`
with the home folder as working directory and only HOME, USER, SHELL, a system
PATH, LANG, XDG_RUNTIME_DIR and, when it is not the usual one, XDG_STATE_HOME in
its environment: `HC_SOCKET` silently overrides `--session`, and a core keeps the environment of whoever started it
for every later terminal.

A subscribed plain connection answers no calls. Subscribe first, then read, and
make calls on a second connection.

## Documents

Slots `yebisu-ask-NN` (NN = 00..63) and their recommendations `yebisu-ask-NN-r`.
There is no index.

A version is valid only on the connection it was read on: after a damaged or
restored docs.json versions start again under the same core id. Terminal
addresses repeat between sessions, and slots between cores.

| state | written by | content |
|---|---|---|
| `open` | helper | `{v,id,state,card}`; `card` is one string of JSON text (below) |
| `answered` | yebisu, over the drawn version | `{v,id,state,answer_id,shown_digest,from,answer:{choice,text?,answers?}}` |
| `received` | helper, over that `answered` version | it takes this answer and is about to give it to the agent |
| `applied` | helper | the agent's own record shows the decision was used. A `release` goes straight here |
| `superseded` | helper | decided elsewhere, or the answer had no effect. `why`: `terminal`, `gone`, `unused` |
| null | helper | free |

- `id` is 128 bits in hex. Helpers write `v` 2. The digest of a question is the
  SHA-256 of the UTF-8 bytes of `card`. It is not in the slot: yebisu computes it from the string it
  parsed and drew, the helper from the string it wrote. It covers everything on
  the card.
- `received`, `applied` and `superseded` carry `{v,id,state,at_ms}` and, when
  there was an answer, its `answer_id`, `choice`, `from` and `shown_digest`.
  Never the text, the answers or the question.
- `answer_id` is random, made by yebisu. Only an own `answer_id` means "your
  answer was used". `from` is a claim, not proof.
- A final state stays in its slot. A new question takes a null slot first, then
  the one whose final state is oldest. `-r` becomes null when its question is no
  longer open.
- A slot whose owner is dead: `open` becomes null, `answered` becomes
  `superseded` with `gone`.
- The whole slot document is at most 900 KiB as UTF-8 JSON. File content is cut
  first, a command never, and the card says `truncated`. A question that still
  cannot be published stays in the terminal.
- No free slot: the question stays in the terminal.

### Card

    {"created_ms":0,"hold_until_ms":0,"host":"...","agent":"claude"|"codex",
     "agent_version":"...","agent_session":"...","session_name":"...",
     "session":"default","terminal":"t7","dialog_hidden":false,"attach":"",
     "project":"...","session_cwd":"...","cwd":"...",
     "question":{"kind":"permission"|"question"|"plan","tool":"Bash",
       "title":"Run a command","agent_note":"...","command":"...","body":"...",
       "files":[{"path":"...","change":"add"|"edit"|"delete"|"move","note":"",
                 "hunks":[{"old_start":1,"new_start":1,"lines":[["-","a"],["+","b"]]}]}],
       "asks":[{"question":"...","header":"...","multi":false,"own_words":true,
                "options":[{"label":"...","description":"...","preview":""}]}],
       "grants":["..."],"extra":[["name","text"]],
       "warnings":[{"code":"outside_project"|"other_directory","path":"..."}],
       "context":"the agent's last message before asking",
       "terminal_text":"...","truncated":false},
     "choices":[{"key":"allow","n":1,"label":"Yes","then":"runs"|"goes_on"|"stops",
                 "style":"primary"|"default"|"danger","grants":["..."],
                 "text":"none"|"required"}],
     "terminal_only":[{"n":2,"label":"..."}]}

Every field is there; one that does not apply is empty (`""`, `[]`), except that
`n`, `terminal` and `hold_until_ms` may be null.

- `terminal` and `session`: set only when the agent process that started the
  hook is the foreground program of that terminal (its terminal process group is
  the `foreground.pid` of `terminal.get`). `HC_TERMINAL_ID` alone names another
  agent's terminal in tmux, in Claude Code's background sessions and in Codex's
  daemon. Null: the card says so and has no terminal button. `attach` is the
  command that reaches a background session, if there is one.
- `dialog_hidden`: the agent shows no dialog while the helper waits. True for
  Claude Code's subagents.
- `title` is the helper's, made from the tool name. `agent_note` is the agent's
  description or reason, and is labelled as the agent's words.
- `cwd` is where this call runs, `session_cwd` where the agent was started
  (`CLAUDE_PROJECT_DIR`; Codex's thread). Neither dialog can be relied on to
  show a difference; the card always does. The warning `other_directory` is for
  a `cwd` outside the project (the git root of `session_cwd`), not for a folder
  inside it.
- `terminal_text`: Claude Code's dialog as read from its verified terminal, once
  it shows this very call: the whole command, address or path, and for an edit
  only changed lines that are on the card. Calls that look alike wait behind one
  dialog, and the dialog before may still be up. The same dialog must be read
  twice, because a screen can be read while it is being drawn. It carries warnings the hook does not get. It is
  evidence only and never changes agent state. Empty: the card says that the
  terminal may show a warning the deck cannot see.
- `grants`: what Yes also allows beside the call. `extra`: every input field the
  helper does not know, as it came.
- `choices` may be empty: the card is then read-only.

Everything in a slot is untrusted. yebisu draws it as plain text and never runs
it. In commands and paths only U+0020 to U+007E, kana, CJK ideographs, Japanese
punctuation and full- and half-width forms (without U+FFA0) are drawn as they
are; anything else is drawn as `<U+XXXX>`. Newline is a line break. Long runs of
spaces and blank lines become a counted marker. Prose and diffs show control,
bidirectional and zero-width characters this way.

### Choices

Question options are the agent's labels, word for word. Labels read from the
dialog on screen keep their number in `n`. Without `n` the words are the
helper's. The card always says that the terminal may offer more.

Claude Code:

| key | offered on | hook output |
|---|---|---|
| `allow` | permission | allow |
| `always` | permission, see below | allow with exactly the updates in `grants` |
| `stop` | permission, question; not a subagent | deny with a fixed message: the owner said no, stop and wait for them |
| `decline` | a subagent's permission or question | deny with a fixed message: it goes on |
| `tell` (text required) | all | deny with the text as the owner's words: it goes on |
| `plan-each` | plan | allow, the drawn plan, `setMode default`, which only ever asks more |
| `plan-edits` (`danger`) | plan | allow, the drawn plan, `setMode acceptEdits` |
| `answer` | question | allow with the answers |
| `release` | all | nothing: the question goes back to the terminal |

- The helper never sends `interrupt`. After the terminal had answered one call,
  a late deny with `interrupt` cancelled the next, unanswered question in every
  recorded version from 2.1.41 to 2.1.358. So the terminal's own No stops the
  agent at once, and the deck's asks it to stop; the card says "asks the agent
  to stop".
- `updatedPermissions` (`always`, `plan-edits`) is offered only from 2.1.286 on.
  In six recorded versions from 2.1.41 to 2.1.241 a late allow with a rule or a
  mode ran the next question unasked, and the ones after it. Below 2.1.286 a
  plan's Yes that changes the mode is in `terminal_only`. A version is accepted
  from the recordings, never by guess: a newer one is recorded again before the
  limit moves.
- A late plain allow or plain deny, an allow with `updatedInput` and a late
  question answer never touched another request in any recorded version.
- No choice that lets the call run takes text: the agent would never see it. An
  answer with text for such a choice is refused.
- `always` is offered only when the dialog was read from the screen, its label
  names every update and nothing else, and the updates are among those Claude
  Code itself suggested. `grants` lists each rule word for word and the settings
  it goes to. It is `danger`, never recommended, and not offered on a card with
  a warning or cut text. Auto and bypass mode are never offered. Any other
  lasting label is in `terminal_only`.
- A plan has a Yes only when the hook input names `planFilePath`; versions
  without it approve whatever the file says. The plan goes back as the drawn
  text plus one newline, which makes Claude Code approve the drawn text. The
  helper compares the file with the drawn plan while it waits and before it
  answers. If they differ it sends nothing: the old question ends as
  `superseded` with `gone`, and the new plan is a new question.
- A `truncated` card has no choice that lets the call run.

Codex: `accept` "Yes", `decline` "No, carry on without it", `cancel` "No, and
stop", and `tell` (text required). `tell` adds the text to the running turn,
beginning with the command or file it is about, and then declines. Codex's
lasting choices are in `terminal_only`. There is no `release`: its dialog is
open at the same time.

`answers` has one entry per ask, in order: `{"options":[0,2],"text":"..."}`. A
single choice takes one option or a text; `multi` takes options, a text, or
both. The helper maps the places to its own raw labels, adds the option's
preview, and in `multi` alone JSON-quotes a part that holds a comma or a double
quote. A missing entry or an unknown place is refused.

### Recommendation

`{"v":2,"id":"...","digest":"<of the card>","choice":"allow","answers":[...],
"text":"...","headline":"...","reason":"...","checked":["..."],
"look":[{"path":"...","line":1,"why":"..."}],"risk":"low"|"medium"|"high"}`

Drawn only for its id and digest, in an area of its own that no agent text can
enter, and called unverified. It never answers by itself and never proposes a
`danger` choice or `release`. `headline` has at most 28 full-width characters,
`text` and a text in `answers` 120, `look` 3 entries.

The risk shown is high, whatever the model says, when the card has a warning in
its terminal text, a path outside the project, another directory or cut text.
Otherwise it is the model's opinion and named so.

## Answer sequence

1. yebisu holds connection, slot, version, id and digest of the card it drew.
2. The owner answers. yebisu puts the answer in its ledger on the device, then
   writes `answered` over that version.
3. `conflict`: nothing was sent. yebisu reads again and shows what is there,
   marked as changed. It never retries an answer against a new version.
4. The helper checks id, digest and that the answer fits. If not, it writes the
   same `open` value again. If so, it claims the answer by writing `received`
   over exactly that `answered` version. Only when that write succeeded does it
   give the decision to the agent. On `conflict` it gives nothing and reads
   again. If the reply is lost, a `received` with this `answer_id` in the slot
   means that the claim succeeded.
5. The card leaves the deck at `received`. It is listed as sent until `applied`
   or `superseded`; `superseded` comes back to the owner.
6. No `received` after 5 s: "not confirmed". The owner may take the answer back:
   yebisu writes the drawn `open` value over its own `answered` version. Only
   when that succeeds was it "not delivered". `conflict` means that the helper
   was faster.
7. No reply to the write: the outcome is unknown. If the connection is alive, a
   read on it settles it. If it is gone, and the slot on a new connection still
   holds the same open card, yebisu first writes that same value over the
   version just read. That stops the old write from ever landing. Only then can
   the card be answered again. After a restart yebisu does this for every ledger
   entry without an outcome.

A new version with the same id and card is no change, for helpers and decks. On
a new connection every version is dropped and all slots are read again.

The helper reads its slot after every event and reconnect. If the slot does not
hold its question and nothing is decided, it publishes the same id and card
again. If it cannot do so for 10 s, it gives a question with a hidden dialog
back to the terminal; otherwise it keeps trying. The same holds for a question
asked while the core is down: it waits for the core as long as its dialog does.
Outside Herdr a hidden dialog does not wait for a core that is not there.

## What the agent's record shows

Claude Code's hook input names no call, so the helper finds the call by tool and
input:

- The input of the record is what the model wrote. The hook's may have defaults
  filled in, an absolute path, or be rewritten by another hook. When no call has
  this input, all calls of the tool that waited when the hook started stand for
  the question. It can then close late, but not while it waits.
- Only results stamped after the hook started count. A `tool_result` with
  `toolDenialKind: interrupted` does not count while the hook lives: a second
  terminal on the same session writes one for a question that still waits.
- A question is closed when such a result exists and no matching call is left
  open. Two identical questions at once stay two cards.
- `call-started`, `declined-call` and results decide. The helper looks once more
  before it claims an answer. Versions without `call-started`, and tools that do
  not write it, show a terminal's Yes only when the call ends.
- A subagent's records are in `*/subagents/agent-<agent_id>.jsonl` of any
  session of the project (`/clear` moves them), a workflow agent's in
  `*/subagents/workflows/*/agent-<agent_id>.jsonl`. The main agent's record never
  stands in for them.
- An answer is `applied` when the call did what it said, else `superseded`. The
  answer to a question counts by `"question"="answer"` in the result. A lasting
  permission counts only by the row about the hook, which comes when the call
  ends.
- `unused`: the same dialog still stands 10 s after the answer and nothing is on
  record. Claude Code drops a hook's Yes for MCP tools that need a person
  (`anthropic/requiresUserInteraction`). For a subagent, whose dialog cannot be
  read, such an answer stays at `received`.
- `planFilePath` is used only when that file holds the plan at the first look.
  2.1.241 passes on a path that the model made up, and the file's content would
  have gone to the deck, and with a Yes to the model.

Codex: the item of the request decides. A question ends at the first of
`serverRequest/resolved`, `item/completed` or the end of its turn. No is
`applied` only when the item completed as `declined`. Yes is `applied` when the
request was resolved after our answer and the item completed, or nothing ended
within 2 s. Escape right after a Yes stops the turn: a file change then has no
completed item, and a command ends as `failed` without an exit code. Either may
have run or not (0.174.0, 0.180.0), so such an answer stays at `received`, as does
one to a form without an item.

## Codex

`yebisu-ask watch` connects to
`$CODEX_HOME/app-server-control/app-server-control.sock` (seen on 0.165, 0.174
and 0.180), listens for `thread/status/changed`, and joins every thread that
waits, subagents included.

- A slot's id comes from the daemon's process (id and start time) and the
  request id. After a daemon restart request 0 is another question; after a
  reconnect to the same daemon it is the same one. Losing the daemon ends every
  card from it.
- An answer goes only to a request that is open on this connection. No error and
  no default reply is ever sent to a request: Codex takes one as an answer.
- Full cards: commands, file changes (the diff comes from the item), questions
  with options, permission requests, the yes or no before an MCP tool runs, and
  MCP forms made of choices, yes/no and text whose fields are all required.
  Read-only cards: any other form, a change whose item never came, a question
  marked secret, and "Implement this plan?". That last one is no request: the
  helper sees a turn that ended with a plan, and its card stays until the next
  turn, also when the terminal said "No, stay in Plan mode".
- The request for a file change names no file. Its content is in the item that
  began before. Versions before 0.180.0 do not tell a client that joins late of
  that item, so the helper asks for the items of the running turn
  (`thread/resume` with `initialTurnsPage`).
- `isBlocking: false` in a question does not mean that Codex goes on: on 0.180.0
  the model was not called again for 45 s, and took the answer. A question asked
  with `request_user_input_async` is only a message, and has no card.
- `additionalPermissions` was seen in a real request (0.180.0, behind the feature
  `exec_permission_approvals`). `networkApprovalContext` was not.
- 0.165.0 sends no `item/completed` for a command refused while another one
  waits, so that No stays at `received`. Its MCP approvals name the tool only in
  their message.
- The request does not say whether a command leaves the sandbox. The card says
  that it may.
- `terminal` is always null: the daemon names no terminal. Closing the terminal
  does not stop the agent, with one exception that matters in Herdr: herdr-core
  0.1.13 ends everything a terminal started when that terminal ends, and the
  first Codex terminal started the daemon. Closing it, or quitting Codex in it,
  ends the daemon and the questions of every other Codex. The card says that the
  agent goes on unless its daemon was started in the closed terminal.
- Sessions outside the daemon (`--no-daemon`, `-c`, older versions) have notices
  only.

## What has no card

A notice says which terminal waits and opens it. The deck never answers it.
Sources:

1. A terminal reported `blocked` for a few seconds that no `open` slot names.
   This also catches an answer the agent dropped.
2. A record in `~/.claude/sessions/` with status `waiting` whose session has no
   card: tmux, background sessions, versions that report no status.

A blocked Codex terminal counts as a Codex card when its title and folder match
exactly one open card and that card matches no other blocked terminal.

Always notices: folder trust, sign-in, hook review, MCP forms and the sandbox's
network prompt in Claude Code, and prompts of auto mode. Some of these report no
status and cannot be noticed.

A question asked in plain text at the end of a turn looks like finished work. It
is not a card. The deck lists agents that ended their turn.

The deck always shows what it cannot see: hosts not connected, a `default` core
that is absent or not read, machines added to a core, agents that report no
status, and Codex outside its daemon. It never says "nothing waiting" while that
is not empty. It reads only the `default` core it is connected to and ignores
events that name a machine.

## Release

`release` gives a Claude Code question back without deciding. For a hidden
dialog, opening the terminal does it first. When the hold ends undecided the
helper does the same, and the waiting dialog becomes a notice.

## Preparing recommendations

Off until the owner names hosts and excluded repositories in
`~/.config/yebisu-ask/config.json`. Then, per question:

    claude -p --restricted --strict-mcp-config --tools Read,Grep,Glob
      --permission-mode dontAsk --no-session-persistence --max-budget-usd N
      --settings <deny rules>

- Without `--restricted` the repository's hooks and MCP servers ran and an
  `@path` in the question sent that file to the model. A Claude Code without the
  flag prepares nothing. With it, an `@path` inside the repository was still read,
  so the helper writes every `@` of the question as an escape.
- The prompt is the helper's own text, then the question as JSON, on standard
  input. The run starts in the git root of `session_cwd`, never of `cwd`.
- Excluded means: same real path, same git common directory, or same first
  commit as an excluded repository, for the run's folder and every path on the
  card, or a command that names it. No match can be decided: no run. An excluded
  folder inside a repository is only that folder, and is denied by rule.
- A run starts when the question has been open for 60 s, one at a time per host,
  and is stopped when the question is no longer open or after 5 minutes. Runs
  per day and money per run are limited, by default too.

## Limits and records

- Whoever has the user's account and the core's socket can write an answer,
  press the dialog's keys or run a command without asking. The deck does not
  prevent that. Only a sandbox that blocks the socket, or another user, does.
- What an own ledger entry does not explain is listed as "decided without this
  device", with time and command as far as known: answers from other devices,
  forged ones, and the terminal's own.
- The ledger holds host, slot, version, id, digest, answer_id, choice, times and
  outcome. Never question, answer or reason text. It is a size-capped file of
  its own, not the diagnostics file (docs/logging.md).
- An answer without a ledger entry never counts as the owner's.
