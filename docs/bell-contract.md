# Bell contract (C-BELL v1)

This document freezes what the host program, the phone app, the watch app, the
notification extension, the try-it page and the test runner share: identities,
bytes that are signed or sealed, JSON shapes, and the rules for accepting an
answer. The decision and its privacy consequences are in [bell.md](bell.md).

Words used here:

- **Origin**: the `yebisu-bell` process on the host where the agent runs. Only
  the origin decides whether a question is open and only it applies an answer.
- **Hub**: the `yebisu-bell` process that holds the Apple push key, the paired
  devices and the phone-facing server. A hub is also the origin for its own
  agents. Other hosts are **satellites**: origins that dial out to the hub.
- **Device**: one paired iPhone, iPad or Apple Watch installation.
- **Question**: one waiting episode of one agent. Two identical prompts are two
  questions.

All integers in signed bytes are unsigned big-endian. All binary values in JSON
are base64url without padding, except identifiers, which are lower-case hex.
Unknown JSON fields are ignored; a `v` other than 1 is refused.

## Identifiers

| Name | Bytes | Made by | Meaning |
|---|---|---|---|
| `host` | 32 | origin | SHA-256 of the origin's identity public key (65-byte SEC1 point) |
| `epoch` | 16 | origin | Random, new for every start of the origin process |
| `question` | 16 | origin | Random, new for every episode, never derived from content |
| `device` | 16 | hub | Random, at pairing |
| `push` | 16 | hub | Random, one per push and device; also sent as `apns-id` |
| `request` | 16 | device | Random, one per press; retries of one press repeat it |

A question identifier is never reused. When an origin restarts, every question
of the old epoch is expired before the first new one is made.

## Framed bytes

Everything that is hashed or signed is built the same way, so three languages
can produce it without a canonical JSON:

```text
framed(label, f1, f2, ...) = label || 0x00 || len32(f1) || f1 || len32(f2) || f2 ...
u8(x), u32(x), u64(x)      = big-endian integer as a field
```

Labels: `yebisu-bell-card-v1`, `yebisu-bell-answer-v1`,
`yebisu-bell-receipt-v1`, `yebisu-bell-session-v1`, `yebisu-bell-link-v1`.

## The card

A card is the question as devices show it. It is made once by the origin, and
every device gets the same card. Text that does not fit is cut by the origin,
never by the hub or the device.

```json
{
  "v": 1,
  "question": "32 hex",
  "host": "64 hex",
  "host_name": "pro-dev",
  "agent": "claude",
  "place": "yebisu",
  "kind": "approval",
  "title": "Bash",
  "body": "git push origin main",
  "body_cut": false,
  "parts": [
    { "header": "", "text": "Allow this command?", "multi": false, "custom": false,
      "choices": [
        { "id": "c1", "label": "Allow once", "effect": "allow", "need": "unlocked" },
        { "id": "c2", "label": "Deny", "effect": "deny", "need": "locked" } ] }
  ],
  "reply": "unlocked",
  "evidence": "64 hex",
  "asked_ms": 1798104297000,
  "expires_ms": 1798190697000,
  "digest": "64 hex"
}
```

- `kind`: `approval` (a tool call), `choice` (the agent asked a question with
  options), `plan` (a plan to approve), `text` (the agent waits for free text).
- `parts`: 1 to 4. `approval` and `plan` have exactly one. `choices`: 0 to 8 per
  part. `custom`: the person may answer this part in their own words.
- `effect`: `allow`, `deny`, `pick`, `allow_more` (writes a permission that
  outlives this question).
- `need` and `reply`: the least trust an answer must prove (next section).
  `reply` is `none` when free text is not accepted for the question as a whole.
- `evidence`: SHA-256 of the complete evidence text (command, diff or plan).
  Devices load it with `GET /v1/questions/{question}` and check the hash.
- Limits after UTF-8 encoding: `title` 96 bytes, `body` 900, `text` 360,
  `label` 96, `header` 48, `host_name`, `agent`, `place` 64 each. Control,
  bidirectional and zero-width characters are replaced by a visible `�`.
  Shortened commands keep their start and their end.
- One alert carries about 2,830 bytes of plaintext. A card that does not fit is
  replaced in the push by a `brief` (title, start of the body, host, agent,
  place) under category `bell.open`, and the device loads the card.
- `body` of a `choice` lists the options with their descriptions.

```text
digest = SHA-256(framed("yebisu-bell-card-v1",
  question, host, host_name, agent, place, kind, title, body, u8(body_cut),
  u8(number of parts),
    for each part:   header, text, u8(multi), u8(custom), u8(number of choices),
      for each choice: id, label, effect, need
  reply, evidence, u64(asked_ms), u64(expires_ms)))
```

`question`, `host` and `evidence` enter as raw bytes. A device computes the
digest from the card it opened and refuses the card when it differs. The digest
in an answer therefore proves what the person was shown.

## Trust levels

| Level | Meaning | Proved by |
|---|---|---|
| `locked` | someone holds the device; it may be locked | the `everyday` key |
| `unlocked` | the system let the press through only after Face ID, Touch ID or the code, or the watch was on the wrist and unlocked | the `everyday` key, and the app vouches for the gate |
| `presence` | the person passed Face ID, Touch ID or the code for this one answer | the `presence` key |

A higher level satisfies a lower need. Every device makes its own P-256 keys in
its Secure Enclave. They cannot be exported.

| Key | Keychain class | Used for |
|---|---|---|
| `everyday` | `AfterFirstUnlockThisDeviceOnly` | answers of level `locked` and `unlocked`, sessions, receipts |
| `presence` | `WhenUnlockedThisDeviceOnly` with user presence; iPhone and iPad only | answers of level `presence`, typing into a terminal, enrolling a watch |

Why `unlocked` is vouched for and not a key of its own: a button pressed on the
watch under a mirrored notice runs in the iPhone app while the iPhone is locked
in a pocket. A key that needs an unlocked iPhone would refuse exactly that
press. The gate is instead the system's: iOS delivers an action marked
`.authenticationRequired` only from an unlocked device, and the watch app checks
wrist detection before it signs. Apple does not document whether an unlocked
watch passes that gate while its iPhone is locked; the first device check decides
it, and until then `policy.allow` stays adjustable. Whoever holds a locked phone cannot make the
app claim `unlocked`; a modified app could, which is why anything dangerous
needs `presence`.

Default needs. An origin's policy may raise them. It may lower `allow` to
`locked` only by an explicit setting of the owner:

| Choice | Need |
|---|---|
| deny, or keep planning | `locked` |
| pick an option of an agent's own question | `locked` |
| allow one tool call, approve a plan, free text | `unlocked` |
| allow a call that matches a high-risk rule, or whose text was cut | `presence` |
| `allow_more` | `presence`, never offered outside the app |

## Answer

```json
{
  "v": 1,
  "device": "32 hex",
  "level": "unlocked",
  "question": "32 hex",
  "host": "64 hex",
  "digest": "64 hex",
  "answers": [ { "choices": ["c1"], "text": null } ],
  "reply": null,
  "request": "32 hex",
  "sent_ms": 1798104301000,
  "surface": "notice",
  "signature": "base64url"
}
```

`surface` is where the press was handled: `notice`, `activity`, `app` or
`watch_app`. iOS does not say whether a press under a mirrored notice came from
the phone or the watch, so `notice` covers both.

Either `answers` has one entry per part, or `reply` holds free text and
`answers` is empty. Texts are NFC, at most 2,000 bytes, without control
characters other than a line feed.

```text
signature = ECDSA-P256-SHA256, 64 bytes r || s, with the key of `level`, over
  framed("yebisu-bell-answer-v1", host, device, level, question, digest,
    u8(number of answers), for each: u8(number of choices), choice ids..., u8(has text), text,
    u8(has reply), reply, request, u64(sent_ms), surface)
```

An absent text enters as an empty field. The envelope is complete in itself: it
may travel through the phone, the hub or any other carrier, and none of them can
change it or reuse it for another question, host or device.

### How the origin decides

One owner task per origin handles answers one after another:

1. Shape, limits and `v`. Otherwise `malformed`.
2. The device is paired and not revoked, and the signature matches its key for
   `level`. Otherwise `unauthorized`.
3. `request` was seen before: return the recorded result unchanged.
4. The question exists in this epoch and is `open`. Otherwise `closed` with the
   reason: `answered`, `answered_at_terminal`, `expired`, `withdrawn`,
   `unknown_question`.
5. `digest` equals the open question's digest. Otherwise `changed`.
6. The choices exist, fit `multi`, `custom` and `reply`, and `level` satisfies
   each `need`. Otherwise `not_offered` or `needs_more_trust`.
7. The question becomes `committing` and the record is on disk. Only then is the
   answer handed to the agent, once, over the channel that belongs to this
   question alone.
8. The result is recorded and never retried by the program. `applied` means the
   agent itself was seen to have taken this answer, `lost` that it took another
   one, and `unknown` that neither was seen in time. That the channel accepted
   the bytes proves nothing: in 1,020 measured races between the hook and the
   keyboard every write succeeded, and 729 of those answers had already lost.

Time never makes an answer acceptable: `sent_ms` is recorded, not trusted.
Expiry uses the origin's monotonic clock.

Result: `{"v":1,"request","question","result":"applied","detail":null,"now_ms"}`.
HTTP status is 200 for every decided answer, including refusals.

### Channels to an agent

| Channel | Binding | Proof of `applied` | Used for |
|---|---|---|---|
| `hook` | the waiting hook process of one Claude Code permission request | the session transcript names `hook` as the source of that call's decision, or `PostToolUse` follows a decision nobody else could have made | Claude Code |
| `codex` | one server request on one connection to the Codex app server | `serverRequest/resolved` for that request, and what follows agrees: the call ran or was declined, or the thread's file has these answers | Codex with its shared daemon |
| `screen` | re-read screen, then one key at a time | the question left the screen | everything else, off by default |

An agent may have several open questions at once: parallel tool calls each ask
their own. A question belongs to a request, never to a terminal.

A subagent's question is not drawn at the terminal while a hook waits for it.
The origin therefore holds such a request only while nobody is present at that
terminal, and releases it as soon as somebody is; the question then stays on the
devices as "answer at the terminal". The same holds for MCP forms. Requests of
headless runs (`claude -p`) are never held.

A question on a channel that cannot take an answer safely has `reply: "none"`
and no choices. The card then says so, and the app opens the terminal instead.

## Sealing

Alerts use the pinned fork's scheme (`sheprd_apns::seal`) without change:

```text
sealed = E(65) || nonce(12) || AES-256-GCM(ciphertext || tag)
key    = HKDF-SHA256(salt = E || D, ikm = ECDH(e, D), info)
AAD    = info
```

`D` is the device's sealing key for this hub. `info` is `yebisu-bell-alert-v1`
for alerts and `yebisu-bell-activity-v1` for Live Activities. The device gives
each hub a different `D`, so an alert that opens with that key came from someone
who was given it at pairing.

Plaintext of an alert: `{"v":1,"push":"32 hex","seq":17,"type":"ask"|"gone","card":{...}|null,"question":"32 hex","result":null|"answered"|...,"open":2,"now_ms":...}`.
`seq` counts up per device. A device ignores a `seq` older than the newest it
has handled for the same question, so reordered pushes cannot reopen it.

Apple can read: that yebisu sent something, its size and time, the topic, the
fixed text `yebisu` / `エージェントが待っています`, an opaque collapse
identifier, and the number of agents per state in a Live Activity.

```text
collapse id = base64url(SHA-256(framed("yebisu-bell-card-v1", question)))[0..32]
```

### Alert push

```json
{ "aps": { "alert": { "title": "yebisu", "body": "エージェントが待っています" },
           "mutable-content": 1, "thread-id": "yebisu",
           "interruption-level": "time-sensitive", "sound": "default" },
  "sealed": "base64url" }
```

Headers: `apns-push-type: alert`, `apns-priority: 10`, `apns-id: push`,
`apns-expiration` = the question's expiry, `apns-collapse-id` as above.
The whole payload is at most 4,096 bytes.

`gone` replaces the notice of a closed question: the same collapse identifier,
`interruption-level: passive`, no sound, no actions. Apple does not promise to
deliver or to replace anything, so a shown notice can always be outdated. Only
the origin's decision protects against a late press.

The extension opens the card, writes a receipt, sets title and body, and picks
one of the categories the app registered at launch. They are fixed, so a notice
never waits for a category to be registered:

| Category | Actions, in this order | For |
|---|---|---|
| `bell.approve` | reply, allow, deny | `approval`, `plan` when `allow` needs at most `unlocked` |
| `bell.deny` | reply, open, deny | `approval`, `plan` when `allow` needs `presence` |
| `bell.pick2` ... `bell.pick4` | reply, `1`, `2`, ... | one part, single choice, 2 to 4 choices; the body lists them by number |
| `bell.text` | reply | `text` |
| `bell.open` | open | everything else |
| `bell.gone`, `bell.cover` | none | closed; could not be opened |

Every category sets a Japanese `hiddenPreviewsBodyPlaceholder`, because a locked
phone may hide the text. A double tap on the watch runs the first action. The first action is therefore
never one that allows something. `allow` and the reply carry
`.authenticationRequired` when their need is `unlocked`.

### Live Activity

One activity per device shows the whole fleet.

```json
{ "aps": { "timestamp": 1798104297, "event": "update",
    "content-state": { "seq": 41, "waiting": 1, "working": 3, "finished": 2,
                       "sealed": "base64url" },
    "stale-date": 1798105197, "relevance-score": 100 } }
```

`attributes-type` is `FleetAttributes`, `attributes` is `{"hub":"8 hex"}`.
Plaintext of `sealed`: `{"v":1,"card":{...}|null,"hosts":[{"name","waiting","working","finished","reachable"}],"now_ms"}`,
with at most 8 hosts. When it cannot be opened, the numbers are shown without a
question. The activity is an overview, not the way a question arrives: the
system limits how often one may be started and updated, and its buttons work
only after an unlock. A start push must carry an alert, so an activity is
started by the app, or by a push only together with a question, and is replaced
before its eight hours end. A stale activity says so and shows no buttons.

## Phone-facing API

TLS 1.2 or later with the hub's own certificate authority, pinned by the
fingerprint from the pairing code. JSON bodies, at most 64 KiB in each
direction, except evidence and terminal screens (512 KiB).

| Call | Auth | Purpose |
|---|---|---|
| `GET /v1/ping` | none | `{"v":1,"hub","now_ms"}`; used to race addresses |
| `POST /v1/pair/claim` | token | `{"token","name","kind":"phone"\|"tablet"\|"watch","keys":{"everyday","presence"?},"seal"}` |
| `GET /v1/pair/claim/{claim}` | claim id | `waiting`, `approved` with `device`, `addresses`, `hosts`; `denied`; `expired` |
| `POST /v1/session/challenge`, `POST /v1/session` | signature | a bearer token for the calls below, 12 h, in memory |
| `POST /v1/answer` | the envelope itself | the answer above; no session, one round trip |
| `POST /v1/receipts` | signature over the batch | what the device saw and when |
| `PUT /v1/push` | bearer | the device's Apple tokens and its environment |
| `GET /v1/state?since=REV&wait=SECONDS` | bearer | open cards, agents of all hosts, recent results; long poll up to 25 s |
| `GET /v1/questions/{question}` | bearer | the card with its complete evidence |
| `GET /v1/questions/{question}/changes` | bearer | working-tree changes of the agent's folder, bounded |
| `GET /v1/agents/{agent}/screen?since=REV&wait=SECONDS` | bearer | the terminal as styled runs |
| `POST /v1/agents/{agent}/input` | bearer and a `presence` elevation | keys or text typed by the person in the app |
| `DELETE /v1/devices/self` | bearer | unpair this device |

Pairing: the hub prints a code
`https://ADDRESS:PORT/pair#t=TOKEN&fp=FINGERPRINT` as a QR code. The token lives
60 seconds and works once. The phone shows six digits derived from the token,
its key and a server nonce; the person confirms them at the hub. The watch is
enrolled by its paired iPhone (`POST /v1/devices/watch`): the iPhone sends the
watch's public keys in a request signed with the iPhone's `presence` key.

Revoking a device ends its sessions, its long polls and its push tokens at once,
and every later envelope of that device is `unauthorized`.

## Receipts and the host record

A device writes a receipt before it does anything else with a push:

```json
{ "push": "32 hex", "question": "32 hex", "event": "received", "at_ms": 0, "opened": true, "surface": "phone" }
```

`event`: `received` (the extension ran), `shown` (the app displayed the card),
`pressed` (the person answered), `cleared` (the notice was removed). A batch is
`{"v":1,"device","receipts":[...],"clock":{"sent_ms","hub_ms","round_trip_ms"},"signature"}`,
signed with the `everyday` key over
`framed("yebisu-bell-receipt-v1", hub, device, SHA-256(receipts JSON bytes as sent))`.
Receipts are kept on the device until the hub acknowledges them and are
idempotent by `(device, push, event)`.

The host record is an append-only file, one JSON object per line, synced before
the effect it describes. Each line has `seq`, `at_ms`, `mono_ms`, `epoch` and
`event`:

| `event` | Written when |
|---|---|
| `wait` | an agent started waiting; `source`, `detected_ms` |
| `push_sent`, `push_result` | per device and attempt; Apple's status and reason |
| `answer_received`, `answer_decided` | the envelope's identifiers and the result, never its text |
| `committed`, `applied`, `lost`, `unknown` | hand-over to the agent |
| `resolved` | the wait ended; `by`: device, terminal, expiry, agent gone |
| `resumed` | the agent was seen working again |
| `receipt` | a device receipt arrived, with the clock offset used |
| `device_paired`, `device_revoked`, `start`, `stop`, `gap` | lifecycle; `gap` when events may have been missed |

Question text, answers and evidence are never written to it. `yebisu-bell
report` matches every `wait` with every device's receipts and prints one row per
question and device: arrived, late (more than 10 seconds), twice, or never.

## Hub and satellites

A satellite dials the hub (`GET /v1/link`, WebSocket over the same pinned TLS)
and signs the hub's challenge with its identity key, `yebisu-bell-link-v1`. It
sends a full snapshot after every connect, then ordered events with a counter.
A gap closes the link and starts again with a snapshot. The hub forwards answer
envelopes unopened; the satellite repeats every check above against the device
keys it received when the owner approved the link.

When a link is down, its questions stay visible, marked unreachable, and an
answer returns `host_unreachable`. Nothing is queued: an answer that cannot be
decided now is refused now.
