# Answer deck: contract between agent, host helper and yebisu

The deck shows every question an agent waits on, from every connected Herdr 2
host, and delivers the owner's answer to that question and no other.
Baseline for comparison: 2c5fd08 (open each agent's terminal, press its keys).

## Decision: answers go to a request, not to a screen

Observed 2026-12-24 with Claude Code 2.1.358 and Codex 0.180.0:

- Two parallel tool calls in Claude Code raise two dialogs one after another,
  both with `1. Yes` first. A `1` typed for the first can land on the second.
  Nothing in `terminal.keys`, `terminal.send` or an attached stream can make a
  key conditional on what is on the screen, so keys cannot meet "zero answers
  to the wrong question".
- Claude Code runs a `PermissionRequest` hook beside its dialog. The hook gets
  the whole tool input, and its output decides that one request. After the
  dialog was answered in the terminal, the old hook's late output was discarded
  and the next request was untouched.
- Codex runs its `PermissionRequest` hook before its dialog and shows
  `Running hook` meanwhile. Its output decides that one call.
- `doc.set` in herdr-core 0.1.13 writes only over the version it names.

So a small helper on the host, `yebisu-ask`, runs as that hook, publishes the
question as a versioned herdr-core document, and waits. yebisu writes the
answer over exactly the version it drew. Herdr is not modified, no key is ever
typed by the deck, and agent state on the board still comes only from reported
fields (docs/p6-board.md).

A dialog without a hook (folder trust, sign-in, a CLI without a hook) becomes a
notice card: it says which terminal waits and opens it. The deck never answers
it.

## Documents

All in the host's `default` herdr-core session. Names: `yebisu-ask` (index),
`yebisu-ask-NN` (slot, NN = 00..63), `yebisu-ask-NN-r` (recommendation).

Index: `{"v":1,"slots":{"07":"<id>"}}`. A hint only; the slot is the truth.

Slot, `state` one of:

| state | written by | content |
|---|---|---|
| `open` | helper | the whole question (below) |
| `answered` | yebisu, over the drawn version | `{v,id,state,answer:{choice,text?,answers?},shown_digest,from}`; the question is dropped |
| `received` | helper | it took the answer and gave it to the agent |
| `applied` | helper | the agent's own record shows the decision was used |
| `superseded` | helper | the agent's record shows it was decided elsewhere |
| null | helper | free |

Open question:

    {"v":1,"id":"<128-bit hex>","state":"open","digest":"<sha256 of question>",
     "created_ms":0,"host":"...","session":"default","terminal":"t7",
     "agent":"claude"|"codex","agent_version":"...","agent_session":"...","cwd":"...",
     "question":{"kind":"permission"|"question"|"plan","tool":"Bash",
       "title":"...","body":"...",
       "command":"...","files":[{"path":"...","diff":"unified diff"}],
       "asks":[{"question":"...","header":"...","multi":false,
                "options":[{"label":"...","description":"..."}]}],
       "context":"the agent's last message before asking",
       "truncated":false},
     "choices":[{"key":"allow","label":"Yes","style":"primary"|"default"|"danger",
                 "text":"none"|"optional"|"required"}],
     "terminal_only":["labels only the terminal offers"]}

- `digest` is over the canonical JSON (sorted keys, no spaces, UTF-8) of
  `question` and `choices`.
- `choices` come from the agent: the labels on its dialog where the helper can
  map them to a hook decision. A label it cannot map goes in `terminal_only`.
- A question over 512 KiB is cut with `truncated: true`; the card says so.
- Everything in a slot is untrusted text. yebisu draws it as plain text, shows
  control, bidirectional and zero-width characters visibly, and never runs it.

Recommendation: `{"v":1,"id":"<same id>","digest":"...","choice":"allow",
"answers":{...},"reason":"...","checked":["what was read or run"],"risk":"low"|"medium"|"high"}`.
Drawn only when id and digest match the card. It never answers by itself.

## Answer sequence

1. yebisu holds slot, version and digest of the card it drew.
2. The owner answers. yebisu writes `answered` over that version.
3. `conflict`: nothing was sent. yebisu reads again and shows what is there
   now, marked as changed. It never retries an answer against a new version.
4. The helper takes `answered` only for its own id and digest, prints the hook
   decision, and writes `received`, then `applied` or `superseded`.
5. The card leaves the deck at `applied`. No `received` within 5 s: "not
   delivered", with the terminal one tap away.
6. Lost connection during 2: the answer is unknown until the slot is read
   again; it is never sent again.

## Release

`release` as a choice gives the question back to the terminal without deciding
(needed for Codex, which shows no dialog while the hook waits). The helper also
releases by itself when its hold time ends.

## Preparing recommendations

Off until the owner names hosts and excluded repositories in
`~/.config/yebisu-ask/config.json`. When on, the helper starts a read-only agent
run per question. The question's text is passed as data; the run can read but
not write, execute or reach the network.
