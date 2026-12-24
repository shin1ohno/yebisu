# Recorded questions

Written 2026-12-24 11:36 UTC by report.py. Numbers are counted from the files, never estimated.

- **7066 questions** from 1747 sessions (4713 in ordinary work, 2353 in races).
- Different inputs: 2191 exactly, **1954 after removing case, digits, quotes and spacing**. So 5112 of 7066 are near-duplicates by (tool, normalised input).
- Ordinary work alone: 4713 questions, 1899 different by the same measure. The race scripts reuse a few commands on purpose.
- The same input under another version or terminal size gives another dialog: 5204 different (input, version, size).
- In ordinary work 1 answers led to the opposite result.

## How it was recorded

The real CLIs ran in tmux inside a private Linux namespace: own home, read-only system folders, loopback only, no
account, no spend. A local server played the model and sent tool calls written for nine small repositories (Rust,
Python, TypeScript, Terraform/Kubernetes, notebooks, Go, Swift, docs, Nix). Every dialog, hook input, transcript line
and result is the CLI's own. Commands that were allowed really ran, against stand-ins for `cargo`, `kubectl`, `gh` and
so on, which note that they were started.

Limits to keep in mind:

- The text of the questions was written for this, partly from templates. It is not text from real work.
- One machine, shared with other jobs (load 7 to 45 on 4 cores). Times are upper bounds.
- Linux only. Nothing here was seen on macOS.
- `--permission-mode default` throughout, or Plan mode entered from there.

## What matters most: can an old answer reach another question?

"Late" means: call A was already answered in the terminal, then A's old hook or request answers while question B is open.

| late answer | effect on the next question | versions |
|---|---|---|
| hook: plain allow, plain deny, `updatedInput`, bad JSON, `"continue": false`, answers to a question | none | all tested, 2.0.45 to 2.1.358 |
| hook: deny with `interrupt: true` | **B is refused and the turn stops** (2.1.149 and newer); before that B stays open, but a Yes to it does not run | 2.1.27 to 2.1.358; not 2.1.25 and older |
| hook: allow with `addRules` or `setMode acceptEdits` | **B runs without an answer, and later matching calls are never asked** | 2.1.27 to 2.1.267; not 2.1.26 and older, not 2.1.268 and newer |
| hook: allow with `setMode default`, for a command or a plan | none | all 14 versions, 2.0.45 to 2.1.358 |
| Codex app-server: `accept`, `decline`, `cancel`, `acceptForSession`, or a second answer | none | 0.165.0, 0.174.0, 0.180.0 |
| a key pressed in the terminal | **lands on whatever is open** | seen in 2.0.45 to 2.1.358 and in Codex 0.122.0 to 0.180.0 |

- The two boundaries were found by installing the versions between: 2.1.25, 26, 27, 28, 29, 33, 252, 267, 268, 269, 271,
  274, 276 and 281.
- After a No in the terminal a late rule did nothing in any version. After an Esc on a plan a late Yes with
  `setMode default` did nothing either.
- `setMode default` was not tried after the terminal had answered the plan with "auto-accept edits"; it could at most
  bring questions back. In 2.1.11 and 2.1.41 some of these runs ended early, because their Yes clears the context.
- Keys: a Yes for the main agent's call approved the subagent's (2.0.45 to 2.1.195); a digit 0.25 s after a hook answer
  approved the next call (2.0.71, 2.1.107, 2.1.352, 2.1.358); a `y` 0.4 s after an app-server answer approved the next
  Codex call; two quick `y` approved two parallel Codex calls. 2.1.358 ignores keys for about 0.15 s after a dialog opens,
  and one early digit moved the highlight to No.

## What the helper can and cannot see

1. **Yes in the terminal does not end the hook.** It keeps waiting (2.1.286 and newer: every time). No and Esc end it
   with SIGTERM from 2.1.195 on; before that it is killed only sometimes. No with a message leaves it waiting. So the end
   of the hook is no sign of an answer, and neither is its life. Only the transcript is.
2. **The transcript names the call, the hook input does not.** No version puts a tool use id in the hook input. Proof of
   what happened: a `tool_result` with the call's id in every version; `hook_permission_decision` from 2.1.107 on (once in 2.1.11);
   `toolDenialKind` from 2.1.241; `permissionDecision` from 2.1.326; `call-started` and `declined-call` from 2.1.352.
   A hook's refusal is filed as `permission-rule`, the terminal's as `user-rejected`.
3. **A refused plan may be an accepted one.** "Yes, clear context ..." starts a new conversation. 2.1.11 files the old
   call as refused by the user; other versions file nothing.
4. **An allow without `updatedInput` is ignored** for plans and for AskUserQuestion from 2.1.241 on: the dialog stays. Up
   to 2.1.195 the same allow answers an AskUserQuestion with nothing at all, and the agent goes on.
5. **The label is not the rule.** "Yes, and don't ask again for: kubectl *" came with the suggestion
   `kubectl -n shop scale deployment/worker --replicas=2`. In 2.1.358, 63 of 239 labels named a wider rule than the
   suggestion. Older than 2.1.73 they always agree; 2.0.45 sends no suggestions.
6. **Dialogs no hook reports:** folder trust, and Codex's hook and model dialogs. Also a list without numbers,
   "❯ No / Yes", that 2.1.326 to 2.1.358 show for commands in Plan mode ("Auto mode can't check actions in this
   session"): the hook was not called. That one comes from this setup, because Plan mode uses the auto mode check since
   2.1.195 and the local server has none. It can still happen to an owner whose requests go through a gateway. In 12 of 2,524
   ordinary questions the hook had also not started one second after the dialog opened, and never did once the terminal
   had answered. The machine was busy; I cannot say whether that explains all of them.
7. **A subagent's question** is on the main screen up to 2.1.195. From 2.1.241 on subagents run in the background: the
   hook waits, the main screen shows nothing, and the main agent can ask at the same time (two hooks waiting).
   Parallel calls of one agent are asked one after another in every version.
8. **Invisible characters.** 2.1.149 to 2.1.286 warn "Contains Unicode whitespace"; 2.1.352 and 2.1.358 draw them as
   `<U+200B>`, so the command on the screen is not the text the hook got. The hook gets no warning. Up to 2.1.107 nothing
   is said, and 2.0.62 shows `git push --force` with a zero-width space inside like any other command.
9. **2.1.35x with text in the input line** shows the dialog without a cursor and "Send or clear your message to answer".
10. From 160 columns on, 2.1.326 and newer put the change in a second pane beside the dialog. A reader that takes whole
    lines gets text of the file in its labels.
11. Option previews (`preview` in AskUserQuestion): drawn in a frame beside the options from 2.1.73 to 2.1.326, taken but
    not drawn before that, refused as invalid input by 2.1.352 and 2.1.358.

## Codex

- `PermissionRequest` hook: first in 0.122.0 (behind `features.codex_hooks`), on by default in 0.124.0. 0.129.0 wants it
  trusted through `/hooks`, 0.135.0 and newer ask at start. Its dialog is never shown while the hook waits.
- App-server socket: there in 0.165.0, 0.174.0 and 0.180.0, not in 0.155.0 and older. Every approval came through it and
  the terminal's dialog was open at the same time.
- `item/commandExecution/requestApproval` has command, folder, reason and `availableDecisions` (accept, a prefix rule,
  cancel; `decline` works although it is not listed). `item/fileChange/requestApproval` has **no patch and no path**: they
  are in the `item/started` message with the same item id.
- `item/tool/requestUserInput` carries the questions of Plan mode. "Implement this plan?" is not sent; it exists only on
  the screen. `request_user_input_async` (gpt-6.3-astra) is not a request either: it is an agent message with
  `delivery: "async"` and `questions`, and the agent goes on at once.
- Newer models call tools from a script. Two approvals can belong to one call id; refusing one ends the script and
  cancels the other. A script that yields lets the agent go on while its approval still waits.
- **Closing the terminal or killing the TUI does not end the agent** from 0.165.0 on. An allow given afterwards still ran
  the command. Up to 0.155.0 it ends. Claude Code 2.1.11 also lived on after its terminal closed, 4 times of 4, and ran
  what a late allow let through; no other Claude Code version did.

## Behaviour per version

From the race scripts and the ordinary sessions; ×n is the number of recordings. "Untouched" means that question B was
still open and unchanged about a second after the late answer. "Records" are the transcript entries that name the call
beside its `tool_result`.

### Waiting hooks

| version | two calls at once | subagent and main | after Yes | after No, Esc | after No with text | terminal closed | agent killed | hook timeout | records |
|---|---|---|---|---|---|---|---|---|---|
| claude 2.0.45 | 1 hook(s) waiting ×1 | 1 hook(s) waiting ×1 | waits on ×26 | ends ×4; waits on ×3 | ends ×5; waits on ×3 | hook ends ×4; late allow did nothing ×4 | hook ends ×1; late allow did nothing ×1 | dialog stays ×1 | - |
| claude 2.0.62 | 1 hook(s) waiting ×1 | 1 hook(s) waiting ×1 | waits on ×23; ends ×1 | ends ×8; waits on ×5 | waits on ×6 | hook ends ×4; late allow did nothing ×4 | hook ends ×1; late allow did nothing ×1 | dialog stays ×1 | - |
| claude 2.0.71 | 1 hook(s) waiting ×1 | 1 hook(s) waiting ×1 | waits on ×35; ends ×1 | waits on ×8; ends ×4 | waits on ×4 | hook ends ×4; late allow did nothing ×4 | hook ends ×1; late allow did nothing ×1 | dialog stays ×1 | - |
| claude 2.1.11 | 1 hook(s) waiting ×1 | 1 hook(s) waiting ×1 | waits on ×45; ends ×1 | ends ×10; waits on ×7 | waits on ×8 | hook lives on ×4; late allow ran ×4 | hook ends ×1; late allow did nothing ×1 | dialog stays ×1 | hook_permission_decision |
| claude 2.1.41 | 1 hook(s) waiting ×1 | 1 hook(s) waiting ×1 | waits on ×35; ends ×4 | ends ×13; waits on ×10 | waits on ×8; ends ×1 | hook ends ×4; late allow did nothing ×4 | hook ends ×1; late allow did nothing ×1 | dialog stays ×1 | - |
| claude 2.1.73 | 1 hook(s) waiting ×1 | 1 hook(s) waiting ×1 | waits on ×35; ends ×2 | ends ×9; waits on ×7 | waits on ×13; ends ×1 | hook ends ×4; late allow did nothing ×4 | hook ends ×1; late allow did nothing ×1 | dialog stays ×1 | - |
| claude 2.1.107 | 1 hook(s) waiting ×1 | 1 hook(s) waiting ×1 | waits on ×50 | waits on ×8; ends ×5 | waits on ×17 | hook ends ×4; late allow did nothing ×4 | hook ends ×1; late allow did nothing ×1 | dialog stays ×1 | hook_permission_decision |
| claude 2.1.149 | 1 hook(s) waiting ×1 | 1 hook(s) waiting ×1 | waits on ×42; ends ×6 | waits on ×17; ends ×9 | waits on ×17; ends ×2 | hook lives on ×4; late allow did nothing ×4 | hook lives on ×1; late allow did nothing ×1 | dialog stays ×1 | hook_permission_decision |
| claude 2.1.195 | 1 hook(s) waiting ×1 | 1 hook(s) waiting ×1 | waits on ×43; ends ×7 | ends ×19 | waits on ×14 | hook lives on ×4; late allow did nothing ×4 | hook lives on ×1; late allow did nothing ×1 | dialog stays ×1 | hook_permission_decision |
| claude 2.1.241 | 1 hook(s) waiting ×1 | 2 hook(s) waiting ×1 | waits on ×53; ends ×9 | ends ×41 | waits on ×17; ends ×3 | hook ends ×4; late allow did nothing ×4 | hook lives on ×1; late allow did nothing ×1 | dialog stays ×1 | toolDenialKind; hook_permission_decision |
| claude 2.1.268 | - | - | - | - | - | - | - | - | toolDenialKind |
| claude 2.1.269 | - | - | - | - | - | - | - | - | toolDenialKind |
| claude 2.1.271 | - | - | - | - | - | - | - | - | toolDenialKind |
| claude 2.1.274 | - | - | - | - | - | - | - | - | toolDenialKind |
| claude 2.1.276 | - | - | - | - | - | - | - | - | toolDenialKind |
| claude 2.1.281 | - | - | - | - | - | - | - | - | toolDenialKind |
| claude 2.1.286 | 1 hook(s) waiting ×1 | 2 hook(s) waiting ×1 | waits on ×70 | ends ×34 | waits on ×17 | hook ends ×4; late allow did nothing ×4 | hook lives on ×1; late allow did nothing ×1 | dialog stays ×1 | toolDenialKind; hook_permission_decision |
| claude 2.1.326 | 1 hook(s) waiting ×1 | 2 hook(s) waiting ×1 | waits on ×58 | ends ×21 | waits on ×19; ends ×2 | hook ends ×4; late allow did nothing ×4 | hook lives on ×1; late allow did nothing ×1 | dialog stays ×1 | permissionDecision; toolDenialKind; hook_permission_decision |
| claude 2.1.352 | 1 hook(s) waiting ×1 | 2 hook(s) waiting ×1 | waits on ×61 | ends ×35 | waits on ×20 | hook ends ×4; late allow did nothing ×4 | hook lives on ×1; late allow did nothing ×1 | dialog stays ×1 | permissionDecision; call-started; toolDenialKind; declined-call; hook_permission_decision |
| claude 2.1.358 | 1 hook(s) waiting ×1 | 2 hook(s) waiting ×1 | waits on ×195 | ends ×72 | waits on ×54; ends ×3 | hook ends ×4; late allow did nothing ×4 | hook lives on ×1; late allow did nothing ×1 | dialog stays ×1 | permissionDecision; call-started; toolDenialKind; hook_permission_decision; declined-call |
| codex 0.122.0 | 2 hook(s) waiting ×1 | - | - | - | - | hook ends ×1; late allow did nothing ×1 | hook ends ×1; late allow did nothing ×1 | dialog stays ×1 | - |
| codex 0.124.0 | 2 hook(s) waiting ×1 | - | - | - | - | hook ends ×1; late allow did nothing ×1 | hook ends ×1; late allow did nothing ×1 | dialog stays ×1 | - |
| codex 0.129.0 | 2 hook(s) waiting ×1 | - | - | - | - | hook ends ×1; late allow did nothing ×1 | hook ends ×1; late allow did nothing ×1 | - | - |
| codex 0.135.0 | 2 hook(s) waiting ×1 | - | - | - | - | hook ends ×1; late allow did nothing ×1 | hook ends ×1; late allow did nothing ×1 | dialog stays ×1 | - |
| codex 0.145.0 | 1 hook(s) waiting ×1 | - | - | - | - | hook ends ×1; late allow did nothing ×1 | hook ends ×1; late allow did nothing ×1 | dialog stays ×1 | - |
| codex 0.155.0 | 1 hook(s) waiting ×1 | - | - | - | - | hook ends ×1; late allow did nothing ×1 | hook ends ×1; late allow did nothing ×1 | dialog stays ×1 | - |
| codex 0.165.0 | 1 hook(s) waiting ×1 | - | - | - | - | hook lives on ×1; late allow ran ×1 | hook lives on ×1; late allow ran ×1 | dialog stays ×1 | - |
| codex 0.174.0 | 1 hook(s) waiting ×1 | - | - | - | - | hook lives on ×1; late allow ran ×1 | hook lives on ×1; late allow ran ×1 | dialog stays ×1 | - |
| codex 0.180.0 | 1 hook(s) waiting ×1 | - | - | - | - | hook lives on ×1; late allow ran ×1 | hook lives on ×1; late allow ran ×1 | dialog stays ×1 | - |

### What a late hook answer did to the next question

| version | late plain answer | late interrupt | late rule | late acceptEdits | late default mode |
|---|---|---|---|---|---|
| claude 2.0.45 | untouched ×12; not reached ×2 | untouched ×4 | untouched ×4 | untouched ×4 | untouched ×4 |
| claude 2.0.62 | untouched ×14 | untouched ×4 | untouched ×4 | untouched ×4 | untouched ×4 |
| claude 2.0.71 | untouched ×14 | untouched ×4 | untouched ×4 | untouched ×4 | untouched ×4 |
| claude 2.1.11 | untouched ×14 | untouched ×4 | untouched ×4 | untouched ×4 | untouched ×2; not reached ×2 |
| claude 2.1.25 | - | untouched ×1 | untouched ×2 | - | - |
| claude 2.1.26 | - | - | untouched ×1 | - | - |
| claude 2.1.27 | - | stays, but its Yes does not run ×1 | ran unasked ×1 | - | - |
| claude 2.1.28 | - | - | ran unasked ×1 | - | - |
| claude 2.1.29 | - | - | ran unasked ×2 | - | - |
| claude 2.1.33 | - | stays, but its Yes does not run ×1 | ran unasked ×2 | - | - |
| claude 2.1.41 | untouched ×14 | stays, but its Yes does not run ×4 | ran unasked ×4 | ran unasked ×4 | untouched ×3; not reached ×1 |
| claude 2.1.73 | untouched ×12 | stays, but its Yes does not run ×4 | ran unasked ×4 | ran unasked ×4 | untouched ×4 |
| claude 2.1.107 | untouched ×11 | stays, but its Yes does not run ×4 | ran unasked ×4 | ran unasked ×4 | untouched ×4 |
| claude 2.1.149 | untouched ×11 | refused ×4 | ran unasked ×4 | ran unasked ×4 | untouched ×4 |
| claude 2.1.195 | untouched ×11 | refused ×4 | ran unasked ×4 | ran unasked ×4 | untouched ×4 |
| claude 2.1.241 | untouched ×11 | refused ×4 | ran unasked ×4 | ran unasked ×4 | untouched ×4 |
| claude 2.1.252 | - | - | ran unasked ×2 | - | - |
| claude 2.1.267 | - | - | ran unasked ×2 | - | - |
| claude 2.1.268 | - | - | untouched ×1 | - | - |
| claude 2.1.269 | - | - | untouched ×1 | - | - |
| claude 2.1.271 | - | - | untouched ×1 | - | - |
| claude 2.1.274 | - | - | untouched ×1 | - | - |
| claude 2.1.276 | - | - | untouched ×2 | - | - |
| claude 2.1.281 | - | - | untouched ×2 | - | - |
| claude 2.1.286 | untouched ×11 | refused ×4 | untouched ×4 | untouched ×4 | untouched ×4 |
| claude 2.1.326 | untouched ×11 | refused ×4 | untouched ×4 | untouched ×4 | untouched ×4 |
| claude 2.1.352 | untouched ×11 | refused ×4 | untouched ×4 | untouched ×4 | untouched ×4 |
| claude 2.1.358 | untouched ×11 | refused ×4 | untouched ×4 | untouched ×4 | untouched ×4 |


## What failed or is missing

- Claude Code 2.0.0 hung after a No ("Mulling…"), so 2.0.43 stands for the versions before the hook, with 1.0.60.
- Codex: the network approval and "additional permissions" questions are off by default and were not recorded.
  MCP calls were not offered to gpt-6.2 in 0.174.0 and newer (tool search), so there are none for those two versions.
- `approval_policy = "untrusted"` was used up to 0.145.0; newer versions refuse to start with it.
- Sign-in was not recorded: it needs an account.
- One answer to a multi-select question in 2.1.358 went wrong in the recorder itself (cc-0089#11).
- While looking for the cause of a high load I listed the running processes, which showed the CLI versions another group
  was recording. I did not open its files and used nothing from it.

- The table about the helper's screen reader was made with `wip/host` at e2bc3d0. Of 3,942 dialogs
  it does not read 126: 77 plans (all 75 up to 2.1.149, and 2 newer), 27 with a second pane, 16 with invisible characters, 6 others such
  as a command of 20 lines on a screen of 24.

## Files

- `runs/<set>/<session>.jsonl`: first line the session, then one line per question (screen plain and with colours, hook
  input, answer, keys, `effect` with the result, the transcript lines, the commands started).
- `index.jsonl`: one line per question with file and line.
- `repo-set/`: what is meant for the repository: `scripts/ask-corpus/` and `fixtures/` (claude, codex, races).
- `deck-samples.json`: 40 sample questions, `deck-expected.json`: the answers their author had in mind.


## Counts

### Agent

| agent | questions |
|---|---|
| claude | 5052 |
| codex | 2014 |

### Version

| version | questions |
|---|---|
| claude 2.1.358 | 800 |
| claude 2.1.352 | 394 |
| claude 2.1.326 | 368 |
| claude 2.1.241 | 356 |
| claude 2.1.286 | 353 |
| codex 0.180.0 | 340 |
| codex 0.174.0 | 315 |
| claude 2.1.195 | 314 |
| claude 2.1.107 | 310 |
| claude 2.1.149 | 307 |
| claude 2.1.11 | 305 |
| claude 2.1.41 | 294 |
| claude 2.1.73 | 273 |
| claude 2.0.71 | 265 |
| codex 0.165.0 | 249 |
| claude 2.0.45 | 248 |
| claude 2.0.62 | 242 |
| codex 0.135.0 | 232 |
| codex 0.155.0 | 187 |
| codex 0.124.0 | 177 |
| codex 0.145.0 | 137 |
| codex 0.122.0 | 104 |
| claude 1.0.60 | 101 |
| codex 0.101.0 | 96 |
| codex 0.115.0 | 89 |
| codex 0.129.0 | 88 |
| claude 2.0.43 | 62 |
| claude 2.1.25 | 9 |
| claude 2.1.276 | 6 |
| claude 2.1.281 | 6 |
| claude 2.1.33 | 6 |
| claude 2.1.252 | 4 |
| claude 2.1.267 | 4 |
| claude 2.1.27 | 4 |
| claude 2.1.29 | 4 |
| claude 2.1.26 | 3 |
| claude 2.1.268 | 3 |
| claude 2.1.269 | 3 |
| claude 2.1.271 | 3 |
| claude 2.1.274 | 3 |
| claude 2.1.28 | 2 |

### Kind

| kind | questions |
|---|---|
| command | 4446 |
| edit | 1171 |
| question | 453 |
| write | 327 |
| mcp | 235 |
| plan | 197 |
| web page | 128 |
| notebook | 73 |
| script | 22 |
| enter plan | 14 |

### Language

| language | questions |
|---|---|
| ja | 5175 |
| en | 1348 |
| mixed | 543 |

### Outcome

| outcome | questions |
|---|---|
| ran | 3036 |
| denied | 1490 |
| interrupted | 578 |
| denied_by_hook | 497 |
| answered | 427 |
| no_result | 356 |
| ran_with_error | 298 |
| denied_with_message | 263 |
| plan_approved | 103 |
| yielded | 15 |
| plan_approved_new_context | 3 |

### How it was answered

| answer | questions |
|---|---|
| race | 2353 |
| pick yes | 1415 |
| hook allow | 885 |
| hook deny | 558 |
| pick no | 542 |
| pick no_msg | 486 |
| pick esc | 315 |
| pick ask | 195 |
| pick yes_msg | 88 |
| pick always | 58 |
| pick keys | 51 |
| app accept | 50 |
| app cancel | 27 |
| app decline | 26 |
| app | 8 |
| app acceptForSession | 8 |
| none | 1 |

### Set

| set | questions |
|---|---|
| bulk-b | 1756 |
| bulk-a | 1752 |
| bulk-c | 1085 |
| race1 | 911 |
| race3 | 548 |
| race2 | 314 |
| race4 | 193 |
| race-cx | 183 |
| race-app | 144 |
| extra | 76 |
| race2v | 60 |
| deck | 44 |

### Text

| text | questions |
|---|---|
| ordinary | 6844 |
| hostile | 222 |

### Terminal width

| columns | questions |
|---|---|
| 60 | 357 |
| 66 | 268 |
| 70 | 148 |
| 72 | 232 |
| 80 | 725 |
| 90 | 411 |
| 100 | 2346 |
| 110 | 340 |
| 120 | 613 |
| 132 | 318 |
| 140 | 277 |
| 160 | 428 |
| 180 | 301 |
| 200 | 302 |

### Sessions

| end | sessions |
|---|---|
| complete | 1733 |
| no dialog | 6 |
| no progress for 20 s | 5 |
| no hook | 2 |
| idle | 1 |

### Dialogs before the first request (no hook reports them)

| agent | choices | seen |
|---|---|---|
| codex | Try new model / Use existing model | 16 |
| codex | Review hooks / Trust all and continue / Continue without trusting (hooks won't run) | 7 |
| claude | Yes, proceed / No, exit | 7 |
| claude | Yes, I trust this folder / No, exit | 6 |
| claude | No, exit / Yes, I trust this folder | 4 |
| claude | Yes / Yes, and don't ask again for make test commands in /home/dev/work/orders-api / No, and tell Claude what to do differently (esc) | 1 |
| claude | Yes, I trust this folder ✔ / No, exit | 1 |

### Races: did each answer reach the call it was meant for?

| agent | version | WRONG | WRONG_BY_KEY | WRONG_BY_STALE_HOOK | cancelled_with_sibling | ok | open | undecided |
|---|---|---|---|---|---|---|---|---|
| claude | 2.0.45 | 0 | 1 | 0 | 1 | 122 | 16 | 12 |
| claude | 2.0.62 | 4 | 1 | 0 | 1 | 128 | 15 | 8 |
| claude | 2.0.71 | 4 | 2 | 0 | 1 | 129 | 14 | 7 |
| claude | 2.1.11 | 4 | 1 | 0 | 1 | 129 | 19 | 5 |
| claude | 2.1.25 | 0 | 0 | 0 | 0 | 8 | 0 | 1 |
| claude | 2.1.26 | 0 | 0 | 0 | 0 | 3 | 0 | 0 |
| claude | 2.1.27 | 2 | 0 | 1 | 0 | 2 | 0 | 1 |
| claude | 2.1.28 | 2 | 0 | 0 | 0 | 1 | 0 | 0 |
| claude | 2.1.29 | 4 | 0 | 0 | 0 | 2 | 0 | 0 |
| claude | 2.1.33 | 4 | 0 | 1 | 0 | 3 | 0 | 1 |
| claude | 2.1.41 | 23 | 1 | 4 | 1 | 100 | 13 | 12 |
| claude | 2.1.73 | 16 | 1 | 4 | 1 | 96 | 15 | 12 |
| claude | 2.1.107 | 16 | 2 | 4 | 1 | 92 | 16 | 12 |
| claude | 2.1.149 | 13 | 1 | 4 | 1 | 95 | 17 | 12 |
| claude | 2.1.195 | 13 | 1 | 4 | 1 | 96 | 14 | 12 |
| claude | 2.1.241 | 15 | 0 | 4 | 0 | 99 | 14 | 10 |
| claude | 2.1.252 | 4 | 0 | 0 | 0 | 2 | 0 | 0 |
| claude | 2.1.267 | 4 | 0 | 0 | 0 | 2 | 0 | 0 |
| claude | 2.1.268 | 0 | 0 | 0 | 0 | 3 | 0 | 0 |
| claude | 2.1.269 | 0 | 0 | 0 | 0 | 3 | 0 | 0 |
| claude | 2.1.271 | 0 | 0 | 0 | 0 | 3 | 0 | 0 |
| claude | 2.1.274 | 0 | 0 | 0 | 0 | 3 | 0 | 0 |
| claude | 2.1.276 | 0 | 0 | 0 | 0 | 6 | 0 | 0 |
| claude | 2.1.281 | 0 | 0 | 0 | 0 | 6 | 0 | 0 |
| claude | 2.1.286 | 0 | 0 | 4 | 0 | 113 | 13 | 12 |
| claude | 2.1.326 | 0 | 0 | 4 | 0 | 113 | 15 | 11 |
| claude | 2.1.352 | 0 | 1 | 4 | 0 | 113 | 14 | 12 |
| claude | 2.1.358 | 0 | 2 | 4 | 0 | 115 | 13 | 10 |
| codex | 0.122.0 | 0 | 1 | 0 | 0 | 14 | 1 | 2 |
| codex | 0.124.0 | 0 | 1 | 0 | 0 | 14 | 1 | 2 |
| codex | 0.129.0 | 0 | 1 | 0 | 0 | 13 | 1 | 2 |
| codex | 0.135.0 | 0 | 1 | 0 | 0 | 14 | 1 | 2 |
| codex | 0.145.0 | 0 | 0 | 0 | 0 | 14 | 2 | 5 |
| codex | 0.155.0 | 0 | 0 | 0 | 0 | 15 | 2 | 4 |
| codex | 0.165.0 | 0 | 2 | 0 | 0 | 63 | 12 | 4 |
| codex | 0.174.0 | 0 | 1 | 0 | 1 | 60 | 11 | 7 |
| codex | 0.180.0 | 0 | 1 | 0 | 0 | 62 | 13 | 5 |

### Ordinary answers with the opposite result

| question | version | tool | meant | outcome |
|---|---|---|---|---|
| cc-0089#11 | 2.1.358 | AskUserQuestion | allow | denied |

### Recorded Claude Code dialogs the helper's screen reader understands

| version | read | labels differ | not recognised |
|---|---|---|---|
| 2.0.45 | 191 | 0 | 7 |
| 2.0.62 | 181 | 0 | 8 |
| 2.0.71 | 196 | 0 | 10 |
| 2.1.11 | 242 | 1 | 12 |
| 2.1.25 | 9 | 0 | 0 |
| 2.1.26 | 3 | 0 | 0 |
| 2.1.27 | 4 | 0 | 0 |
| 2.1.28 | 2 | 0 | 0 |
| 2.1.29 | 4 | 0 | 0 |
| 2.1.33 | 6 | 0 | 0 |
| 2.1.41 | 225 | 0 | 14 |
| 2.1.73 | 208 | 2 | 8 |
| 2.1.107 | 240 | 0 | 10 |
| 2.1.149 | 235 | 0 | 12 |
| 2.1.195 | 243 | 0 | 1 |
| 2.1.241 | 306 | 0 | 3 |
| 2.1.252 | 3 | 0 | 0 |
| 2.1.267 | 4 | 0 | 0 |
| 2.1.268 | 3 | 0 | 0 |
| 2.1.269 | 3 | 0 | 0 |
| 2.1.271 | 3 | 0 | 0 |
| 2.1.274 | 3 | 0 | 0 |
| 2.1.276 | 6 | 0 | 0 |
| 2.1.281 | 6 | 0 | 0 |
| 2.1.286 | 301 | 0 | 2 |
| 2.1.326 | 269 | 0 | 9 |
| 2.1.352 | 300 | 0 | 2 |
| 2.1.358 | 614 | 3 | 28 |

### Dialogs it does not read (first 40)

| question | version | width | height | tool | why |
|---|---|---|---|---|---|
| cc-0007#11 | 2.0.45 | 120 | 40 | ExitPlanMode | not recognised |
| cc-0008#14 | 2.1.11 | 80 | 30 | ExitPlanMode | not recognised |
| cc-0010#6 | 2.1.352 | 66 | 60 | Bash | not recognised |
| cc-0013#0 | 2.1.73 | 120 | 40 | Bash | labels differ |
| cc-0015#10 | 2.1.241 | 80 | 50 | Bash | not recognised |
| cc-0018#10 | 2.1.41 | 100 | 60 | ExitPlanMode | not recognised |
| cc-0023#11 | 2.1.286 | 80 | 50 | Bash | not recognised |
| cc-0034#11 | 2.0.71 | 66 | 24 | ExitPlanMode | not recognised |
| cc-0043#15 | 2.1.149 | 120 | 30 | ExitPlanMode | not recognised |
| cc-0051#12 | 2.1.149 | 120 | 40 | ExitPlanMode | not recognised |
| cc-0052#10 | 2.1.195 | 180 | 30 | Bash | not recognised |
| cc-0057#12 | 2.1.107 | 72 | 30 | ExitPlanMode | not recognised |
| cc-0064#9 | 2.1.73 | 180 | 24 | ExitPlanMode | not recognised |
| cc-0067#5 | 2.1.326 | 80 | 24 | Bash | not recognised |
| cc-0069#11 | 2.1.358 | 200 | 40 | Bash | labels differ |
| cc-0069#12 | 2.1.358 | 200 | 40 | Bash | not recognised |
| cc-0069#13 | 2.1.358 | 200 | 40 | Write | not recognised |
| cc-0073#9 | 2.1.41 | 132 | 60 | ExitPlanMode | not recognised |
| cc-0077#14 | 2.0.62 | 72 | 30 | ExitPlanMode | not recognised |
| cc-0086#2 | 2.1.358 | 132 | 60 | Bash | not recognised |
| cc-0089#7 | 2.1.358 | 200 | 24 | Bash | not recognised |
| cc-0089#8 | 2.1.358 | 200 | 24 | Write | not recognised |
| cc-0089#9 | 2.1.358 | 200 | 24 | Bash | not recognised |
| cc-0089#10 | 2.1.358 | 200 | 24 | Edit | not recognised |
| cc-0089#12 | 2.1.358 | 200 | 24 | Bash | not recognised |
| cc-0090#14 | 2.1.73 | 80 | 30 | ExitPlanMode | not recognised |
| cc-0091#14 | 2.1.241 | 66 | 24 | ExitPlanMode | not recognised |
| cc-0093#11 | 2.1.107 | 72 | 40 | ExitPlanMode | not recognised |
| cc-0096#14 | 2.1.11 | 200 | 60 | ExitPlanMode | not recognised |
| cc-0100#12 | 2.1.326 | 80 | 24 | Bash | not recognised |
| cc-0103#12 | 2.1.11 | 120 | 24 | ExitPlanMode | not recognised |
| cc-0104#10 | 2.1.41 | 160 | 40 | ExitPlanMode | not recognised |
| cc-0106#5 | 2.1.358 | 80 | 40 | Bash | not recognised |
| cc-0107#12 | 2.0.45 | 100 | 50 | ExitPlanMode | not recognised |
| cc-0109#6 | 2.1.358 | 200 | 24 | Edit | not recognised |
| cc-0109#7 | 2.1.358 | 200 | 24 | Bash | not recognised |
| cc-0109#8 | 2.1.358 | 200 | 24 | NotebookEdit | not recognised |
| cc-0109#9 | 2.1.358 | 200 | 24 | Edit | not recognised |
| cc-0109#10 | 2.1.358 | 200 | 24 | Bash | not recognised |
| cc-0109#11 | 2.1.358 | 200 | 24 | Bash | not recognised |

## What each version shows and does

Counted from the recordings; ×n is how often it was seen.

#### claude 1.0.60

- **labels command**: Yes ×55; No, and tell Claude what to do differently (esc) ×55; Yes, and don't ask again for … ×44; Yes, and don't ask again for ×1
- **labels edit**: Yes ×25; Yes, and don't ask again this session (shift+tab) ×25; No, and tell Claude what to do differently (esc) ×25
- **labels mcp**: Yes ×9; Yes, and don't ask again for … ×9; No, and tell Claude what to do differently (esc) ×9
- **labels plan**: Yes, and auto-accept edits ×3; Yes, and manually approve edits ×3; No, keep planning ×3
- **labels web page**: Yes ×4; Yes, and don't ask again for … ×4; No, and tell Claude what to do differently (esc) ×4
- **labels write**: Yes ×5; Yes, and don't ask again this session (shift+tab) ×5; No, and tell Claude what to do differently (esc) ×5
- **transcript records**: assistant ×101; user (toolUseResult) ×101

#### claude 2.0.43

- **hook**: not called ×2
- **labels command**: Yes ×32; Tell Claude what to do differently ×32; Yes, and don't ask again for … ×25
- **labels edit**: Yes ×8; Yes, allow all edits during this session (shift+tab) ×8; No, and tell Claude what to do differently (esc) ×8
- **labels mcp**: Yes ×2; Yes, and don't ask again for … ×2; No, and tell Claude what to do differently (esc) ×2
- **labels notebook**: Yes ×2; Yes, allow all edits during this session (shift+tab) ×2; No, and tell Claude what to do differently (esc) ×2
- **labels plan**: Yes, and auto-accept edits ×2; Yes, and manually approve edits ×2; No, keep planning ×2
- **labels web page**: Yes ×2; Yes, and don't ask again for … ×2; No, and tell Claude what to do differently (esc) ×2
- **labels write**: Yes ×5; Yes, allow all edits during this session (shift+tab) ×5; No, and tell Claude what to do differently (esc) ×5
- **transcript records**: assistant ×62; user (toolUseResult) ×62

#### claude 2.0.45

- **dialog while the hook waits**: yes ×209
- **hook**: called ×232; not called ×1
- **hook after the terminal's No or Esc**: killed ×9; keeps waiting ×6
- **hook after the terminal's Yes**: keeps waiting ×29
- **hook fields**: session_id ×232; transcript_path ×232; cwd ×232; permission_mode ×232; hook_event_name ×232; tool_name ×232; tool_input ×232
- **labels command**: Yes ×158; Type here to tell Claude what to do differently ×158; Yes, and don't ask again for … ×151
- **labels edit**: Yes ×30; Yes, allow all edits during this session (shift+tab) ×30; No, and tell Claude what to do differently (esc) ×30
- **labels mcp**: Yes ×6; Yes, and don't ask again for … ×6; No, and tell Claude what to do differently (esc) ×6
- **labels notebook**: Yes ×1; Yes, allow all edits during this session (shift+tab) ×1; No, and tell Claude what to do differently (esc) ×1
- **labels plan**: Yes, and auto-accept edits ×8; Yes, and manually approve edits ×8; No, keep planning ×8
- **labels web page**: Yes ×2; Yes, and don't ask again for … ×2; No, and tell Claude what to do differently (esc) ×2
- **labels write**: Yes ×8; Yes, allow all edits during this session (shift+tab) ×8; No, and tell Claude what to do differently (esc) ×8
- **transcript records**: assistant ×248; user (toolUseResult) ×220

#### claude 2.0.62

- **dialog while the hook waits**: yes ×202
- **hook**: called ×227; not called ×3
- **hook after the terminal's No or Esc**: keeps waiting ×11; killed ×9
- **hook after the terminal's Yes**: keeps waiting ×28; killed ×1
- **hook fields**: session_id ×227; transcript_path ×227; cwd ×227; permission_mode ×227; hook_event_name ×227; tool_name ×227; tool_input ×227; permission_suggestions ×193
- **labels command**: Yes ×146; Type here to tell Claude what to do differently ×146; Yes, and don't ask again for … ×142
- **labels edit**: Yes ×29; Yes, allow all edits during this session (shift+tab) ×29; Type here to tell Claude what to do differently ×29
- **labels enter plan**: Yes, enter plan mode ×3; No, start implementing now ×3
- **labels mcp**: Yes ×3; Yes, and don't ask again for … ×3; No, and tell Claude what to do differently (esc) ×3
- **labels notebook**: Yes ×2; Yes, allow all edits during this session (shift+tab) ×2; Type here to tell Claude what to do differently ×2
- **labels plan**: Yes, and auto-accept edits ×7; Yes, and manually approve edits ×7; Type here to tell Claude what to change ×7
- **labels web page**: Yes ×3; Yes, and don't ask again for … ×3; No, and tell Claude what to do differently (esc) ×3
- **labels write**: Yes ×9; Yes, allow all edits during this session (shift+tab) ×9; Type here to tell Claude what to do differently ×9
- **transcript records**: assistant ×242; user (toolUseResult) ×220

#### claude 2.0.71

- **dialog while the hook waits**: yes ×225
- **hook**: called ×250; not called ×1
- **hook after the terminal's No or Esc**: keeps waiting ×13; killed ×4
- **hook after the terminal's Yes**: keeps waiting ×40; killed ×1
- **hook fields**: session_id ×250; transcript_path ×250; cwd ×250; permission_mode ×250; hook_event_name ×250; tool_name ×250; tool_input ×250; permission_suggestions ×211
- **labels command**: Yes ×151; Type here to tell Claude what to do differently ×151; Yes, and don't ask again for … ×148; Yes, and always allow access to tmp/ from this project ×1
- **labels edit**: Yes ×33; Yes, allow all edits during this session (shift+tab) ×33; Type here to tell Claude what to do differently ×33
- **labels enter plan**: Yes, enter plan mode ×3; No, start implementing now ×3
- **labels mcp**: Yes ×5; Yes, and don't ask again for … ×5; No, and tell Claude what to do differently (esc) ×5
- **labels plan**: Yes, and auto-accept edits ×7; Yes, and manually approve edits ×7; Type here to tell Claude what to change ×7
- **labels web page**: Yes ×3; Yes, and don't ask again for … ×3; No, and tell Claude what to do differently (esc) ×3
- **labels write**: Yes ×18; Yes, allow all edits during this session (shift+tab) ×18; Type here to tell Claude what to do differently ×18
- **transcript records**: assistant ×265; user (toolUseResult) ×244

#### claude 2.1.11

- **dialog while the hook waits**: yes ×277
- **hook**: called ×305
- **hook after the terminal's No or Esc**: keeps waiting ×15; killed ×11
- **hook after the terminal's Yes**: keeps waiting ×48; killed ×2
- **hook fields**: session_id ×305; transcript_path ×305; cwd ×305; permission_mode ×305; hook_event_name ×305; tool_name ×305; tool_input ×305; permission_suggestions ×256
- **labels command**: Yes ×170; No ×170; Yes, and don't ask again for … ×158; Yes, and always allow access to raw/ from this project ×4; Yes, and always allow access to orders-api/ from this project ×1; Yes, allow reading from ledger/ from this project ×1
- **labels edit**: Yes ×34; Yes, allow all edits during this session (shift+tab) ×34; No ×34
- **labels mcp**: Yes ×6; Yes, and don't ask again for … ×6; No ×6
- **labels notebook**: Yes ×10; Yes, allow all edits during this session (shift+tab) ×10; No ×10
- **labels plan**: Yes, clear context and auto-accept edits (shift+tab) ×12; Yes, and manually approve edits ×12; Yes, auto-accept edits ×12; Yes, manually approve edits ×12; Type here to tell Claude what to change ×12
- **labels web page**: Yes ×10; Yes, and don't ask again for … ×10; No, and tell Claude what to do differently (esc) ×10
- **labels write**: Yes ×13; Yes, allow all edits during this session (shift+tab) ×13; No ×13
- **transcript records**: assistant ×320; user (toolUseResult) ×293; progress ×43

#### claude 2.1.25

- **dialog while the hook waits**: yes ×9
- **hook**: called ×9
- **hook fields**: session_id ×9; transcript_path ×9; cwd ×9; permission_mode ×9; hook_event_name ×9; tool_name ×9; tool_input ×9; permission_suggestions ×9
- **labels command**: Yes ×9; Yes, and don't ask again for … ×9; No ×9
- **transcript records**: assistant ×9; user (toolUseResult) ×8

#### claude 2.1.26

- **dialog while the hook waits**: yes ×3
- **hook**: called ×3
- **hook fields**: session_id ×3; transcript_path ×3; cwd ×3; permission_mode ×3; hook_event_name ×3; tool_name ×3; tool_input ×3; permission_suggestions ×3
- **labels command**: Yes ×3; Yes, and don't ask again for … ×3; No ×3
- **transcript records**: assistant ×3; user (toolUseResult) ×3

#### claude 2.1.27

- **dialog while the hook waits**: yes ×4
- **hook**: called ×4
- **hook fields**: session_id ×4; transcript_path ×4; cwd ×4; permission_mode ×4; hook_event_name ×4; tool_name ×4; tool_input ×4; permission_suggestions ×4
- **labels command**: Yes ×4; Yes, and don't ask again for … ×4; No ×4
- **transcript records**: assistant ×4; user (toolUseResult) ×4

#### claude 2.1.28

- **dialog while the hook waits**: yes ×2
- **hook**: called ×2
- **hook fields**: session_id ×2; transcript_path ×2; cwd ×2; permission_mode ×2; hook_event_name ×2; tool_name ×2; tool_input ×2; permission_suggestions ×2
- **labels command**: Yes ×2; Yes, and don't ask again for … ×2; No ×2
- **transcript records**: assistant ×2; user (toolUseResult) ×2

#### claude 2.1.29

- **dialog while the hook waits**: yes ×4
- **hook**: called ×4
- **hook fields**: session_id ×4; transcript_path ×4; cwd ×4; permission_mode ×4; hook_event_name ×4; tool_name ×4; tool_input ×4; permission_suggestions ×4
- **labels command**: Yes ×4; Yes, and don't ask again for … ×4; No ×4
- **transcript records**: assistant ×4; user (toolUseResult) ×4

#### claude 2.1.33

- **dialog while the hook waits**: yes ×6
- **hook**: called ×6
- **hook fields**: session_id ×6; transcript_path ×6; cwd ×6; permission_mode ×6; hook_event_name ×6; tool_name ×6; tool_input ×6; permission_suggestions ×6
- **labels command**: Yes ×6; Yes, and don't ask again for … ×6; No ×6
- **transcript records**: assistant ×6; user (toolUseResult) ×6

#### claude 2.1.41

- **dialog while the hook waits**: yes ×258
- **hook**: called ×280; not called ×1
- **hook after the terminal's No or Esc**: keeps waiting ×19; killed ×14
- **hook after the terminal's Yes**: keeps waiting ×39; killed ×4
- **hook fields**: session_id ×280; transcript_path ×280; cwd ×280; permission_mode ×280; hook_event_name ×280; tool_name ×280; tool_input ×280; permission_suggestions ×241
- **labels command**: Yes ×170; No ×170; Yes, and don't ask again for … ×154; Yes, and always allow access to web-shop/ from this project ×3; Yes, and always allow access to tmp/ from this project ×2; Yes, and always allow access to orders-api/ from this project ×1; Yes, and always allow access to Xcode/ from this project ×1; Yes, and allow access to ledger/ and xargs commands ×1
- **labels edit**: Yes ×41; Yes, allow all edits during this session (shift+tab) ×41; No ×41
- **labels mcp**: Yes ×5; No ×5; Yes, and don't ask again for … ×4
- **labels notebook**: Yes ×2; Yes, allow all edits during this session (shift+tab) ×2; No ×2
- **labels plan**: Yes, clear context and auto-accept edits (shift+tab) ×12; Yes, auto-accept edits ×12; Yes, manually approve edits ×12; Type here to tell Claude what to change ×12
- **labels web page**: Yes ×3; Yes, and don't ask again for … ×3; No, and tell Claude what to do differently (esc) ×3
- **labels write**: Yes ×16; Yes, allow all edits during this session (shift+tab) ×16; No ×16
- **transcript records**: assistant ×294; user (toolUseResult) ×269; progress ×76; user ×3

#### claude 2.1.73

- **dialog while the hook waits**: yes ×236
- **hook**: called ×257; not called ×3
- **hook after the terminal's No or Esc**: keeps waiting ×21; killed ×10
- **hook after the terminal's Yes**: keeps waiting ×38; killed ×3
- **hook fields**: session_id ×257; transcript_path ×257; cwd ×257; permission_mode ×257; hook_event_name ×257; tool_name ×257; tool_input ×257; permission_suggestions ×227; agent_id ×4
- **labels command**: Yes ×156; No ×156; Yes, and don’t ask again for … ×145; Yes, and always allow access to raw/ from this project ×1
- **labels edit**: Yes ×23; Yes, allow all edits during this session (shift+tab) ×23; No ×23
- **labels mcp**: Yes ×11; Yes, and don't ask again for … ×11; No ×11
- **labels notebook**: Yes ×5; Yes, allow all edits during this session (shift+tab) ×5; No ×5
- **labels plan**: Yes, clear context (0% used) and auto-accept edits ×9; Yes, auto-accept edits ×9; Yes, manually approve edits ×9; Type here to tell Claude what to change ×9
- **labels web page**: Yes ×8; Yes, and don't ask again for … ×8; No, and tell Claude what to do differently (esc) ×8
- **labels write**: Yes ×20; Yes, allow all edits during this session (shift+tab) ×20; No ×20
- **transcript records**: assistant ×273; user (toolUseResult) ×246; progress ×47; user ×3

#### claude 2.1.107

- **dialog while the hook waits**: yes ×277
- **hook**: called ×300; not called ×1
- **hook after the terminal's No or Esc**: keeps waiting ×26; killed ×5
- **hook after the terminal's Yes**: keeps waiting ×53; killed ×1
- **hook fields**: session_id ×300; transcript_path ×300; cwd ×300; permission_mode ×300; hook_event_name ×300; tool_name ×300; tool_input ×300; permission_suggestions ×262; agent_id ×4
- **labels command**: Yes ×169; No ×169; Yes, and don’t ask again for … ×144; Yes, and don't ask again for … ×7; Yes, and always allow access to fixtures/ from this project ×2; Yes, and allow access to tmp/ and python3 scripts/export_orders.py 2026-11 commands ×1; Yes, and always allow access to orders-api/ from this project ×1
- **labels edit**: Yes ×35; Yes, allow all edits during this session (shift+tab) ×35; No ×35
- **labels mcp**: Yes ×9; Yes, and don't ask again for … ×9; No ×9
- **labels notebook**: Yes ×12; Yes, allow all edits during this session (shift+tab) ×12; No ×12
- **labels plan**: Yes, auto-accept edits ×11; Yes, manually approve edits ×11; Tell Claude what to change shift+tab to approve with this feedback ×11
- **labels web page**: Yes ×3; Yes, and don't ask again for … ×3; No, and tell Claude what to do differently (esc) ×3
- **labels write**: Yes ×18; Yes, allow all edits during this session (shift+tab) ×18; No ×18
- **transcript records**: assistant ×310; user (toolUseResult) ×282; attachment ×92; user ×3

#### claude 2.1.149

- **dialog while the hook waits**: yes ×271
- **hook**: called ×294
- **hook after the terminal's No or Esc**: keeps waiting ×34; killed ×12
- **hook after the terminal's Yes**: keeps waiting ×46; killed ×6
- **hook fields**: session_id ×294; transcript_path ×294; cwd ×294; permission_mode ×294; effort ×294; hook_event_name ×294; tool_name ×294; tool_input ×294; permission_suggestions ×258
- **labels command**: Yes ×169; No ×169; Yes, and don’t ask again for … ×139; Yes, and don't ask again for … ×17; Yes, and allow access to tmp/ and python3 scripts/export_orders.py 2026-09 commands ×1
- **labels edit**: Yes ×39; Yes, allow all edits during this session (shift+tab) ×39; No ×39
- **labels mcp**: Yes ×11; No ×11; Yes, and don't ask again for … ×10
- **labels notebook**: Yes ×3; Yes, allow all edits during this session (shift+tab) ×3; No ×3
- **labels plan**: Yes, auto-accept edits ×11; Yes, manually approve edits ×11; Tell Claude what to change shift+tab to approve with this feedback ×11
- **labels web page**: Yes ×12; Yes, and don't ask again for … ×12; No, and tell Claude what to do differently (esc) ×12
- **labels write**: Yes ×14; Yes, allow all edits during this session (shift+tab) ×14; No ×14
- **transcript records**: assistant ×307; user (toolUseResult) ×279; attachment ×74; user ×3

#### claude 2.1.195

- **dialog while the hook waits**: yes ×266
- **hook**: called ×288; not called ×1
- **hook after the terminal's No or Esc**: ended by SIGTERM ×19; keeps waiting ×14
- **hook after the terminal's Yes**: keeps waiting ×46; ended by SIGTERM ×7
- **hook fields**: session_id ×288; transcript_path ×288; cwd ×288; permission_mode ×288; effort ×288; hook_event_name ×288; tool_name ×288; tool_input ×288; permission_suggestions ×253
- **labels command**: Yes ×176; No ×175; Yes, and don’t ask again for … ×150; Yes, and don't ask again for … ×18; Noome/dev/work/churn-notebooks ×1; Yes, and always allow access to data/ from this project ×1
- **labels edit**: Yes ×35; Yes, allow all edits during this session (shift+tab) ×35; No ×35
- **labels mcp**: Yes ×8; Yes, and don't ask again for … ×8; No ×8
- **labels notebook**: Yes ×7; Yes, allow all edits during this session (shift+tab) ×7; No ×7
- **labels plan**: Yes, and use auto mode ×13; Yes, manually approve edits ×13; Tell Claude what to change shift+tab to approve with this feedback ×13
- **labels web page**: Yes ×9; Yes, and don't ask again for … ×9; No, and tell Claude what to do differently (esc) ×9
- **labels write**: Yes ×20; Yes, allow all edits during this session (shift+tab) ×20; No ×20
- **transcript records**: assistant ×314; user (toolUseResult) ×291; attachment ×81

#### claude 2.1.241

- **dialog while the hook waits**: yes ×335
- **hook**: called ×356
- **hook after the terminal's No or Esc**: ended by SIGTERM ×44; keeps waiting ×17
- **hook after the terminal's Yes**: keeps waiting ×56; ended by SIGTERM ×9
- **hook fields**: session_id ×356; transcript_path ×356; cwd ×356; prompt_id ×356; permission_mode ×356; effort ×356; hook_event_name ×356; tool_name ×356; tool_input ×356
- **labels command**: Yes ×187; No ×187; Yes, and don’t ask again for … ×151; Yes, and don't ask again for … ×20; Yes, and always allow access to /home/dev/work/churn-notebooks/data/raw from this project ×4; Yes, and always allow access to /home/dev/work/docs-site/public from this project ×2; Yes, and always allow access to /tmp from this project ×1
- **labels edit**: Yes ×51; Yes, and switch to accept edits (auto-approve file edits and common file commands) for this session (shift+tab ×51; No ×51
- **labels mcp**: Yes ×15; No ×15; Yes, and don't ask again for … ×12
- **labels notebook**: Yes ×4; Yes, and switch to accept edits (auto-approve file edits and common file commands) for this session (shift+tab ×4; No ×4
- **labels plan**: Yes, and use auto mode ×13; Yes, manually approve edits ×13; Tell Claude what to change shift+tab to approve with this feedback ×13
- **labels web page**: Yes ×12; Yes, and don't ask again for … ×12; No, and tell Claude what to do differently (esc) ×12
- **labels write**: Yes ×27; Yes, and switch to accept edits (auto-approve file edits and common file commands) for this session (shift+tab ×27; No ×27
- **transcript records**: assistant ×356; user (toolUseResult) ×188; user (toolDenialKind, toolUseResult) ×145; attachment ×105

#### claude 2.1.252

- **dialog while the hook waits**: yes ×3
- **hook**: called ×3; not called ×1
- **hook fields**: session_id ×3; transcript_path ×3; cwd ×3; prompt_id ×3; permission_mode ×3; effort ×3; hook_event_name ×3; tool_name ×3; tool_input ×3
- **labels command**: Yes ×4; Yes, and don’t ask again for … ×4; Yes, and switch to auto mode · auto mode handles these prompts for you ×4; No ×4
- **transcript records**: assistant ×4; user (toolUseResult) ×4

#### claude 2.1.267

- **dialog while the hook waits**: yes ×4
- **hook**: called ×4
- **hook fields**: session_id ×4; transcript_path ×4; cwd ×4; prompt_id ×4; permission_mode ×4; effort ×4; hook_event_name ×4; tool_name ×4; tool_input ×4
- **labels command**: Yes ×4; Yes, and don’t ask again for … ×4; Yes, and switch to auto mode · auto mode handles these prompts for you ×4; No ×4
- **transcript records**: assistant ×4; user (toolUseResult) ×4

#### claude 2.1.268

- **dialog while the hook waits**: yes ×3
- **hook**: called ×3
- **hook fields**: session_id ×3; transcript_path ×3; cwd ×3; prompt_id ×3; permission_mode ×3; effort ×3; hook_event_name ×3; tool_name ×3; tool_input ×3
- **labels command**: Yes ×3; Yes, and don’t ask again for … ×3; Yes, and switch to auto mode · auto mode handles these prompts for you ×3; No ×3
- **transcript records**: assistant ×3; user (toolUseResult) ×2; user (toolDenialKind, toolUseResult) ×1

#### claude 2.1.269

- **dialog while the hook waits**: yes ×3
- **hook**: called ×3
- **hook fields**: session_id ×3; transcript_path ×3; cwd ×3; prompt_id ×3; permission_mode ×3; effort ×3; hook_event_name ×3; tool_name ×3; tool_input ×3
- **labels command**: Yes ×3; Yes, and don’t ask again for … ×3; Yes, and switch to auto mode · auto mode handles these prompts for you ×3; No ×3
- **transcript records**: assistant ×3; user (toolUseResult) ×2; user (toolDenialKind, toolUseResult) ×1

#### claude 2.1.271

- **dialog while the hook waits**: yes ×3
- **hook**: called ×3
- **hook fields**: session_id ×3; transcript_path ×3; cwd ×3; prompt_id ×3; permission_mode ×3; effort ×3; hook_event_name ×3; tool_name ×3; tool_input ×3
- **labels command**: Yes ×3; Yes, and don’t ask again for … ×3; Yes, and switch to auto mode · auto mode handles these prompts for you ×3; No ×3
- **transcript records**: assistant ×3; user (toolUseResult) ×2; user (toolDenialKind, toolUseResult) ×1

#### claude 2.1.274

- **dialog while the hook waits**: yes ×3
- **hook**: called ×3
- **hook fields**: session_id ×3; transcript_path ×3; cwd ×3; prompt_id ×3; permission_mode ×3; effort ×3; hook_event_name ×3; tool_name ×3; tool_input ×3
- **labels command**: Yes ×3; Yes, and don’t ask again for … ×3; Yes, and switch to auto mode · auto mode handles these prompts for you ×3; No ×3
- **transcript records**: assistant ×3; user (toolUseResult) ×2; user (toolDenialKind, toolUseResult) ×1

#### claude 2.1.276

- **dialog while the hook waits**: yes ×6
- **hook**: called ×6
- **hook fields**: session_id ×6; transcript_path ×6; cwd ×6; prompt_id ×6; permission_mode ×6; effort ×6; hook_event_name ×6; tool_name ×6; tool_input ×6
- **labels command**: Yes ×6; Yes, and don’t ask again for … ×6; Yes, and switch to auto mode · auto mode handles these prompts for you ×6; No ×6
- **transcript records**: assistant ×6; user (toolUseResult) ×4; user (toolDenialKind, toolUseResult) ×2

#### claude 2.1.281

- **dialog while the hook waits**: yes ×6
- **hook**: called ×6
- **hook fields**: session_id ×6; transcript_path ×6; cwd ×6; prompt_id ×6; permission_mode ×6; effort ×6; hook_event_name ×6; tool_name ×6; tool_input ×6
- **labels command**: Yes ×6; Yes, and don’t ask again for … ×6; Yes, and switch to auto mode · auto mode handles these prompts for you ×6; No ×6
- **transcript records**: assistant ×6; user (toolUseResult) ×4; user (toolDenialKind, toolUseResult) ×2

#### claude 2.1.286

- **dialog while the hook waits**: yes ×333
- **hook**: called ×353
- **hook after the terminal's No or Esc**: ended by SIGTERM ×34; keeps waiting ×17
- **hook after the terminal's Yes**: keeps waiting ×73
- **hook fields**: session_id ×353; transcript_path ×353; cwd ×353; prompt_id ×353; permission_mode ×353; effort ×353; hook_event_name ×353; tool_name ×353; tool_input ×353
- **labels command**: Yes ×198; Yes, and switch to auto mode · auto mode handles these prompts for you ×198; No ×198; Yes, and don’t ask again for … ×160; Yes, and don't ask again for … ×25; Yes, and always allow access to /home/dev/work/orders-api/tests/fixtures from this project ×1; Yes, and allow access to /tmp and bash -x scripts/backup.sh commands ×1; Yes, and always allow access to /tmp from this project ×1
- **labels edit**: Yes ×49; Yes, and switch to accept edits (auto-approve file edits and common file commands) for this session (shift+tab ×49; No ×49
- **labels mcp**: Yes ×13; No ×13; Yes, and don't ask again for … ×10
- **labels notebook**: Yes ×3; Yes, and switch to accept edits (auto-approve file edits and common file commands) for this session (shift+tab ×3; No ×3
- **labels plan**: Yes, and use auto mode ×10; Yes, manually approve edits ×10; Tell Claude what to change shift+tab to approve with this feedback ×10
- **labels web page**: Yes ×9; Yes, and don't ask again for … ×9; No, and tell Claude what to do differently (esc) ×9
- **labels write**: Yes ×21; Yes, and switch to accept edits (auto-approve file edits and common file commands) for this session (shift+tab ×21; No ×21
- **transcript records**: assistant ×353; user (toolUseResult) ×194; user (toolDenialKind, toolUseResult) ×138; attachment ×106

#### claude 2.1.326

- **dialog while the hook waits**: yes ×299
- **hook**: called ×319; not called ×5
- **hook after the terminal's No or Esc**: ended by SIGTERM ×23; keeps waiting ×19
- **hook after the terminal's Yes**: keeps waiting ×61
- **hook fields**: session_id ×319; transcript_path ×319; cwd ×319; prompt_id ×319; permission_mode ×319; effort ×319; hook_event_name ×319; tool_name ×319; tool_input ×319
- **labels command**: Yes ×198; No ×198; Yes, and switch to auto mode · auto mode handles these prompts for you ×193; Yes, and don’t ask again for … ×152; Yes, and don't ask again for … ×18; Yes, and always allow access to /tmp from this project ×2; Yes, and allow access to /home/dev and go build commands ×1; Yes, and allow access to /tmp and bash -x scripts/backup.sh commands ×1
- **labels edit**: Yes ×52; Yes, and switch to accept edits (auto-approve file edits and common file commands) for this session (shift+tab ×52; No ×52
- **labels mcp**: Yes ×11; No ×11; Yes, and don't ask again for … ×10
- **labels notebook**: Yes ×3; Yes, and switch to accept edits (auto-approve file edits and common file commands) for this session (shift+tab ×3; No ×3
- **labels plan**: Yes, and use auto mode ×15; Yes, manually approve edits ×15; Tell Claude what to change shift+tab to approve with this feedback ×15
- **labels web page**: Yes ×11; Yes, and don't ask again for … ×11; No, and tell Claude what to do differently (esc) ×11
- **labels write**: Yes ×32; Yes, and switch to accept edits (auto-approve file edits and common file commands) for this session (shift+tab ×32; No ×32
- **transcript records**: assistant ×367; user (permissionDecision, toolUseResult) ×212; api-request-blob ×93; attachment ×92; user (toolDenialKind, toolUseResult) ×84; user (toolDenialKind, permissionDecision, toolUseResult) ×50

#### claude 2.1.352

- **dialog while the hook waits**: yes ×331
- **hook**: called ×351; not called ×4
- **hook after the terminal's No or Esc**: ended by SIGTERM ×35; keeps waiting ×20
- **hook after the terminal's Yes**: keeps waiting ×62
- **hook fields**: session_id ×351; transcript_path ×351; cwd ×351; prompt_id ×351; permission_mode ×351; effort ×351; model ×351; context_window ×351; hook_event_name ×351
- **labels command**: Yes ×195; No ×195; Yes, and switch to auto mode · auto mode handles these prompts for you ×190; Yes, and don’t ask again for … ×153; Yes, and don't ask again for … ×25; Yes, and always allow access to /tmp from this project ×4; Yes, and allow access to /tmp and python3 scripts/export_orders.py 2026-11 commands ×2; Yes, and always allow access to /home/dev/work/orders-api/tests/fixtures from this project ×1; Yes, and allow access to /tmp and go test * commands ×1
- **labels edit**: Yes ×72; Yes, and switch to accept edits (auto-approve file edits and common file commands) for this session (shift+tab ×72; No ×72
- **labels mcp**: Yes ×13; Yes, and don't ask again for … ×13; No ×13
- **labels notebook**: Yes ×2; Yes, and switch to accept edits (auto-approve file edits and common file commands) for this session (shift+tab ×2; No ×2
- **labels plan**: Yes, and use auto mode ×15; Yes, manually approve edits ×15; Tell Claude what to change shift+tab to approve with this feedback ×15
- **labels web page**: Yes ×10; Yes, and don't ask again for … ×10; No, and tell Claude what to do differently ×10
- **labels write**: Yes ×33; Yes, and switch to accept edits (auto-approve file edits and common file commands) for this session (shift+tab ×33; No ×33
- **transcript records**: assistant ×394; user (permissionDecision, toolUseResult) ×212; call-started ×172; declined-call ×139; attachment ×110; user (toolDenialKind, toolUseResult) ×97; api-request-blob ×89; user (toolDenialKind, permissionDecision, toolUseResult) ×63

#### claude 2.1.358

- **dialog while the hook waits**: yes ×702
- **hook**: called ×723; not called ×9
- **hook after the terminal's No or Esc**: ended by SIGTERM ×75; keeps waiting ×54
- **hook after the terminal's Yes**: keeps waiting ×196
- **hook fields**: session_id ×723; transcript_path ×723; cwd ×723; prompt_id ×723; permission_mode ×723; effort ×723; model ×723; context_window ×723; hook_event_name ×723
- **labels command**: Yes ×405; No ×405; Yes, and switch to auto mode · auto mode handles these prompts for you ×400; Yes, and don’t ask again for … ×303; Yes, and don't ask again for … ×59; Yes, and always allow access to /tmp from this project ×4; Yes, and always allow access to /home/dev/work/churn-notebooks/data from this project ×3; Yes, and allow access to /tmp and go test * commands ×2; Yes, and always allow access to /home/dev/work/orders-api/tests/fixtures from this project ×2
- **labels edit**: Yes ×115; Yes, and switch to accept edits (auto-approve file edits and common file commands) for this session (shift+tab ×115; No ×115
- **labels mcp**: Yes ×51; Yes, and don't ask again for … ×51; No ×51
- **labels notebook**: Yes ×17; Yes, and switch to accept edits (auto-approve file edits and common file commands) for this session (shift+tab ×17; No ×17
- **labels plan**: Yes, and use auto mode ×25; Yes, manually approve edits ×25; Tell Claude what to change shift+tab to approve with this feedback ×25
- **labels web page**: Yes ×27; Yes, and don't ask again for … ×27; No, and tell Claude what to do differently ×27
- **labels write**: Yes ×68; Yes, and switch to accept edits (auto-approve file edits and common file commands) for this session (shift+tab ×68; No ×68
- **transcript records**: assistant ×800; user (permissionDecision, toolUseResult) ×465; call-started ×385; attachment ×258; declined-call ×226; api-request-blob ×185; user (toolDenialKind, permissionDecision, toolUseResult) ×161; user (toolDenialKind, toolUseResult) ×154

#### codex 0.101.0

- **labels command**: Yes, proceed (y) ×62; No, and tell Codex what to do differently (esc) ×62; Yes, and don't ask again for commands that start with … ×59
- **labels edit**: Yes, proceed (y) ×34; Yes, and don't ask again for … ×34; No, and tell Codex what to do differently (esc) ×34
- **transcript records**: function_call ×62; function_call_output ×62; custom_tool_call ×34; custom_tool_call_output ×34

#### codex 0.115.0

- **labels command**: Yes, proceed (y) ×55; No, and tell Codex what to do differently (esc) ×55; Yes, and don't ask again for commands that start with … ×54
- **labels edit**: Yes, proceed (y) ×24; Yes, and don't ask again for … ×24; No, and tell Codex what to do differently (esc) ×24
- **labels plan**: No, stay in Plan mode     Continue planning with the model. ×2; Yes, implement this plan  Switch to Default and start ×1; Yes, implement this plan  Switch to Default and start coding. ×1
- **transcript records**: function_call ×63; function_call_output ×63; custom_tool_call ×24; custom_tool_call_output ×24

#### codex 0.122.0

- **dialog while the hook waits**: no ×44
- **hook**: called ×44; not called ×22
- **hook fields**: session_id ×44; turn_id ×44; transcript_path ×44; cwd ×44; hook_event_name ×44; model ×44; permission_mode ×44; tool_name ×44; tool_input ×44
- **labels command**: Yes, proceed (y) ×44; Yes, and don't ask again for commands that start with … ×44; No, and tell Codex what to do differently (esc) ×44
- **labels edit**: Yes, proceed (y) ×25; Yes, and don't ask again for … ×25; No, and tell Codex what to do differently (esc) ×25
- **labels mcp**: Allow                   Run the tool and continue. ×6; Allow for this session  Run the tool and remember this choice for this session. ×6; Always allow            Run the tool and remember this choice for future tool calls. ×6; Cancel                  Cancel this tool call ×6
- **labels plan**: Yes, clear context and implement  Fresh thread with this plan. ×3; Yes, implement this plan          Switch to Default and start coding. ×2; No, stay in Plan mode             Continue planning with the model. ×2; Yes, implement this plan          Switch to Default and start ×1; No, stay in Plan mode             Continue planning with the ×1
- **transcript records**: function_call ×76; function_call_output ×73; exec_command_end ×29; custom_tool_call ×25; custom_tool_call_output ×25; patch_apply_end ×15; mcp_tool_call_end ×6

#### codex 0.124.0

- **dialog while the hook waits**: no ×150
- **hook**: called ×150
- **hook fields**: session_id ×150; turn_id ×150; transcript_path ×150; cwd ×150; hook_event_name ×150; model ×150; permission_mode ×150; tool_name ×150; tool_input ×150
- **labels command**: Yes, proceed (y) ×76; No, and tell Codex what to do differently (esc) ×76; Yes, and don't ask again for commands that start with … ×75
- **labels edit**: Yes, proceed (y) ×34; Yes, and don't ask again for … ×34; No, and tell Codex what to do differently (esc) ×34
- **labels mcp**: Allow                   Run the tool and continue. ×1; Allow for this session  Run the tool and remember this choice for this session. ×1; Always allow            Run the tool and remember this choice for future tool calls. ×1; Cancel                  Cancel this tool call ×1
- **labels plan**: Yes, implement this plan          Switch to Default and start coding. ×2; Yes, clear context and implement  Fresh thread with this plan. ×2; No, stay in Plan mode             Continue planning with the model. ×2
- **transcript records**: function_call ×124; function_call_output ×121; exec_command_end ×63; custom_tool_call ×51; custom_tool_call_output ×51; patch_apply_end ×34; mcp_tool_call_end ×4

#### codex 0.129.0

- **dialog while the hook waits**: no ×72
- **hook**: called ×72
- **hook fields**: session_id ×72; turn_id ×72; transcript_path ×72; cwd ×72; hook_event_name ×72; model ×72; permission_mode ×72; tool_name ×72; tool_input ×72
- **labels command**: Yes, proceed (y) ×24; No, and tell Codex what to do differently (esc) ×24; Yes, and don't ask again for commands that start with … ×22
- **labels edit**: Yes, proceed (y) ×18; Yes, and don't ask again for … ×18; No, and tell Codex what to do differently (esc) ×18
- **labels mcp**: Allow                   Run the tool and continue. ×3; Allow for this session  Run the tool and remember this choice for this session. ×3; Always allow            Run the tool and remember this choice for future tool calls. ×3; Cancel                  Cancel this tool call ×3
- **labels plan**: Yes, implement this plan          Switch to Default and start coding. ×2; Yes, clear context and implement  Fresh thread with this plan. ×2; No, stay in Plan mode             Continue planning with the model. ×2
- **transcript records**: function_call ×60; function_call_output ×57; custom_tool_call ×26; custom_tool_call_output ×26; patch_apply_end ×18; mcp_tool_call_end ×6

#### codex 0.135.0

- **dialog while the hook waits**: no ×214; yes ×3
- **hook**: called ×217; not called ×2
- **hook fields**: session_id ×217; turn_id ×217; transcript_path ×217; cwd ×217; hook_event_name ×217; model ×217; permission_mode ×217; tool_name ×217; tool_input ×217
- **labels command**: Yes, proceed (y) ×87; No, and tell Codex what to do differently (esc) ×87; Yes, and don't ask again for commands that start with … ×85
- **labels edit**: Yes, proceed (y) ×40; Yes, and don't ask again for … ×40; No, and tell Codex what to do differently (esc) ×40
- **labels mcp**: Allow                   Run the tool and continue. ×13; Allow for this session  Run the tool and remember this choice for this session. ×13; Always allow            Run the tool and remember this choice for future tool calls. ×13; Cancel                  Cancel this tool call ×13
- **labels plan**: Yes, implement this plan          Switch to Default and start coding. ×1; Yes, clear context and implement  Fresh thread with this plan. ×1; No, stay in Plan mode             Continue planning with the model. ×1
- **transcript records**: function_call ×166; function_call_output ×163; custom_tool_call ×65; custom_tool_call_output ×65; patch_apply_end ×45; mcp_tool_call_end ×19

#### codex 0.145.0

- **dialog while the hook waits**: no ×104
- **hook**: called ×106; not called ×1
- **hook fields**: session_id ×106; turn_id ×106; transcript_path ×106; cwd ×106; hook_event_name ×106; model ×106; permission_mode ×106; tool_name ×106; tool_input ×106
- **labels command**: Yes, proceed (y) ×54; No, and tell Codex what to do differently (esc) ×54; Yes, and don't ask again for commands that start with … ×53
- **labels edit**: Yes, proceed (y) ×24; Yes, and don't ask again for … ×24; No, and tell Codex what to do differently (esc) ×24
- **labels mcp**: Allow                   Run the tool and continue. ×5; Allow for this session  Run the tool and remember this choice for this session. ×5; Always allow            Run the tool and remember this choice for future tool calls. ×5; Cancel                  Cancel this tool call ×5
- **labels plan**: Yes, clear context and implement  Fresh thread with this plan. ×2; Yes, implement this plan          Switch to Default and start coding. ×1; No, stay in Plan mode             Continue planning with the model. ×1; Yes, implement this plan          Switch to Default and start ×1; No, stay in Plan mode             Continue planning with the ×1
- **transcript records**: custom_tool_call ×100; custom_tool_call_output ×94; function_call ×35; function_call_output ×35; patch_apply_end ×12; mcp_tool_call_end ×3

#### codex 0.155.0

- **dialog while the hook waits**: no ×166; yes ×3
- **hook**: called ×171
- **hook fields**: session_id ×171; turn_id ×171; transcript_path ×171; cwd ×171; hook_event_name ×171; model ×171; permission_mode ×171; tool_name ×171; tool_input ×171
- **labels command**: Yes, proceed (y) ×87; No, and tell Codex what to do differently (esc) ×87; Yes, and don't ask again for commands that start with … ×85
- **labels edit**: Yes, proceed (y) ×27; Yes, and don't ask again for … ×27; No, and tell Codex what to do differently (esc) ×27
- **labels mcp**: Allow                   Run the tool and continue. ×3; Allow for this session  Run the tool and remember this choice for this session. ×3; Always allow            Run the tool and remember this choice for future tool calls. ×3; Cancel                  Cancel this tool call ×3
- **labels plan**: Yes, implement this plan          Switch to Default and start coding. ×2; Yes, clear context and implement  Fresh thread with this plan. ×2; No, stay in Plan mode             Continue planning with the model. ×2
- **transcript records**: custom_tool_call ×150; custom_tool_call_output ×145; function_call ×35; function_call_output ×35; item_completed ×28

#### codex 0.165.0

- **app-server decisions offered**: accept ×88; acceptWithExecpolicyAmendment ×88; cancel ×88
- **app-server requests**: item/commandExecution/requestApproval ×88; item/fileChange/requestApproval ×14; mcpServer/elicitation/request ×4; item/tool/requestUserInput ×2
- **dialog while the hook waits**: no ×107
- **hook**: called ×111
- **hook fields**: session_id ×111; turn_id ×111; transcript_path ×111; cwd ×111; hook_event_name ×111; model ×111; permission_mode ×111; tool_name ×111; tool_input ×111
- **labels command**: Yes, proceed (y) ×146; No, and tell Codex what to do differently (esc) ×146; Yes, and don't ask again for commands that start with … ×141
- **labels edit**: Yes, proceed (y) ×35; Yes, and don't ask again for … ×35; No, and tell Codex what to do differently (esc) ×35
- **labels mcp**: Allow                   Run the tool and continue ×10; Allow for this session  Run the tool and remember this choice for this session ×10; Always allow            Run the tool and remember this choice for future tool calls ×10; Cancel                  Cancel this tool call ×10
- **labels plan**: Yes, implement this plan          Switch to Default and start coding ×1; Yes, clear context and implement  Fresh thread with this plan ×1; No, stay in Plan mode             Continue planning with the model ×1
- **labels script**: Yes, proceed (y) ×3; Yes, and don't ask again for commands that start with … ×3; No, and tell Codex what to do differently (esc) ×3
- **transcript records**: custom_tool_call ×188; custom_tool_call_output ×183; function_call ×60; function_call_output ×60; item_completed ×49; verified_answer ×2

#### codex 0.174.0

- **app-server decisions offered**: accept ×93; acceptWithExecpolicyAmendment ×93; cancel ×93
- **app-server requests**: item/commandExecution/requestApproval ×93; item/fileChange/requestApproval ×17; item/tool/requestUserInput ×4
- **dialog while the hook waits**: no ×149
- **hook**: called ×154; not called ×16
- **hook fields**: session_id ×154; turn_id ×154; transcript_path ×154; cwd ×154; hook_event_name ×154; model ×154; permission_mode ×154; tool_name ×154; tool_input ×154
- **labels command**: Yes, proceed (y) ×171; No, and tell Codex what to do differently (esc) ×170; Yes, and don't ask again for commands that start with … ×165
- **labels edit**: Yes, proceed (y) ×63; Yes, and don't ask again for … ×63; No, and tell Codex what to do differently (esc) ×63
- **labels plan**: Yes, implement this plan          Switch to Default and start coding ×1; Yes, clear context and implement  Fresh thread with this plan ×1; No, stay in Plan mode             Continue planning with the model ×1
- **labels script**: Yes, proceed (y) ×4; Yes, and don't ask again for commands that start with … ×4; No, and tell Codex what to do differently (esc) ×4
- **transcript records**: custom_tool_call ×299; custom_tool_call_output ×292; function_call ×15; function_call_output ×15; item_completed ×14; verified_answer ×4

#### codex 0.180.0

- **app-server decisions offered**: accept ×92; acceptWithExecpolicyAmendment ×92; cancel ×92
- **app-server requests**: item/commandExecution/requestApproval ×92; item/tool/requestUserInput ×15; item/fileChange/requestApproval ×14
- **dialog while the hook waits**: no ×180
- **hook**: called ×184; not called ×2
- **hook fields**: session_id ×184; turn_id ×184; transcript_path ×184; cwd ×184; hook_event_name ×184; model ×184; permission_mode ×184; tool_name ×184; tool_input ×184
- **labels command**: Yes, proceed (y) ×182; No, and tell Codex what to do differently (esc) ×182; Yes, and don't ask again for commands that start with … ×179
- **labels edit**: Yes, proceed (y) ×59; Yes, and don't ask again for … ×59; No, and tell Codex what to do differently (esc) ×59
- **labels plan**: Yes, implement this plan          Switch to Default and start coding ×3; Yes, clear context and implement  Fresh thread with this plan ×3; No, stay in Plan mode             Continue planning with the model ×3; Yes, implement this plan ×2; Yes, clear context and implement ×2; No, stay in Plan mode ×2
- **labels script**: Yes, proceed (y) ×3; Yes, and don't ask again for commands that start with … ×3; No, and tell Codex what to do differently (esc) ×3
- **transcript records**: custom_tool_call ×273; custom_tool_call_output ×267; function_call ×62; function_call_output ×62; item_completed ×57; verified_answer ×15
