# Bell contract (C-BELL v1)

What the host program, the apps, the try-it page and the test runner share: identities, bytes that are hashed, signed or
sealed, pushes, the record, and the rules for accepting an answer. The HTTPS calls are in [bell-api.md](bell-api.md),
decisions and threats in [bell.md](bell.md), the comparison of a week in [bell-report.md](bell-report.md).

| Word | Meaning |
|---|---|
| **Origin** | the `yebisu-bell` process on the host where the agent runs. Only it decides whether a question is open, and only it applies an answer |
| **Hub** | the one `yebisu-bell` that holds the Apple push key, the paired devices and the phone-facing server. It is also the origin of its own agents |
| **Satellite** | an origin on another host; it dials the hub |
| **Device** | one paired iPhone, iPad or Apple Watch installation |
| **Question** | one waiting episode of one agent. Two identical prompts are two questions |
| **Press** | one answer of a person. Its copies and retries are the same press |

## Conventions

- Integers in framed bytes are unsigned big-endian. `*_ms` are milliseconds since 1970 on the clock of whoever wrote
  them; they and `seq` need 64 bits.
- In JSON, identifiers, hashes and Apple's push tokens are lower-case hex. All other binary values are base64url without
  padding.
- Public keys are P-256 points of 65 bytes (`04 || X || Y`). Signatures are ECDSA with SHA-256, 64 bytes `r || s`; `s`
  may be high or low.
- Unknown JSON fields are ignored. A `v` other than 1 is refused. A field is always present unless it is called
  optional; `null` means that there is nothing. An unknown word makes a card unusable; as the reason of an end it still
  means that the question ended.
- Text is hashed, signed and compared as the bytes that were sent. Nobody normalises it on the way.
- `crates/yebisu-bell-core/fixtures/vectors/*.json` hold test keys, framed bytes, signatures, sealed bytes and whole
  pushes for the layouts below, except pairing, elevation and enrolment.

**Untrusted text.** The origin cleans every text of an agent or a terminal: CR LF and CR become a line feed, a tab four
spaces, and each *hidden* character a visible `�`. Hidden are all control characters but the line feed, and:

```text
U+00AD 034F 061C 115F 1160 17B4 17B5 180B-180F 200B-200F 2028-202E 2060-206F 3164 FEFF FFA0 FFF0-FFFB
  13430-1343F 1BCA0-1BCA3 1D173-1D17A E0000-E0FFF
```

A receiver refuses a card or an answer that holds one. In a text of one line, every run of white space is one space, and
none stands at its ends. A text that is too long keeps two thirds from its start and one third from its end, with ` … `
between them.

## Identifiers

| Name | Bytes | Made by | Meaning |
|---|---|---|---|
| `host` | 32 | origin | SHA-256 of the origin's public identity key (65 bytes) |
| `epoch` | 16 | origin | random, new for every start of the origin process. Before its first question, all of the old epoch have ended |
| `question` | 16 | origin | random, new for every episode, never derived from content or used again |
| `device` | 16 | hub | random, at pairing |
| `push` | 16 | hub | random, one per push and device; as `apns-id` in the form 8-4-4-4-12 |
| `request` | 16 | device | random, one per press |
| `agent` | text | origin | opaque, at most 256 bytes, unique on its host only, stable while the terminal lives |

## Framed bytes

Everything hashed or signed is built the same way, so no two field lists share their bytes and no canonical JSON is
needed:

```text
framed(label, f1, f2, ...) = label || 00 || len32(f1) || f1 || len32(f2) || f2 ...
u8(x), u64(x)              = the big-endian integer as a field; u8 of a flag is 0 or 1
```

| Label | Fields | Used as |
|---|---|---|
| `yebisu-bell-card-v1` | the card, below | SHA-256: `digest` |
| `yebisu-bell-card-v1` | `question` | SHA-256 as base64url, first 32 characters: `apns-collapse-id` |
| `yebisu-bell-answer-v1` | the answer, below | signature, key of the level |
| `yebisu-bell-receipt-v1` | hub, device, SHA-256 of the `receipts` array from `[` to `]` as sent | signature, `everyday` |
| `yebisu-bell-session-v1` | hub, device, nonce | signature, `everyday`: start a session |
| `yebisu-bell-session-v1` | hub, device, nonce, `elevate` | signature, `presence`: type into terminals |
| `yebisu-bell-session-v1` | hub, device, nonce, `watch`, name, everyday point, seal point | signature, `presence`: pair this watch |
| `yebisu-bell-watch-v1` | hub, watch, u64(`sent_ms`) | signature, `everyday` of a watch: ask its iPhone for the questions |
| `yebisu-bell-pair-v1` | token, everyday point, presence point or empty, seal point, nonce | SHA-256: the six digits |
| `yebisu-bell-endorse-v1` | hub, new device, its everyday point, presence point or empty, seal point | signature, `presence` of a known device: vouch for the new one |
| `yebisu-bell-endorse-v1` | hub, everyday point, presence point or empty, seal point | SHA-256: the sixteen digits that people compare |
| `yebisu-bell-link-v1` | hub, satellite, nonce | signature, the satellite's identity key |

Identifiers, hashes, points, tokens and nonces (32 bytes) enter as raw bytes, words and names as UTF-8.

## The card

A card is the question as devices show it. The origin makes it once and every device gets the same one.

```json
{ "v": 1, "question": "01010101010101010101010101010101",
  "host": "4740ae6347b0172c01254ff55bae5aff5199f4446e7f6d643d40185b3f475145",
  "host_name": "pro-dev", "agent": "claude", "place": "yebisu", "kind": "approval",
  "title": "Bash", "body": "git push origin main", "body_cut": false, "asked_ms": 1798104297000,
  "parts": [ { "header": "", "text": "Allow this command?", "multi": false, "custom": false,
      "choices": [ { "id": "c1", "label": "Allow once", "effect": "allow", "need": "unlocked" },
                   { "id": "c2", "label": "Deny", "effect": "deny", "need": "locked" } ] } ],
  "reply": "unlocked", "evidence": "16f880284c51ff513ff5465f0082c75d9c7ebb186e65e98b4fa362534044846a",
  "expires_ms": 1798190697000, "digest": "5e06c1aa58eadd62bd808fe6c798da5f5f32d2e96753e39fa479355a73938aae" }
```

| Field | Rule |
|---|---|
| `host_name`, `agent`, `place` | one line, at most 64 bytes each; `place` is the workspace or folder |
| `kind` | `approval` (one tool call), `plan` (a plan to approve), `choice` (the agent's own question with options), `text` (it waits for free text) |
| `title`, `body` | one line of at most 96 bytes; at most 900 bytes |
| `body_cut` | true when `body` was shortened. Other shortened texts only show ` … `; the evidence has everything |
| `parts` | `approval` and `plan`: exactly 1. `choice` and `text`: 0 to 4; without parts only `reply` can answer |
| `header`, `text` | one line of at most 48 bytes; at most 360 bytes. A warning about a risky call is in `text` |
| `multi`, `custom` | several choices may be picked; the person may answer this part in their own words |
| `choices` | 0 to 8 per part. `id`: 1 to 8 ASCII letters or digits, unique on the card. `label`: one line of 1 to 96 bytes |
| `effect` | `allow`, `deny`, `pick`, `allow_more` (also writes a permission that outlives this question) |
| `need`, `reply` | the least trust an answer must prove; `reply` is `none` when the question as a whole takes no free text |
| `evidence` | SHA-256 of the complete command, diff, plan or question, cleaned, at most 512 KiB; read with `GET /v1/questions/{question}` |
| `asked_ms`, `expires_ms` | on the origin's clock; the expiry is later, by `policy.lifetime_minutes` (24 h unless set) |

The `body` of a `choice` lists the options as `1. label: description`, in the order of the choices. A card with
`reply: "none"`, no choices and no `custom` can be answered only at the terminal. The devices show it and say so.

```text
digest = SHA-256(framed("yebisu-bell-card-v1",
  question, host, host_name, agent, place, kind, title, body, u8(body_cut), u8(number of parts),
    for each part:   header, text, u8(multi), u8(custom), u8(number of choices),
      for each choice: id, label, effect, need
  reply, evidence, u64(asked_ms), u64(expires_ms)))
```

A device computes the digest itself and refuses a card that breaks a rule of this section. The digest in an answer
therefore proves what the person was shown.

## Trust levels

| Level | Meaning | Proved by |
|---|---|---|
| `locked` | someone holds the device; it may be locked | the `everyday` key |
| `unlocked` | the system let the press through only on an unlocked device, or the watch was on the wrist and unlocked | the `everyday` key, and the app vouches for the gate |
| `presence` | the person passed Face ID, Touch ID or the code for this one answer | the `presence` key |

A higher level satisfies a lower need. Each device makes its keys in its Secure Enclave, a new `seal` key for each hub,
and all of them different. `everyday` (`AfterFirstUnlockThisDeviceOnly`) signs answers of level `locked` and `unlocked`,
sessions and receipts. `presence` (`WhenUnlockedThisDeviceOnly` with user presence) signs answers of level `presence`,
elevations and the enrolment of a watch; a watch has none. `seal` (`AfterFirstUnlockThisDeviceOnly`) opens pushes.

The gate of `unlocked` is the system's `.authenticationRequired`, and wrist detection in the watch app. No key of its
own proves it ([bell.md](bell.md#why-these-choices)), so anything dangerous needs `presence`.

| Choice | Need |
|---|---|
| deny, keep planning, pick an option of an agent's own question | `locked` |
| allow one tool call, approve a plan | `policy.allow`: `unlocked`, or what the owner has set |
| free text (`reply`) | `unlocked`; `presence` when `policy.allow` is `presence` |
| own words for one part (`custom`) | the need of `reply`, and at least `unlocked`, also when `reply` is `none` |
| allow a call that matches a high-risk rule, of which any text was cut, or whose end can be out of sight | `presence` |
| `allow_more` | `presence`, offered in the open app only |

The end can be out of sight when `body` or the text of a part has more than 40 blanks in a row, more than 3 empty lines
in a row, or more than 30 lines. `U+2800` and the variation selectors `U+FE00-FE0F` are blanks, too. That row is for
calls, not for a plan: approving one only leaves plan mode, and every later call still asks. When a plan was cut, its
part says that the whole plan is in the app. `body_cut` with an `allow` that needs less than `presence` is therefore
valid only for `plan`.

A device never puts an `allow` on the first button, because a double tap on the watch runs that one. It asks for
`presence` only in the open app, and to allow something only after the complete evidence was loaded and matched its
hash. An envelope claims the least level that its answer needs.

## Answer

```json
{ "v": 1, "device": "82caed2779b88165098ef5fe6280e546", "level": "locked", "question": "01010101010101010101010101010101",
  "host": "4740ae6347b0172c01254ff55bae5aff5199f4446e7f6d643d40185b3f475145",
  "digest": "5e06c1aa58eadd62bd808fe6c798da5f5f32d2e96753e39fa479355a73938aae",
  "answers": [ { "choices": ["c2"], "text": null } ], "reply": null,
  "request": "01010101010101010101010101010101", "sent_ms": 1798104301000, "surface": "notice",
  "signature": "HQ7h1KTX6YZt79vcGGnKjq3PVEvejJHG2pKIfoQp0AS7KF0xuZQ7pauNZNO-EbWmSNnf7d4_W8B4NqGHKFH25g" }
```

```text
signature over framed("yebisu-bell-answer-v1", host, device, level, question, digest,
  u8(number of answers), for each: u8(number of choices), choice ids..., u8(has text), text,
  u8(has reply), reply, request, u64(sent_ms), surface)
```

- Either `answers` has one entry per part, or `answers` is empty and `reply` holds free text.
- An entry has at least one choice or a `text`; more than one of them together only when the part is `multi`. No choice
  twice; `text` only when the part is `custom`.
- `text` and `reply`: 1 to 2,000 bytes, not blank, no hidden character. The host does not repair them: the app composes
  them (NFC) and takes hidden characters out, joiners of emoji included, before it signs. An absent text is signed as an
  empty field.
- `surface` is where the press was handled: `notice`, `activity`, `app`, `watch_app` (in form 1 to 16 of `a–z_`). iOS
  does not say whether a press under a mirrored notice came from the phone or the watch, so `notice` covers both.
- Whoever carries the envelope cannot change it or use it for another question, host or device.

| `kind` | A choice | `reply` |
|---|---|---|
| `approval` | `allow`: this one call runs. `deny`: it does not, and the agent goes on | refused, with these words as the reason |
| `plan` | `allow`: plan mode ends and every later call asks. `deny`: keep planning | keep planning, with these words |
| `choice` | the picked options, with the own words of a `custom` part | the own words to a single question |
| `text` | – | the text |

### How the origin decides

1. One owner task handles answers one after another. Shape, limits and `v` are right. Otherwise `malformed`.
2. The press (`device`, `request`, the same signed bytes) was decided before: the same result again, or the result of its
   first copy as soon as there is one, even when the device was revoked since. The hub tells a revoked device nothing.
3. The device is paired and not revoked, and the signature matches its key for `level`. Otherwise `unauthorized`. The same
   `request` with other signed bytes is `malformed`.
4. The question exists in this epoch and is open. Otherwise `closed` with the reason.
5. `host` and `digest` are those of the open question. Otherwise `changed`.
6. The answer fits the card. Otherwise `not_offered`, or `needs_more_trust` when only the level is too low.
7. The question takes no other answer from here on, and the commit is on disk. Only then is the answer handed to the
   agent, once, over the channel that belongs to this question alone. Right before that, after every wait, the origin and
   the channel look once more whether the device still has its right with the same keys. If not, the agent gets nothing
   and the result is `unknown`.
8. The result is recorded and never retried by the program.

| `result` | Meaning | The question |
|---|---|---|
| `applied` | the agent itself was seen to have taken this answer | closed, `answered` |
| `started` | a device allowed a call, and the agent was seen beginning exactly this call afterwards. It says who had allowed it only when the call has ended. Devices show it like `applied` | closed, `answered` |
| `lost` | the agent certainly did not take this answer: somebody at the terminal was faster, or the agent had already stopped listening for one | closed, `answered_at_terminal` |
| `unknown` | none of these was seen within 5 s, the commit could not be recorded in time, or the device was removed before the agent got the answer; look at the terminal | closed, `withdrawn` |
| `closed` | too late. `detail` is `answered` (also while another press is handed over), `answered_at_terminal` (somebody decided there, or the agent went on by itself), `expired`, `withdrawn` (the agent is gone, or a change may have been missed) or `unknown_question` | closed before |
| `changed`, `not_offered`, `needs_more_trust` | see above | stays open |
| `unauthorized`, `malformed` | see above; not remembered, so a stranger cannot use up a number | stays open |
| `host_unreachable` | the hub does not know this host or cannot reach it, or the origin did not begin to decide within 10 s. The answer was not and will not be applied | stays open |

A result is final for its press: a new try needs a new `request`. As JSON a result is
`{"result":"closed","detail":"expired"}`, with `detail` only for `closed`. Presses are remembered over a restart, the
newest 4,096. Time never makes an answer acceptable: `sent_ms` is recorded, not trusted, and expiry uses the
origin's own clock, which never goes back and counts the time that the host slept.

### Channels to an agent

| Source | Channel | Proof of `applied` |
|---|---|---|
| `claude_hook` | the output of the one hook process that Claude Code started for this permission request | the session's transcript names a hook with this decision as the source of the call's decision, or `PostToolUse` follows a decision nobody else could have made |
| `codex` | the response to one server request on one connection to the Codex app server | `serverRequest/resolved` for that request, and what follows agrees: the call ran or was declined, or the thread's file has these answers |
| `herdr` | none; its questions can be answered at the terminal only | – |

- That the channel took the bytes proves nothing: Claude Code reads the output of a hook that has lost, too.
- Claude Code writes down that a call starts at once, and who decided it only when the call has ended. So an allowed call
  that was seen starting and does not end within about a second is `started`. Its `resumed` line follows at once and
  `proved` when the call has ended; `proved` changes no reply. The sign has to be the agent's own record of the start of
  exactly this call, written after the answer left. A subagent's call leaves none, so its answer is `applied` when it
  ends within the 5 s, and else `unknown`. So is one of two equal calls that a session has open at the same time, as long
  as nothing tells them apart. That a plan or a question goes on does not show with which answer; they are
  never `started`.
- A question belongs to a request, never to a terminal. One agent may have several open at once.
- A source offers only what it can express for its agent. If an accepted answer cannot be expressed, it is `unknown`.
- **Claude Code** draws its dialog beside the waiting hook and takes the first answer. The hook prints one line once and
  exits at once with 0, or exits without output. An allowed plan and answered questions repeat the input: every question
  under its full text with a non-empty answer, a plan with `setMode` `default`. `claude -p` is never held.
- A question of Claude Code ends without a device when the hook process is stopped, when the transcript shows that the
  call has started or was decided, on `PostToolUse`, `PostToolUseFailure`, `Stop`, `SubagentStop`, `Interrupt` or
  `SessionEnd`, and when the agent's process is gone. The last two are `withdrawn`, the others `answered_at_terminal`.
  `UserPromptSubmit` ends no question about a call: the dialog can still be open.
  Of equal calls that wait side by side, the start or refusal of one ends the question that the order says was about it:
  a question is about a call that was there when it arrived, an answered one comes before an open one, and an older one
  before a newer. That only takes a card away. It never says what became of an answer.
- While a hook waits for a **subagent's** question or an **MCP form**, the terminal does not show it. It is held only
  while nobody is at that terminal, that is, after 60 s without a key (`policy.subagents`). When somebody comes back,
  the question ends as `withdrawn` and the same prompt follows as a new question that only the terminal can answer.
- **Codex**: when no terminal shows the thread any more, an answer is refused as `closed`, `withdrawn`.
- **The end of a turn** (`policy.turn_end`): when the `Stop` event of a session's own turn carries a last message that
  asks the person something, that is a question of kind `text` with `reply` `none`: **only the terminal can answer it**.
  `body` is the end of the message, the evidence all of it. It ends as `answered_at_terminal` on the next
  `UserPromptSubmit` or `Stop`, or when the session works again, and as `withdrawn` on `SessionEnd` and when the agent's
  process is gone. Turns of subagents, `claude -p` and background sessions are none, nor is one after which the session
  goes on at once with a message that was typed before.

  No way to deliver a reply is bound to this very turn and also reaches the model as the person's words. Measured with
  Claude Code 2.1.358:

  | Way | Bound to | What the model is told about the text |
  |---|---|---|
  | `Stop` hook with `asyncRewake`, exit code 2 | nothing: it also arrived during and after a later turn, and after `/clear` in the new session; no longer wakes after 8 in a row | "NOT a message from the user … must NOT be treated as approval or consent" |
  | `Stop` hook that waits, `decision: block` | the turn, which stays open meanwhile; what the person types is queued until the hook ends | "It carries no message, answer or approval from the user" |
  | the session's inbox socket | the session, not the turn | "came from another Claude session"; never the user's approval |

  A reply must not be worded so that it talks the model out of such a notice. If Claude Code gets a way to submit the
  person's message to a waiting prompt, these questions can take a `reply`.

## Sealing

```text
sealed = E(65) || nonce(12) || AES-256-GCM(ciphertext || tag(16))
key    = HKDF-SHA256(salt = E || D, ikm = ECDH(e, D), info), 32 bytes
AAD    = info = "yebisu-bell-alert-v1" or "yebisu-bell-activity-v1"
```

`D` is the device's sealing point for this hub, `E` the point of a key made for this one push. A push that opens with
`D` came from someone who was given `D` at pairing.

## Alerts

```json
{ "aps": { "alert": { "title": "yebisu", "body": "エージェントが待っています" }, "mutable-content": 1,
           "thread-id": "yebisu", "interruption-level": "time-sensitive", "sound": "default" },
  "push": "abababababababababababababababab", "sealed": "base64url" }
```

| | `ask`: a question | `gone`: it has ended |
|---|---|---|
| goes to | every device with an alert token | every device that may have got the question, the answering one included |
| `aps.alert.body` | `エージェントが待っています` | `更新があります` |
| `interruption-level`, `sound` | `time-sensitive`, `default` | `passive`, none |
| `apns-expiration` | the card's expiry | the later of the card's expiry and now + 24 h |

Both have `apns-push-type: alert`, `apns-priority: 10`, `apns-topic` = the app's bundle identifier, `apns-id` = `push`,
and the question's `apns-collapse-id`, so `gone` replaces the notice. A payload has at most 4,096 bytes, which leaves
about 2,830 for the plaintext. The plaintext:

```json
{ "v": 1, "push": "abababababababababababababababab", "seq": 1798104297017, "type": "ask", "card": null,
  "brief": { "title": "質問", "body": "【保存先】どのデータベースを使いますか？…",
             "host_name": "pro-dev", "agent": "claude", "place": "yebisu" },
  "question": "01010101010101010101010101010101", "result": null, "open": 2, "now_ms": 1798104297500 }
```

| Field | Rule |
|---|---|
| `seq` | counts up per device over alerts and activities alike. It starts at the hub's clock in milliseconds, so it keeps rising over a restart |
| `card`, `brief` | `ask` has exactly one of them: the card, or a `brief` when the card does not fit. `gone` never has a card, and a `brief` while the hub still has the card. `brief` is left out when there is none |
| `brief` | names and title as on the card. `body`: the text of every part, each on a new line and behind `【header】` when there are several, then the start of the card's body; it ends in `…` when more follows |
| `result` | `null` for `ask`; for `gone` the reason, a word of `closed` |
| `open` | questions that wait now on all hosts, this one included |

What a device does with an alert. Apple may deliver it late, twice, in another order or never, so a shown notice can
always be outdated, and only the origin's decision protects against a late press.

1. It begins the receipt (`received`) before anything else.
2. It opens `sealed` with the key of each hub. The outer `push` must equal the sealed one.
3. If that fails, it shows the text of `aps` under `bell.cover` and reports `opened: false`.
4. For one question the highest `seq` counts; an older push changes nothing. A newer `ask` opens a question again,
   unless the host itself has said that it ended (the result of an answer, or `recent`).
5. Apple keeps only the newest push for a phone without network. When `open` of the push with the highest `seq` is above
   the number of open questions it knows, the device loads `GET /v1/state`.
6. For a `brief` it loads the card and checks it like any other.

What the hub sends:

- While somebody is at the terminal, a question waits `policy.present_delay_seconds` before it is pushed. Only the
  source of Claude Code can tell; the others' questions are pushed at once. If it ends
  first, nothing is sent (`attempt` 0, `skipped`, `closed`).
- About one question, one push at a time goes to one device, in at most 3 attempts within 10 s. While the question is
  open and none got through, new pushes with new numbers follow after 15, 30, 60, 60 ... seconds. When no connection to
  Apple could be opened at all, the hub looks for one every 1 to 5 s, without a line, and they follow as soon as there is.
- A question that only the terminal can answer, and that comes within 5 s after one of the same agent and place was
  withdrawn, is not pushed as an alert (`attempt` 0, `skipped`, `replaces`); it changes the state and the Live Activity.
  A notice of the host itself with other words than the one before is pushed: that nothing can be delivered any more
  must not pass for the earlier news that the disk is nearly full.
- A source can withdraw a question although its agent waits on, and tell it again under another number: closing any Codex
  terminal does that to every open question of Codex on the host, up to twice. It then says which question it repeats.
  Every device that was alerted for that one, or for those before it, gets the `ask` `passive` and without `sound`, and
  none at all (`replaces`) while only the terminal can answer. So a question alerts a device once, however often it comes
  back. A device shows every `ask` as loud as its `aps` says.
- **A removed device** gets no more news: whatever is under way to it, the Live Activity included, is called back. Each
  notice of this run that it may have is then replaced once, after everything that had left before, by a `gone` with the
  same `apns-collapse-id`, `result` `withdrawn`, `open` 0 and no `brief`; it expires like any `gone`. A phone that was
  switched off so gets that from Apple and not the question. Its activity gets an `end` without a card, without hosts
  and with zeros. These pushes get the usual attempts and no later ones.
- After a restart of the hub, the notices of its own earlier questions are not replaced; a press on one gets
  `unknown_question`. Questions of satellites that are still open are pushed again.

The extension picks one of these categories, all registered when the app starts:

| Category | Actions, in this order | For |
|---|---|---|
| `bell.approve` | reply, allow, deny | `approval`, `plan` when `allow` needs `unlocked` |
| `bell.approve.locked` | reply, allow, deny | the same when `allow` needs `locked` |
| `bell.deny` | reply, open, deny | `approval`, `plan` when `allow` needs `presence` or `deny` is the only choice |
| `bell.pick2`, `bell.pick3`, `bell.pick4` | reply, `1`, `2`, ... | `choice` with one part, a single pick and 2 to 4 choices that need `locked`; the body lists them by these numbers |
| `bell.approve.noreply`, and so on for the six above | open in place of the first reply (`bell.deny.noreply`: open, deny) | the same when the card takes no words, or only with `presence` |
| `bell.text` | reply | `text` |
| `bell.open` | open | everything else, every `brief`, and a `choice` whose own text uses the buttons' numbers for something else |
| `bell.gone`, `bell.cover` | none | ended; could not be opened |

Reply always carries `.authenticationRequired`, and allow does except under `.locked`. Deny is destructive, open runs in
the foreground. The part's text stands before the body, because it carries the warning. Every category sets a Japanese
`hiddenPreviewsBodyPlaceholder`, and all but `bell.cover` report when the notice is cleared.

## Live Activity

One activity per device shows the whole fleet. It is an overview and not the way a question arrives: iOS limits how
often one starts and changes, and its buttons need an unlock.

```json
{ "aps": { "timestamp": 1798104297, "event": "start",
    "attributes-type": "FleetAttributes", "attributes": { "hub": "4740ae63" }, "stale-date": 1798105197,
    "content-state": { "seq": 1798104297018, "waiting": 1, "working": 3, "finished": 2, "sealed": "base64url" },
    "relevance-score": 100, "input-push-token": 1, "alert": { "title": "yebisu", "body": "エージェントが待っています" } } }
```

| `event` | Differences | `apns-expiration` |
|---|---|---|
| `start` | as above; `hub` is the first 8 digits of its identifier; the alert has no sound | now + 15 min |
| `update` | without `attributes-type`, `attributes`, `input-push-token` and `alert` | now + 15 min |
| `end` | also without `stale-date` and `relevance-score`; `dismissal-date` in the past removes it at once | now + 8 h |

`apns-push-type` is `liveactivity`, `apns-topic` the bundle identifier with `.push-type.liveactivity`; there is no
collapse identifier. `apns-priority` is 10 for `start`, `end` and an update after a question opened or ended, and 5 for
other updates. `stale-date` is the earlier of now + 15 min and the expiry of the question shown. `relevance-score` is
100 while an agent waits, else 0. The plaintext of `sealed`:

```json
{ "v": 1, "card": null,
  "hosts": [ { "name": "pro-dev", "waiting": 1, "working": 3, "finished": 2, "reachable": true } ],
  "more_hosts": 1, "now_ms": 1798104297500 }
```

- `card` is the question that has waited longest; a `brief` stands in as in an alert, and then `card` is `null`.
  `hosts`: at most 8, those with a waiting agent first. `more_hosts`: hosts left out, absent when 0. Hosts are left out
  before the card is.
- A question never directly takes the place of another. An update with `card: null` comes first, and the next question
  at least 1.2 s after it. The app also ignores a press within one second after the activity changed to another
  question.
- `start` goes out only beside the alert of a new question, at most once in 7 hours. An activity older than that is
  ended and replaced with the next question. Besides that, `end` goes only to a device that was removed. Updates never carry an alert.
- Updates go out 250 ms after a question opened or ended, else at most every 10 s. While an agent waits or works, one
  follows every 10 minutes at the latest. When none does, the activity becomes stale.
- A device shows no buttons on a stale activity, for a question it knows to have ended, or when `sealed` does not open;
  then it shows the numbers alone. It lets a person allow only what the activity shows in full.

## Receipts

```json
{ "v": 1, "device": "82caed2779b88165098ef5fe6280e546",
  "receipts": [ { "push": "abababababababababababababababab", "question": "01010101010101010101010101010101",
                  "event": "received", "at_ms": 1798104298900, "opened": true, "surface": "extension" } ],
  "clock": { "sent_ms": 1798104300000, "hub_ms": 1798104298520, "round_trip_ms": 41 },
  "signature": "base64url" }
```

| `event` | Meaning | `surface` |
|---|---|---|
| `received` | the notification extension ran | `extension` |
| `shown` | the app displayed the card | `app`, `watch_app` |
| `pressed` | the person answered | `app`, `watch_app` |
| `cleared` | the notice was removed | `app` |

- `question` is `null` when the push did not open. A question the device knows only from `GET /v1/state` has no push
  number and gets no receipt.
- A device begins the `received` receipt before it opens the push, and sends it when `opened` is known, or after 60
  seconds as not opened. It keeps receipts until the hub has acknowledged them.
- Receipts are idempotent by (`device`, `push`, `event`); the first one counts. A batch has at most 256.
- `clock` is one comparison made just before: the request left at `sent_ms`, the reply said `hub_ms` and was there after
  `round_trip_ms`. The hub's time is the device's plus `hub_ms - (sent_ms + round_trip_ms / 2)`, with an error of half
  the round trip. Only TLS protects `clock`; the signature does not cover it.

## The host record

`record/YYYY-MM.jsonl` (month in UTC) only grows. It has one JSON object per line of at most 16 KiB, and each line is
synced before the effect it describes. Question text, answers, evidence, tokens and keys are never in it. Every line has
`seq` (from 1, over all files, without a hole), `at_ms` (wall clock), `mono_ms` (monotonic clock), `epoch`, `event` and
the fields of its event. `?`: may be `null`.

| `event` | Fields | Written when |
|---|---|---|
| `start` | `host`, `version` | a run begins. With a `[trial]` section the version ends in `+trial` |
| `stop` | – | it ends in order |
| `gap` | `source` | changes of one source may have been missed and its questions were withdrawn, for `herdr` also those of one server that cannot be understood any more; `sources`: of all sources; `record`: lines could not be written |
| `wait` | `question`, `host`, `agent`, `source`, `kind`, `answerable`, `seen_ms`, `expires_ms`, `held_ms` (optional) | an agent started waiting. `agent` is the name on the card. `source`: `claude_hook`, `codex`, `herdr`, or `ask_test` for `ask-test`. `answerable` is false when only the terminal can answer. `seen_ms`, when the source first saw it, is on the wall clock of `host`. `held_ms`: somebody was at the terminal, so the devices were to be told this much later; left out when zero |
| `push_sent` | `push`, `purpose` (`ask`, `gone`, `activity`), `question`?, `device`, `attempt` | before each attempt, from 1; a push waits at most 1 s for this line. `attempt` 0: nothing left the hub, and `push_result` says why. `question` is `null` for an activity that shows none |
| `push_result` | `push`, `device`, `attempt`, `status`, `reason`?, `took_ms` | after it |
| `answer_received` | `question`, `device`, `request`, `level`, `surface`, `sent_ms` | a press of a paired device arrived |
| `committed` | `question`, `device`, `request`, `content` | the answer was accepted; on disk before the hand-over |
| `handed_over` | `question`, `request`, `result` (`applied`, `started`, `lost`, `unknown`) | the hand-over ended |
| `proved` | `question`, `request`, `result` (`applied`, `lost`) | the agent has said who had allowed a call whose hand-over ended as `started`. Missing when it never did, and after a restart in between |
| `answer_decided` | `question`, `device`, `request`, `content`, `outcome` | the result is known. `outcome` is a result as JSON; `content` is the SHA-256 of the signed bytes |
| `resolved` | `question`, `by`, `reason` | the wait ended. `by` and `reason`: `device` `answered`, `terminal` `answered_at_terminal`, `expiry` `expired`, `agent_gone` `withdrawn`. The last also stands for a question that the program gave up: at a `gap`, a `stop` or a restart; the lines around it say which. `no_room`: 256 were open. With `expired` it had been shown and gave its place to a newer one, with `withdrawn` it was never shown |
| `resumed` | `question`, `seen_ms` | the agent was seen working again, at `seen_ms` on the wall clock of its host. The line can come later, after those about the result |
| `receipt` | `push`, `question`?, `device`, `seen` (the receipt's `event`), `device_ms`, `offset_ms`, `error_ms`, `opened`, `surface` | a receipt arrived for the first time |
| `device_paired` | `device`, `kind` (`phone`, `tablet`, `watch`), `by` (optional) | before the device learns of it. On a satellite: when its answers begin to count there after the host had joined; `by` is the device that vouched for it |
| `device_revoked` | `device` | a device lost its rights; one line for each. Its identifier never counts again. On a full disk the line comes later, see "Removals" below |
| `link_up`, `link_down` | `host` | a satellite connected or went away. A replaced connection writes both |
| `refused_unsigned` | `count` | at most once an hour, and before `stop`: envelopes since the last such line that were `unauthorized` or `malformed`. They have no line of their own |

| `status` | Meaning | `reason`; Apple's word is `httpNNN` when it gave none |
|---|---|---|
| `accepted` | Apple took it, which does not mean that it arrived | `null` |
| `gone` | the token is dead | Apple's word; `attempt` 0: `no_token` (the device never registered one), `token_gone` |
| `limited` | too many pushes | Apple's word; `attempt` 0: `queue_full` |
| `rejected` | refused for another cause | Apple's word, or `payload`, `size`, `key`, `request`; `attempt` 0: `no_key` (the hub has no push key) |
| `unreachable` | no answer from Apple | certainly not arrived: `tcp`, `dns`, `tls`, `http2`, `busy`. Perhaps arrived: `closed`. Either: `timeout` |
| `skipped` | called back or never sent | `closed` (the question had ended); `attempt` 0 also `replaces` (see [Alerts](#alerts)) |

**A disk that is full.** Without its `wait` line no question is shown and without its `committed` line no answer is
handed over, so a full disk would look like a quiet phone. A file of 1 MiB, `record/reserve`, is given back to the system
when nothing else is left, which is room for some thousand lines. Lines of satellites are not written any more below 16
MiB; they stay there and come later. When the reserve is in use, and again when it is used up, the origin tells the
devices once with a card of its own: agent `yebisu-bell`, `kind` `text`, no answer. It is the only card that may be shown
before its `wait` line is written, which has the source `ask_test`, so the report leaves it out. It ends as soon as there
is room again. No agent asks and no terminal waits there, so the devices name it a notice of the host and do not send
anybody to a terminal.

**Removals.** A device loses every right in memory first, and then `devices.json` without it, `removed.json` with its
identifier and the line `device_revoked` are written. Any one of the three is enough for the next start, which leaves out
whoever one of them calls removed, and the watches of such a phone. Until all are on disk the removal is unfinished: the
program tries again every 3 s, a later run goes on with what is missing, and `yebisu-bell status` names the device and
ends with 1. `lasts` is false there as long as none of the three could be written; only then a restart would give the
device its rights back.

A new run first ends what an earlier one left open: a `committed` without a result gets `handed_over` and
`answer_decided` with `unknown`, and every open `wait` its `resolved`. All attempts of a push carry the same number. A
token that Apple calls bad is tried once in Apple's other environment, as one more attempt. Every paired phone and
tablet without an alert token gets an `attempt` 0 with `no_token` for each question.

Each origin writes the lines about its own questions and answers, and the hub those about pushes, receipts, devices,
links and `refused_unsigned`. For a question of a satellite the hub also writes `wait`, `resolved`, `resumed` and
`proved` into its own record, with the same `question` and the satellite's `host`, and one `answer_received` and one
`answer_decided` for each press. It writes both for a press on one of its own questions, too, when the press never
reached its origin.

## The watch

A watch has no way of its own to the hub. It reads and answers through its iPhone, over WatchConnectivity, and both apps
are this project's.

- To read, the watch app sends its device identifier, its time `sent_ms` and a signature of its `everyday` key over
  `framed("yebisu-bell-watch-v1", hub, watch, u64(sent_ms))`, new for every request.
- The hub tells every phone which of the watches that it enrolled are still paired, and their keys: `watches` in
  `GET /v1/state`. When one is enrolled or removed, `rev` changes, so a poll that waits ends at once.
- The phone shows its questions only to a watch on that list whose signature is right and at most 2 minutes old. What the
  hub said counts for 40 seconds, and only until the next push, because pushes bring new questions without a word about
  watches. Before the hub has said anything, or when it does not say `watches`, the phone shows the watch nothing.
- A watch that is not on the list is told so. It then removes the questions it shows and says how to enrol it. So a
  removed watch loses them at its next contact with its phone: its app asks when it is opened and then every 10 seconds.
- **Not in our hands:** iOS itself mirrors the notices of the iPhone to the watch that is paired with it in Apple's Watch
  app, enrolled here or not. A button pressed there runs in the iPhone app and counts as the iPhone's. Only unpairing
  the watch there, or removing the iPhone as well, ends that.

## Hub and satellites

- A satellite dials `GET /v1/link` over the pinned TLS of [bell-api.md](bell-api.md); the messages are in
  [bell-link.md](bell-link.md). The hub sends a nonce that it accepts once, and the satellite signs it with its identity
  key. The hub checks that the key hashes to the host identifier and that the owner has approved this host.
- The satellite repeats every check of an answer against the public keys of the devices. It got them when the owner
  approved the link, and it hears of a revocation at once, or before the next answer if it was away. The hub alone
  cannot give a device a right there: one that is paired later must be accepted on the satellite, be vouched for by an
  accepted device with its `presence` key, or be the watch of an accepted phone.
- After every connect the satellite sends a snapshot: its name, epoch, open cards and agents. It replaces everything the
  hub knew; a question that is missing from it ended as `withdrawn`. Then follow the events `asked` (the card, and the
  question that it repeats), `closed` (question, reason, the press that closed it and whether that press was `started`)
  and `agents` (the complete list), in order and counted. A gap closes the link, and it starts again with a snapshot.
  The lines for the hub's record travel beside them.
- A host speaks for itself only. A card with another `host`, a card that breaks a rule, or a question number of another
  host ends the link.
- Envelopes are passed on unopened. `host_unreachable` is reported only when the envelope certainly did not leave. When
  the link breaks after that, the hub asks the satellite once more over a new connection while the person still waits;
  without one the result is `unknown`.
- The hub remembers every result that a satellite gave to a press, `unauthorized` too: the same press gets it again, and
  its number is used up. A device that was let in meanwhile answers with a new press.
- While a link is down, its host is shown with `reachable: false` and its questions stay visible. Nothing is queued: an
  answer that cannot be decided now is refused now. When the owner unlinks a host, its questions end as `withdrawn`.

## Limits

An origin has at most 256 open questions and shows 256 agents. When all places are taken, a new question gets that of
the oldest one that only its terminal can answer, ended turns first; `yebisu-bell status` counts them. A hub has at most 32 hosts and 32 devices. An origin
keeps the reasons of its last 1,024 ended questions, after which they are `unknown_question`, and 32 MiB of evidence, of
which the oldest goes first. The hub recognises the repetition of its last 16,384 receipts.
