# Answer deck screen: build specification

Base: design 1 (full window, one frozen card, evidence left, decision right). Grafts: design 2's gates computed by yebisu, marked lines and "not seen" counts; design 3's finger-down capture, drafted replies and background rules.
Checked by reading code, not by running it: the pinned GPUI, herdr-uikit, yebisu at fe02756, and the uncommitted `ask/` model in `scratchpad/wt-ui`. "CHANGE" marks where that model must differ.

## 0. Target
- Not shown to be reachable. Mid estimates for 24 cards: design 1, 197-209 s (easier mix); design 3, 284-296 s (scripted sample night, drafted reasons); design 2, 379-400 s. All rest on assumed speeds; nobody was timed.
- Do not remove a guard to reach 180 s. Allowed levers: shorter prepared text, drafted replies, fewer repeated questions. Report "answered by 180 s" and "time for all" separately.

## 1. Contract and helper changes (before the UI)
1. `choices[].n` (optional): the agent's own number. `terminal_only` becomes `[{"n":2,"label":"..."}]`. Omit `n` when the dialog was not read (always so for Codex).
2. Recommendation gains `headline` (max 28 full-width characters), `text` (drafted reply, max 120) and `look` (max 3 of `{path,line,why}`). The helper rejects a recommendation over these limits.
3. Open slot gains `project` (git root name, worktree included) and `hold_until_ms`, both outside the digest.
4. `hold_seconds` is now 6 h for Claude and 20 min for Codex, so an overnight Codex question leaves the deck before morning. Set both to 12 h. The reason for 20 min is not written down; ask the helper's author first.
5. Questions an agent asks as plain text at the end of a turn raise no hook. They are not covered; count them in the coverage figure.

## 2. Surface and size classes (points after app zoom; usable width = window minus safe area)
- `render_answer_deck` beside `render_forward_sheet` in app.rs: `absolute().inset_0().occlude()`, `BACKGROUND`, decision area `SURFACE`. No animation.
- Header 52: Close, "7 of 24" (plus "+2 new"), project / host / agent / waiting time, Later. Clear of `platform_window_controls`. No running clock.
- Footer 44: Undo (while an answer is held), "2 sending, 1 problem", key hints only if `hardware_keyboard_attached()`.

| Class | When | Evidence | Decision area |
|---|---|---|---|
| Wide | width >= 1100 and height >= 600 | left, rest of width | right column, 360 (340 below 1300) |
| Stacked | 560-1099, or Wide too low | top | bottom panel 320 (376 where 1000 or more are between header and footer): recommendation left half, choices right half |
| Narrow | < 560 | top, wrapped, never sideways | bottom panel: headline (2 lines) or, when it has something to say, the confirm row in its place; choices 44 high, action row 44 |
- Do not use `compact_window` for this; it only triggers below 352. If the terminal's "Window too small" applies, show that and accept no answer.
- Decision area, top to bottom, positions identical on every card: recommendation box 176, in a higher column 196 or 236 (its place stays when there is none); confirm row 56 (hint, confirm button or void notice); choices 60 high with 8 gaps, anchored to the bottom; action row 44 (Reply, Open terminal). Options with descriptions are 72 high, or 64 where that brings one more of them on the page; the height depends on the card and the window alone. In Stacked, choices are 48.
- The decision area never scrolls. Overflow becomes a "2 more choices" row that turns the page.
- Typing mode (Reply open): the decision area shows only the target-choice chip 44, the field (44-132) and Send 52. Evidence shrinks to at least 96. Use the keyboard rect as the palette does (`palette_usable_viewport`).
- Evidence: code 14 on 20 pt rows, body 15, smallest 13, via `text_points`. Rows are wrapped to the column count on a worker (CJK counts 2), keyed by digest and columns, drawn with `uniform_list` (new to this app). Prepare the next two cards early.
- Do not put small `RED` text on `RAISED`. Diff rows keep + and -; risk is a word.

## 3. Card anatomy
Common order: marked lines, question in the agent's words, evidence, agent's last message (quoted, "The agent says", 2 lines, expandable).
- Marked lines: up to 3 pinned verbatim with flag name and path:line, then "+4 more marked". The recommendation's `look` lines appear as "Claude points here", only if path and line exist in the card.
- Always visible: project, host, agent, unseen-line count, `truncated`, visible marks for hidden characters. Never write "safe" or "no problems".
- Recommendation box: "Claude suggests: <label>", headline, risk word, up to 3 lines of reason. A tap opens the full reason and `checked` in the evidence area. Empty box: "No recommendation yet". Drafted `text` is shown in full.
- Choices: agent's order, exact label, keycap. The recommended one gets an accent border and the word "Suggested"; it never moves. Terminal-only labels are muted, with their number, not pressable.
- `release` is not a numbered choice; Open terminal does it.
- Every other choice has a button. On a form the options come first, then each choice that answers the whole form otherwise (`tell`, `decline`), numbered on; the refusal that stops the agent is Cancel.

| Type | Evidence | Decision |
|---|---|---|
| Command (Claude, Codex) | whole command, one segment per row at `&&`, `\|\|`, `;`, `\|` and newline; cwd | choices; a lasting one shows its full scope text |
| Short diff (fits the pane) | path, +/- counts, whole diff | choices |
| Long diff | file table, then hunks; lockfiles collapsed to name and counts unless marked | approving choice reads "Yes, 374 lines not seen" |
| Plan | headings and `look` lines first, full plan below | choices; if text is required, the choice opens the field |
| One question, one choice | question and all options in full | options 1-n; one press sends |
| Several questions or multi-select | all questions in full, active one highlighted | active question's options; suggestions pre-ticked while the draft is untouched; button spells out "Send: SQLite; unit, e2e"; separate Cancel button |
| Notice (trust, sign-in, no hook) | status line, host, terminal | Open terminal, Dismiss |
| Unreadable or undelivered | what is known, what was chosen | Open terminal, Dismiss |
- Claude's No without text asks the agent to stop and wait (contract). Its second line says "Asks the agent to stop". With a draft: "No, with the reason above".
- Repeats: "Asked 5 times tonight" from `asked_tonight`. Settling once means the agent's own "don't ask again" choice, always two steps.

## 4. Order and grouping (CHANGE: now oldest first)
- Frozen at opening. Pass 1: commands, questions, short diffs. Pass 2: long diffs and plans. Then unreadable cards and notices. Quick first, because it frees the most agents if the owner stops midway.
- Inside a pass: by project, oldest project first, oldest card first. Cards of one agent session keep creation order; if one is long, the later ones follow it into pass 2.
- Byte-identical commands sit next to each other with "Same command as the last card, other folder". Each is answered separately.
- New questions join the end of their pass. Returned cards come directly after the card on screen, never over it.

## 5. Keys (no text field focused; fresh presses only, `is_held` ignored)
| Key | Action |
|---|---|
| 1-9 | the agent's number `n`; without `n`, its place among all choices (outlined keycap). One on another page takes the second step. A terminal-only number does nothing, and no number refuses a form while its question has no options: that one wants text. Sends, or ticks in a set |
| Return | sends the suggestion as drawn, or the ticks in a set; confirms an armed choice. On a card where the owner armed a choice it only confirms from then on, also after the 6 s ran out |
| Space / Shift-Space, Up / Down | evidence by page, by line. Never advances |
| J / K | next / previous marked or pointed line |
| Tab / Shift-Tab | next / previous question in a set |
| X | Cancel on a question set |
| Right / Left | later / back, without answering |
| R | reply field. Where it can open none it says why |
| Cmd-O | open terminal. No letter does: a word typed by mistake must not lead to one |
| U or Cmd-Z | undo the held answer. Too late, it says so, and what follows is for no card: keys do nothing until a pause, as where no field is open, and 6.2b begins again |
| Escape | disarm, else close the field, else close the deck. The first one after an armed choice went away by itself, however long ago, only says so. For 400 ms after it closed the deck, and after the deck gave way to a terminal it opened, the terminal below gets no key but those with Command, also none by way of an IME, and every key held back begins that again: the keys of one phrase belong together |
| Cmd-J | open or close the deck; returns to the same card |
- A digit of a choice that takes words always opens the field, with the drafted words in it; a tap on that choice and Return send a draft that stands on the card.
- A digit that came too soon is dropped, and so is every one behind it until none came for 400 ms. The deck says so.
- Keys where no field is open: after an R that opened none, after a terminal that could not be shown, and after a letter that means nothing here, no key is a press and the deck says so. The first key after a pause of 2 s only ends that and the deck says so; Escape ends it too.
- For 1 s after an answer that was not given by Return, Return with nothing armed is dropped and the deck says so: it was the second step of that number or tap, and nobody read the next card yet. That card lost no press by it (6.2a). Return behind Return, or behind Cmd-Return, is the fast path.
- In a set every tick of a one-answer question, and words of the owner, go to the next question that he has not answered since the card came; ticks of the recommendation, or of an answer that was undone, are no answers of his. Return sends the ticks as long as he changed nothing. Once he did, it takes what stands there and goes on to the questions he was not on, and sends after the last. A set that was begun and left (Later, a close, Undo of another card) comes back at its first question with its ticks, and Return still goes to the questions he was not on.
- Cmd-J is unused in the pinned catalogue; Cmd-Shift-A belongs to AnnotateSelection there. Handle it beside `app_palette_key` in terminal_controls.rs with the same `command_priority_masked` check. Touch entries: status-bar chip, sidebar row, rail badge.
- Treat full-width digits as ASCII. Kana layouts already fall back to US digits in herdr-uikit's keymap, so no Cmd-digit variants.
- Reply field: new GPUI field of up to 8 wrapped lines on the `palette/field.rs` pattern; candidate bounds and drawing use the same shaped text. Return commits a conversion or adds a line and never sends. Cmd-Return or Send sends, only with nothing marked. A line break that arrives as text never sends. Words stay with the question id: they are sent exactly as typed, never after they were deleted, and only the owner, or the answer that carried them, removes them.
- `KeyOwner::AnswerDeck` in footer/keys.rs, also excluded in `terminal_owns_text_input`. On close, drop every key until all are released, so no digit reaches the terminal.

## 6. Guards
1. **Frozen front card** (CHANGE: today a changed card is redrawn in place, and a vanished one is replaced). A network event may only make the front card void, never swap it.
2. **One rule for every press** (replaces capture, the 400 ms and the rest after a recommendation). What a press means and where its button stands is a scene: card, standing, recommendation, question of the set, page of the choices, field open or closed, armed choice, note, place of the decision area. A painted scene that nothing covers is a generation; any change in it begins another one (`ask/deck/stage.rs`). A touch or click counts only if the whole of it was in the present generation and began when that was 400 ms old; so does a key that answers, confirms, dismisses or sends. Close is the one exception. The owner's own ticks begin no generation. A sheet above the deck, a terminal being opened and an app that is not active cover it: what is painted then starts no age and counts no row as seen. A long press on a button is a press. A button that is no answer says it too when the screen changed under the finger.
2a. **A press that did nothing is part of the rule**: Return and Send send in one step only if every press for an answer on this visit to the card had its effect. One that came too soon, went stale, met a card that takes no answer just now, had no button (a number, or nothing to accept), or went where no key counts was meant for something, and what follows it was meant to follow that (`Deck::lose`). So an armed choice of another button is taken back, and until the card is left Return, Send and a refusal of a form spell the answer out before it goes, as in 4a. A press of the armed choice itself, or of its confirm button, takes nothing back. Presses that were told what is missing (an unanswered question, words that wait, two steps) are not lost, and neither is a press that is no answer. A tap that slid away or that the system took is such a press too, and the deck says so. Where several can be ticked, a digit has the same effect when it takes away a tick that the owner did not set since the card came (of the recommendation, of an undone answer, of a card he left), or goes beside words of such an answer: it may have meant the opposite.
2b. **The second after an answer** (`shell/deck/unread.rs`). Whatever gave it, the next card is there and nobody has read it. A number, X or a tap for an answer that comes within 1 s is dropped, is lost for that card (2a) and begins the second again. The confirm button of a choice armed there, and words written there, are for that card and count. Undo in time ends the second. An answer whose Undo is pressed when its 2 s end waits up to 1 s more for the finger to lift.
3. **Touches from beginning to end** (`shell/deck/sequence.rs`). A listener at the app's root, there while the deck is closed too, knows a click that GPUI made of an unclaimed touch: it presses nothing on the deck. What began on the deck, a touch, its pan and coast, a trackpad's or wheel's scroll, a mouse button or a key, reaches nothing below after the deck closed, until it ends; nor does a touch, click or scroll that begins within 400 ms after the close.
4. **Two steps.** The choice arms for 6 s; then Return, or the confirm button, sends it. Needed for an approving answer when: the choice is `danger`; risk is high; hidden characters, `truncated` or unknown fields exist; a flag matches; or lines it is about were never fully painted, unless the card is a long diff or plan and the recommendation names the same choice. Refusals take one step.
4a. **Nothing is sent that could not be read.** Words that are cut, on another page or not drawn in this generation take the second step, whatever the answer: a suggestion and its own words, a label, the rules of a lasting choice, the ticks on Send. That step spells the answer out in the place of the evidence, and confirms only after all its rows were painted; the 6 s begin when the last one was. Characters that draw nothing are written out and count as not shown. A part with a comma, semicolon or quote stands in quotes.
5. **Flags**, computed in yebisu: recursive or forced delete, reset, drop; push, publish, deploy, upload; force or history rewrite; pipe to an interpreter, eval, decode; sudo, recursive chmod, `--no-verify`; secret paths; paths outside cwd; edits to agent, hook or CI settings. A recommendation can add a step, never remove one. If over a third of real cards need two steps, narrow this list.
6. **Late recommendation**: fills its box, clears an armed choice, never changes ticks the owner made, and begins a generation.
7. **Text left behind**: no press goes past words that wait, whatever they are for; Reply opens them, those of the question on the screen first. A choice that takes none, Return and Send are refused while the question has some.
8. `Drawn` carries host, link, slot, version, id and digest. The digest is recomputed from the parsed card, never copied.

## 7. Delivery feedback
- On a press the next card appears in the same frame. The answer is held 2 s with "Yes sent to orders-api. Undo", then queued once in the ledger. Undo brings that card back to the front.
- If a reading shows the question changed during the hold, drop the answer without writing.
- Closing the deck or opening a terminal queues held answers at once. Inactive changes nothing except cancelling a press. Background queues them inside the existing grace; without grace they are dropped and the cards return unanswered.
- Footer counts held, sending, received, problem. `received` counts as delivered; `applied` may come much later and has no timeout.
- Open terminal: where the dialog is hidden, write `release` first; otherwise just open it. The deck stays on the screen and keeps every key until the answers of that host are written and that very terminal is shown and focused. When it cannot be shown the deck stays and says so.
- What is said of answers is what the ledger and the slot prove. The counts are made from the answers of this visit: one that came back is in none of them, and one whose end was not seen is not "without effect". A question is decided elsewhere from `received` on, or when the terminal decided it; the line goes when that is no longer so. An answer of another device that nobody took for 5 s is counted as not seen.
- A note stays until it was read, over a restart too, and is in the badge. So are answers that did not reach a host that is away: no card can tell of them. It says first what became of the answer, then which question. Of an answer of an earlier run it names the host alone: the device keeps no question text.
- A space that could not be read, the shown one included when its list keeps failing, is counted as not seen.
- An unconfirmed answer that was put away is counted as not seen, and its terminal, when it waits, is a notice again.
- Dismiss is about what was put away: another question of the same terminal, session or slot is there again.
- End screen: answered, delivered, decided elsewhere, problems, time, kinds asked 3 or more times. It stays until closed; answer keys are dead; Return only shows new questions.

## 8. Changed questions and failures
| Event | Screen |
|---|---|
| Front card changed, answered elsewhere, given back to its terminal, or ended without an answer | text stays, grey, choices gone, confirm row says which of these, such as "This question changed. Nothing was sent." Next (Return or tap, after 400 ms). A new version comes next as its own card, behind a card that came back after it (section 4) |
| `Changed` / `Replaced` after sending | next card, "You answered Yes to an earlier version. Nothing was sent", changed parts named (`differences`) |
| `NotSent` / `Returned` | same question again, with the reason |
| `NotSent` / `Returned`, and the question is gone before its card was shown | a note |
| `Late` (no `received` in 5 s, its host away or not) / `Unknown` | next card, "Not delivered. It may still arrive." Open terminal only; answerable again only after a fresh read shows it open. Never resent |
| `Superseded` | no card; a note that it had no effect |
| Link lost, or return from background | card readable, choices off, "Checking" until re-read. Same version, digest and link: on after 400 ms. New link: void, then a fresh card |
| `hold_until_ms` within 5 min | "Returns to the terminal in 4 min" in the header |

## 9. QA identifiers and state
- Marks in qa_ax_ids.rs: `qa.deck.open`, `.close`, `.later`, `.undo`, `.evidence`, `.recommendation`, `.confirm`, `.next`, `.reply`, `.field`, `.send`, `.cancel`, `.terminal`, `.dismiss`, `.choice.1` to `.6`, `.option.1` to `.6`, `.ask.next`.
- `qa.state.deck`: `{open, class, position, total, card (id prefix), version, type, phase, armed, two_step, flags, painted_rows, total_rows, held, sending, received, problems, last_result, ignored}`.
- `phase`: `guard`, `ready`, `armed`, `typing`, `void`, `checking`, `end`. `last_result` uses the ledger's words. `ignored`: `stale`, `too_soon`, `nothing`, `incomplete`.
- `presses` counts mouse down/up only, so claimed answer buttons should not raise it. Swift tests confirm by `deck.last_result` and `deck.phase`.
- Must-pass tests: finger down on A, replace A by B, wait 500 ms, lift: no write (first show that plain `on_click` fails this). Also: held digit across two cards, digit held across close, change during the 2 s hold, background during the hold, late recommendation then Return.
- Journal per card, no question text: type, project hash, first paint, first scroll, press-down, input kind, lines painted of total, suggestion followed, two-step reason, undo, outcome times.
- Physical iPad only: digits with Japanese input on, conversion in the field, a resting thumb (GPUI tracks one touch per window, so it may block taps), the first tap after a fling (it only stops the scroll), diff scrolling.

## 10. Cut, and why
- One answer for several agents: same bytes in another folder can do something else; saves about 8 s by design 1's estimate.
- Three lanes and a folded suggestion: the owner asked for the suggestion on every card; two steps cover the dangerous ones.
- "Strongest reason against" and a second model pass: more reading and cost, benefit unproven here.
- Practice cards with wrong suggestions: need the owner's consent first.
- Own approval rules: the agent's "don't ask again" already settles a kind; the end screen shows candidates.
- Hold-to-confirm and swipe answers: slow, or easy to trigger by accident.
- Card list, search, running clock, left-hand setting: not needed for a first timed night; the setting also touches serial-merge settings UI.
- Fold proofs (moves, renames) and shell effect summaries: large, and a wrong one hides a line.