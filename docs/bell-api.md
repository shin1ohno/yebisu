# Bell API (C-BELL v1, phone-facing)

How a device talks to the hub. Encodings, signed bytes, cards, answers and receipts:
[bell-contract.md](bell-contract.md).

## Connection

- HTTP/1.1 over TLS 1.2 or 1.3 at the addresses the hub gives out: `https://ADDRESS:PORT`, best first, at most 9. They
  are private, tailnet and `.local` addresses only. A device races them and remembers the one that worked. It follows no
  redirect.
- The hub has its own certificate authority. Its certificate chain is the server certificate, then the authority. A
  device accepts only a chain that ends in the authority whose DER certificate has the SHA-256 it pinned at pairing, and
  only a server certificate that names the address dialled.
- A device checks the `hub` in the answer to `GET /v1/ping`. *Session* means `Authorization: Bearer TOKEN`.
- Bodies are JSON objects of at most 64 KiB. A request may leave `v` out, except in answers and receipts. Replies are at
  most 64 KiB, or 1.2 MiB (1,258,291 bytes) for a question, its changes and a screen.

| Call | Needs | Purpose |
|---|---|---|
| `GET /v1/ping` | nothing | which hub, and its clock |
| `POST /v1/pair/claim` | token of a pairing code | ask to be paired |
| `GET /v1/pair/claim/{claim}` | the claim | has the person at the hub decided? |
| `POST /v1/session/challenge` | nothing | a nonce to sign |
| `POST /v1/session` | signature, `everyday` | start a session |
| `POST /v1/elevate` | session; signature, `presence` | let this session type into terminals |
| `POST /v1/devices/watch` | session; signature, `presence` | pair the owner's watch |
| `DELETE /v1/devices/self` | session | unpair this device and the watches it enrolled |
| `GET /v1/endorsements` | session | new devices that some hosts do not accept yet |
| `POST /v1/endorse` | session; signature, `presence` | vouch for one of them |
| `PUT /v1/push` | session | the device's Apple tokens |
| `POST /v1/answer` | the signed envelope | one answer, one round trip |
| `POST /v1/receipts` | the signed batch | what the device saw |
| `GET /v1/state` | session | open questions, agents, recent results |
| `GET /v1/questions/{question}` | session | an open question with its complete evidence |
| `GET /v1/questions/{question}/changes` | session | working-tree changes of the agent's folder |
| `GET /v1/agents/{agent}/screen` | session | the agent's terminal |
| `POST /v1/agents/{agent}/input` | session, elevated | keys or text of the person |

`DELETE /v1/devices/self`, `POST /v1/endorse`, `PUT /v1/push` and input answer `{"v":1,"now_ms":1798104300000}`; ping adds `hub`.

### Refusals

Every status but 200 has the body `{"v":1,"error":"word"}`; a head that breaks HTTP itself may get 400 or 431 without
it.

| Status | `error` | Meaning |
|---|---|---|
| 400 | `malformed` | not the JSON, version, query or limits of this call |
| 401 | `unauthorized` | no session, or it has ended; the device is not paired; a proof or batch does not verify |
| 403 | `needs_presence` | the session is not elevated, or the device has no `presence` key |
| 403, 410, 409 | `pairing_invalid`, `pairing_expired`, `pairing_used` | the token is not the one shown now; its minute is over; somebody has claimed it |
| 404 | `not_found` | no such path, claim, open question, agent or terminal (any more) |
| 408, 413 | `too_slow`, `too_large` | the body took longer than 10 s, or is larger than 64 KiB; the connection closes |
| 409 | `refused` | two hosts have an agent of this name; too many devices; a key that belongs to another device; typing at a linked host that does not accept this device |
| 409 | `repeated` | this session has sent an input with this `request` before |
| 409 | `unsupported` | the host cannot do this, for example type this text or open this terminal |
| 429 | `slow_down` | too many tries from this address; `Retry-After` has the seconds |
| 405, 500 | `not_allowed`, `internal` | another method; the hub's own fault |
| 502 | `terminal_unavailable`, `changes_unavailable`, `too_large` | the terminal server or Git failed; the reply would be too large |
| 503 | `host_unreachable`, `busy` | nothing was done; try again later |
| 504 | `undecided` | no result within 20 s, or the link to the host broke. It may still happen |

## Pairing

The hub shows `https://ADDRESS:PORT/pair#t=TOKEN&fp=FINGERPRINT` as a QR code: the token (32 bytes, base64url) works
once and for 60 seconds, the fingerprint (64 hex) is that of the authority. The device claims it:

```json
{ "token": "base64url", "name": "iPhone", "kind": "phone",
  "keys": { "everyday": "base64url", "presence": "base64url" }, "seal": "base64url" }
```

`kind` is `phone`, `tablet` or `watch`. A watch has no `presence`, and any other device without it is `malformed`. The
three keys differ. `name` is cut to 64 bytes. The
reply is `{"v":1,"claim":"base64url","code":"256274","nonce":"base64url","expires_ms":1798104420000}`.

`code` is `SHA-256(framed("yebisu-bell-pair-v1", token, everyday, presence or empty, seal, nonce))`: its first 4 bytes,
big-endian, modulo 1,000,000, as six digits with leading zeros. The device computes the digits itself and stops when
`code` differs: somebody in between has swapped a key. It shows them, and the person types them at the hub. Other digits
deny the pairing. Example: with the private keys 32 × `01`, 32 × `02` and 32 × `03`, the token 32 × `09` and the nonce
32 × `08`, the code is `256274`; for a watch without the second key it is `909282`. A claim waits 120 seconds for the
person. A second claim of the same token denies both. The device asks for the end about every 1.5 s:
`{"v":1,"state":"waiting"}`, `denied`, `expired`, or

```json
{ "v": 1, "state": "approved", "device": "82caed2779b88165098ef5fe6280e546",
  "hub": "4740ae6347b0172c01254ff55bae5aff5199f4446e7f6d643d40185b3f475145",
  "addresses": ["https://100.64.0.7:7444", "https://pro-dev.local:7444"],
  "hosts": [ { "host": "4740ae6347b0172c01254ff55bae5aff5199f4446e7f6d643d40185b3f475145", "name": "pro-dev" } ] }
```

The end of a claim can be asked for during 5 minutes. When the device was removed since, it is `denied`.

A device that pairs again with the same `everyday` key keeps its identifier. It registers its Apple tokens anew.

## Sessions

`POST /v1/session/challenge` with `{"device":"82caed2779b88165098ef5fe6280e546"}` gives a challenge for one signature:
`{"v":1,"challenge":"base64url","nonce":"base64url","expires_ms":1798104360000}`. It lasts 60 seconds and is used up by
the first try, right or wrong. An unknown device gets one that nothing can answer. The device signs the nonce for one
purpose ([Framed bytes](bell-contract.md#framed-bytes)) and sends `{"challenge":"base64url","signature":"base64url"}`:

| Call | Reply |
|---|---|
| `POST /v1/session` | `{"v":1,"token":"base64url","expires_ms":1798147500000,"addresses":["https://100.64.0.7:7444"]}` |
| `POST /v1/elevate` | `{"v":1,"until_ms":1798104600000,"now_ms":1798104300000}` |

A session lasts 12 hours, in the hub's memory only; after 401 the device signs in again. `addresses` replaces what it
knew. An elevation belongs to this one session and lasts 5 minutes. Time while the hub sleeps counts.

**Watch.** The iPhone sends the public keys of the watch, signed with its own `presence` key; `name` is signed as sent, and one of more than 64 bytes is `malformed`:
`{"name":"Apple Watch","keys":{"everyday":"base64url"},"seal":"base64url","challenge":"base64url","signature":"base64url"}`.
The reply is that of an approved claim without `state`, and `device` is the watch. From then on the watch signs in and
answers with its own key, over any carrier. Revoking a device ends its sessions and long polls at once, and
every later envelope of it is `unauthorized`. Of its pushes those that have not left are called back; each notice it may
have is replaced by an empty one, and its Live Activity ends ([Alerts](bell-contract.md#alerts)). An answer that was
accepted and has not reached the agent yet is dropped (`unknown`), and so is every text or key that has not been typed
yet. What is on its way to a linked host stops there, or `yebisu-bell revoke` names the host
([Devices](bell-link.md#devices)). The watches it enrolled go with it.

### Vouching for a new device

A host that is linked to the hub does not take the hub's word for a device that was paired after it had joined. A device
that it knows has to sign the new one's keys. `GET /v1/endorsements` lists the devices for which the word of the one that
asks would count, never itself, and none that it has signed already:

```json
{ "v": 1, "now_ms": 1798104300000, "devices": [ { "device": "82caed2779b88165098ef5fe6280e546", "name": "iPad",
    "kind": "tablet", "keys": { "everyday": "base64url", "presence": "base64url" }, "seal": "base64url",
    "paired_ms": 1798104200000, "hosts": ["mini"] } ] }
```

`presence` is missing for a watch. `hosts` names at most 16 hosts that wait and may be left out. 404 and 405 come from a
hub without this call: nobody waits. The watch of a phone that waits is not listed; it is accepted with the phone.

The app shows sixteen digits, and the person compares them with those on the new device: the first 8 bytes of
`SHA-256(framed("yebisu-bell-endorse-v1", hub, everyday, presence or empty, seal))` in capital hexadecimal, as
`1299 5AF0 33A9 30D4`. Only this comparison tells a device of the owner from a key that the hub made up.
The app keeps the keys that it has shown first. When the hub names others for the same device, the app says so and lets
nobody vouch for it any more; the signature always covers the keys whose digits were on the screen.
`yebisu-bell devices` on a linked host shows the same digits. Then the app asks for Face ID and signs
`framed("yebisu-bell-endorse-v1", hub, device, everyday, presence or empty, seal)`. `POST /v1/endorse` takes

```json
{ "device": "82caed2779b88165098ef5fe6280e546", "signature": "base64url" }
```

One signature is for all hosts, those that are away included. Refusals: `needs_presence` for a watch, `unauthorized` when
the signature is not one over the keys the hub has now, `not_found` when that device is gone, `refused` for itself.
Examples are in `crates/yebisu-bell-core/fixtures/vectors/endorse.json`.

## Push registration

`PUT /v1/push` replaces what the device registered before. A token may be left out; a device without `alert` gets no
push.

```json
{ "environment": "production", "alert": "0a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f9",
  "activity_start": "0a1b2c3d4e5f60718293a4b5c6d7e8f9", "activity": "0a1b2c3d4e5f60718293a4b5c6d7e8f9" }
```

`environment` is `development` or `production`, as in the `aps-environment` entitlement. Tokens are 32 to 512 hex
digits. `activity_start` starts the Live Activity, `activity` updates the one that runs. A device registers at every
start of the app and after every change; that also revives a token Apple has called dead. Open questions are not pushed
to a device that registers its first token: it loads the state.

## State

`GET /v1/state?since=REV&wait=SECONDS` replies at once when `rev` is not `since`, or without `since`; otherwise with the
next change or after `wait`, at most 25 s.

```json
{ "v": 1, "rev": 1798104297123, "now_ms": 1798104300000, "cards": [],
  "hosts": [ { "host": "4740ae6347b0172c01254ff55bae5aff5199f4446e7f6d643d40185b3f475145", "name": "pro-dev",
      "epoch": "07070707070707070707070707070707", "reachable": true,
      "agents": [ { "id": "5f0c1d2e3a4b5c6d7e8f901234567890", "name": "claude", "place": "yebisu", "state": "waiting",
          "since_ms": 1798104297000, "questions": ["01010101010101010101010101010101"], "terminal": true } ] } ],
  "watches": [ { "device": "82caed2779b88165098ef5fe6280e546", "keys": { "everyday": "base64url" } } ],
  "recent": [ { "question": "02020202020202020202020202020202", "request": null, "at_ms": 1798104290000,
      "outcome": { "result": "closed", "detail": "expired" }, "host": "4740ae6347b0172c01254ff55bae5aff5199f4446e7f6d643d40185b3f475145" } ] }
```

| Field | Rule |
|---|---|
| `cards` | every open question of all hosts, oldest first by when they were asked, which counts as at most a week ago and never later than when the hub heard of it; the example leaves its one out |
| `reachable` | false while the host's link is down; the rest is then its last known state |
| `state` | `working`, `waiting`, `finished` (nobody has looked yet), `idle`, `unknown`; `since_ms` since when |
| `questions` | the open questions of this agent, oldest first |
| `terminal` | whether the app may open the agent's terminal |
| `recent` | how the newest 32 questions ended, newest first; `request` when a device answered, whose `outcome` is then the result it got |
| `watches` | the watches that the asking phone or tablet enrolled and that are paired now; left out for a watch. Each comes or goes with another `rev`. The phone shows its questions to no other watch ([The watch](bell-contract.md#the-watch)) |
| `cut` | optional: `true` when the state did not fit into 64 KiB. It then has the newest 8 questions of each host, then its oldest; agents that wait or work before others, in a quarter of the room; every host as much of it as the others; `recent` last |

A question missing from a state without `cut` has ended, if the device heard of it before it asked for this state. A
question missing from a cut state has not ended for that. `rev` changes with every change.

## A question and its changes

`GET /v1/questions/{question}`: `{"v":1,"card":{},"evidence":"git push origin main","now_ms":1798104300000}` with the
whole card. The device checks the card, and that the SHA-256 of `evidence` is the card's.

`GET /v1/questions/{question}/changes`: the difference between the last commit and the working tree of the repository
around the agent's folder.

```json
{ "v": 1, "base": "1a2b3c4d5e6f", "total": 1, "truncated": false,
  "files": [ { "path": "src/main.rs", "status": "modified", "added": 1, "removed": 1, "truncated": false,
      "lines": [ { "kind": "hunk", "old": null, "new": null, "text": "@@ -1,3 +1,3 @@" },
                 { "kind": "removed", "old": 2, "new": null, "text": "    old();" },
                 { "kind": "added", "old": null, "new": 2, "text": "    new();" } ] } ] }
```

`base` is 12 digits of the commit, empty before the first one. `status`: `added`, `modified`, `deleted`, `renamed`,
`untracked`. `kind`: `context`, `added`, `removed`, `hunk`; a `hunk` line can also be a remark, such as `バイナリファイル`, so
it is shown and never parsed. `total` counts all changed files; `truncated` means that files or lines were left out. At
most 500 files, 3,000 lines, 1,000 lines of one file and 500 characters of one line.

## Answers and receipts

`POST /v1/answer` takes the [envelope](bell-contract.md#answer). Status 200 means that it was decided, refusals
included:

```json
{ "v": 1, "request": "01010101010101010101010101010101", "question": "01010101010101010101010101010101",
  "result": "closed", "detail": "answered_at_terminal", "now_ms": 1798104301500 }
```

`detail` is `null` unless `result` is `closed`. The device sends the same bytes to every address, and again after 408,
429, 503, 504 or a broken connection: the origin decides once, and every copy gets that result. After 504 or without any
reply the result is not known. The device says so, and offers the question again only when a state it asked for later
still lists it.

`started` comes about a second after the press when the allowed command runs on. The device says the same as for
`applied`, that the agent goes on; this result is final, too, and nothing follows it. A device that does not know a word
in `result` shows it like `unknown`.

`POST /v1/receipts` takes a [batch](bell-contract.md#receipts). Status 200,
`{"v":1,"accepted":3,"now_ms":1798104301500}`, means that all of them are in the record and may be forgotten.

## Terminals

`GET /v1/agents/{agent}/screen?host=HOST&since=REV&wait=SECONDS` polls like the state. `{agent}` is percent-encoded;
`host` is needed when two hosts have an agent of this name.

```json
{ "v": 1, "rev": 1234567890123, "columns": 80, "now_ms": 1798104300000, "cut": true,
  "rows": [ [ { "text": "❯ " }, { "text": "git push", "bold": true, "fg": "bright_blue", "bg": "#1e1e2e" } ], [] ] }
```

A screen has at most 1,000 columns and 1,000 rows. The program sends the last 500 rows and the first 1,000 columns of
them; `cut` is there and `true` when the terminal had more. `rows` go from top to bottom, each a list of runs. `fg` and `bg` are `black`, `red`, `green`, `yellow`,
`blue`, `magenta`, `cyan`, `white`, one of these with `bright_`, or `#rrggbb`. The flags `bold`, `dim`, `italic`,
`underline`, `strike`, `inverse` and `hidden` are left out when false. Equal screens have equal `rev`, below 2^53.

`POST /v1/agents/{agent}/input?host=HOST` with keys or text:

```json
{ "keys": ["down", "enter"], "request": "03030303030303030303030303030303" }
```

- `keys`: 1 to 64, each `alt`, `ctrl` or `shift` joined by `+` before one of `backspace`, `backtick`, `down`, `enter`,
  `esc`, `left`, `minus`, `plus`, `right`, `slash`, `space`, `tab`, `up`, `f1` to `f12`, or one printable character.
- `text`: 1 to 4,096 bytes without hidden characters, except tabs and line feeds; it is typed without Enter.
- Anything else is `malformed`, and its `request` may be used again.
- `request` is optional. One of the last 64 of this session types nothing and gets `repeated`; the first may have typed
  or not.
- This is not an answer: keys reach whatever has the focus. The device waits for each reply before the next input. When
  one is lost, those sent before the device could know of it are refused.

## Limits of one client address

| What | Limit |
|---|---|
| claims; challenges; envelopes and batches that no paired device signed | 5, then one per 12 s; 20, then one per 3 s; 30, then one per second |
| connections; of all addresses together | 96; 256. When all are taken, the oldest that has not proved who it is closes. One device or host keeps 16 at most, and none once it is revoked |
| TLS handshake; request head, and quiet between requests; body; a reply nobody reads | 10 s; 20 s; 10 s; 20 s |
| request head; challenges of one device; its sessions | 16 KiB with 32 fields; 8; 16. A new one ends the oldest |
