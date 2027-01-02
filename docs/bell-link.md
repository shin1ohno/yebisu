# The link between a satellite and its hub (C-BELL v1)

What the two programs say to each other. Who decides what, and why, is in
[bell-contract.md](bell-contract.md), "Hub and satellites"; how to join a host is
in [bell.md](bell.md), "Another host".

## The join code

`yebisu-bell link new` on the hub shows it, `yebisu-bell join -` on the other host
reads it from its standard input. It is one word without a character a shell takes for
itself, works once and for ten minutes, and `link new` names the host that used it.

```text
yb1.base64url(token(32) || fingerprint(32) || "HOST:PORT HOST:PORT ...")
```

`fingerprint` is the SHA-256 of the hub's certificate authority. The satellite
trusts nothing else for this connection, and the certificate must also name the
address that was dialled.

The satellite dials, in this order, what its `config.toml` says (`[link] hub`),
what the hub said last, and the addresses of the join code. Numbers come before
names. When nothing that the system says of a `.local` name leads to the hub, it is
asked for with one mDNS question. Anybody can answer that, so for half a second all
answers are taken, at most 8 addresses each from 16 senders, and tried in turn.
Whoever is behind one must hold the pinned certificate.

## Frames

The satellite sends `GET /v1/link` with `Upgrade: yebisu-bell-link`. After `101`
both sides send frames: a length of 4 bytes, big-endian, and that much JSON. Both
ends are this program, so there is no WebSocket. The length is checked before
anything is read:

| From | At most |
|---|---|
| satellite, before it has proved itself | 4 KiB |
| hub | 256 KiB |
| satellite | 4 MiB |

```text
hub        {"v":1,"hub","nonce"}
satellite  {"v":1,"host","identity","signature","name","join"?}
hub        {"at","say":{"welcome":KNOWN}}  or  {"at","say":{"refused":WORD}}
satellite  {"event":{"n":1,"event":{"snapshot":{"name","epoch","cards","agents"}}}}
           {"event":{"n":2,"event":{"asked":{"card","held_ms","repeats"?}}}}, also closed, agents
hub        {"at","say":{"known":KNOWN}}
hub        {"at","say":{"ask":{"id","ask":{"answer":ENVELOPE}}}}, also evidence,
           changes, screen, {"input":{"device","agent","input"}}
satellite  {"reply":{"id","reply":{"decided":OUTCOME}}}, also evidence, changes,
           screen, "typed", failed
satellite  {"refuses":[DEVICE_ID, ...]}
satellite  {"holds":NUMBER}
satellite  {"lines":[{"seq","at_ms","ago_ms","event"}, ...]}
hub        {"at","say":{"took":SEQ}}
hub        {"at","say":"alive"}
satellite  "alive"

KNOWN      {"name","called"?,"addresses":["https://HOST:PORT"],"devices":[DEVICE],
            "number"?,"removed"?:[DEVICE_ID, ...]}
DEVICE     {"device","name","kind","keys","seal","enrolled_by"?,"voucher"?,"endorsements"?}
voucher    {"nonce","name","seal","signature"}
endorsement {"by":DEVICE_ID,"signature"}
```

- `signature` is over `framed("yebisu-bell-link-v1", hub, host, nonce)` with the
  identity key whose hash is `host`. The nonce is new for every connection.
- With `join`, the base64url of the token, the hub enters the host into its list,
  sends the welcome and closes. The satellite stores its hub and dials again.
- Refusals: `bad_proof`, `not_linked`, `no_such_code`, `name_taken`, `full`,
  `failed`, `other_version`.
- `number` counts the lists of devices in one connection; the one in `welcome` has none. `holds` repeats it as soon as
  that list, and nothing older, decides who counts here, `link.json` has it, and no answer or input is under way at an
  agent for a device that is not on it. A list without a number gets no
  `holds`, because a hub of an earlier build could not read one.
- `n` counts from 1 in every connection. A gap, an event before the snapshot, a
  reply that does not fit its request, or anything that cannot be read closes the
  link. The next one starts with a snapshot, which is cheaper than to guess what
  was missed.

## What a satellite may cause

A satellite can be taken over, or have a fault. Whatever it sends, the questions
of the other hosts still reach the devices:

- **Name.** A host has the name it joined with; the hub sends it back as `called`,
  and the satellite uses it on its cards. A name that the hub or another host has,
  in other letters or not, is refused at the join, and the code stays usable. The
  name in a snapshot counts for nothing, and a card with another one is left out.
  Another name takes another `link new` and `join`.
- **Questions.** 1,024 at once and 600 an hour more; written down are 4,096 and as
  many an hour, because a host that was away brings what happened there. Who asks
  more is cut off and kept out for ten minutes, and `yebisu-bell links` says so.
- **Room.** When `GET /v1/state` has to leave something out, the host that got the
  least so far is next, for questions and for agents. Questions are in the order
  of `asked_ms`, but none counts as older than a week or as newer than the moment
  the hub heard of it.

## Time

- Each side speaks at least every 4 seconds and gives the link up after 12 silent
  ones, so both know a dead link within 15.
- `at` is how long the hub has been running, its sleep included. The satellite
  compares it with its own and so knows how long a message was on its way,
  whatever the two wall clocks say. A message that took more than 6 seconds longer
  than the quickest of late ends the link: what a sleeping host or a dead network
  held back is never applied late.
- After a break the satellite dials again at once, then after 0.1 to 4 seconds; a
  hub that does not know it, every 20.

## Answers

- What never left is `host_unreachable`: it was not and will not be applied.
- When the link breaks after an answer has left, the hub sends the same envelope
  over the next connection, if that stands within 6 seconds of the press. The
  satellite decides a press once and tells every copy the same, also when the device
  was revoked in between, so this learns the result, or completes it while the person
  still waits. The list without a revoked device goes before such a copy, so the copy
  can only ask and no longer cause anything. Later than that, the
  result is `unknown`.
- An answer whose device is revoked before it has left does not leave. It is `unauthorized`.
- A hub that was restarted remembers from its record which presses it had received
  and not seen decided. While their host is away it answers 504 `undecided`, never
  `host_unreachable`.
- Nothing else is sent twice, and nothing waits for a link.

## Devices

The hub sends its list of devices before any answer, and again before the next
answer whenever it changes. The list alone gives no right. On a satellite the
answers of a device count when the hub lists it and

- it was on the list when the owner joined this host; `join` prints those; or
- the hub had none then, and it is the first one that came later. This happens
  once; or
- the owner ran `yebisu-bell devices accept DEVICE` on this host; or
- one of these devices has vouched for it: an entry of `endorsements` is a
  signature with that device's `presence` key over
  `framed("yebisu-bell-endorse-v1", hub, device, everyday point, presence point or
  empty, seal point)` with the keys that the list has now. A device that came in
  this way may vouch for others; or
- it is a watch, and its `voucher` is the signature with which one of these phones
  enrolled it (`POST /v1/devices/watch`).

The satellite checks every signature itself, against its own list, and the hub only
carries them. `refuses` names the devices on the hub's list whose answers do not
count, after the snapshot and whenever that changes; the app of a device that does
count shows them ([bell-api.md](bell-api.md#vouching-for-a-new-device)).

A device that leaves the list, or comes with other keys, loses its right for good,
and a voucher with it. A signature has no date, so
the satellite remembers every device that lost its right: only `devices accept` lets
such a one in again. The hub cannot bring it back where it had counted. `removed` has
the newest 256 devices that the hub's owner revoked, and the satellite remembers 1,024
of them in the same way, also those that never counted there; so a hub whose files come
from a backup brings back nobody of whom the satellite has heard. But only an honest hub
sends them: one that was taken over can keep quiet, and then a device that a trusted one
had vouched for still gets in at a host that joined later or was away. Once 256 devices that had
counted have lost their right, or 1,024 were removed at the hub, no signature counts any more
on this host, also not after the owner has accepted one of them again. Those that a
revoked device had vouched for stay, and `yebisu-bell status` names them until the
owner has accepted them on this host. Without a link no device counts, so a satellite that
was away hears of a revocation before it takes the next answer.

`yebisu-bell revoke` waits up to 5 seconds until every connected satellite has said
`holds` for a list without the device, and until nothing of the device is under way at
the hub's own agents. It names those that did not, and ends with 1: an answer or input
that was on its way there may still take effect. A satellite whose connection ended less
than 15 seconds ago counts as one that did not, and so does every satellite without a
connection in the hub's first 15 seconds: it may take what was sent to it before, until it
notices that the connection is gone. The others without a connection are named under `Not
connected`. Nothing new begins there, and what had begun there is not known.

Whatever reaches an agent for a device is noted first and only then is the device's right
looked at, so a removal either stops it or waits for it. This holds for an answer, for
each text and for every single key. What was given to a program that did not say what
became of it counts as under way for ten minutes more, also an answer that the hook has
printed when the agent showed no sign of it within five seconds. None of this is on disk,
so for the first ten minutes after a start a host says that it does not know: the hub with
`NOT OVER` for every device that was paired before, a satellite that ran before by keeping
its `holds` back. It does not go by how long it was off, because a clock can be wrong. A
satellite writes the list without the device at once all the same.

Any other device gets `unauthorized`, and `yebisu-bell status` on the satellite names it.

**Typing** from the app into a terminal is not signed by the device; the hub alone
sees the proof of presence. A satellite refuses `input` unless its own
`config.toml` has `[link] typing = true`. `device` says who types, and a satellite takes
it only from a device that counts there: a removed one types nothing more, whatever
waited for its turn. Without `device`, from a hub of an earlier build, it is
`unsupported`. A satellite of an earlier build does not look at `device`; keep both ends
on the same build.

## Lines for the hub's record

The satellite sends its `wait`, `resolved`, `resumed` and `proved` lines, at most
64 at a time, the next ones after `took`. The hub writes each once, with the same
question and the satellite's host. `ago_ms` says how old a line is, so the hub puts
the times of a `wait` and a `resumed` on its own clock. A line stays at the
satellite until the hub has it, also over restarts of either; of more than 4,096
the oldest are given up. The end of a question that came while the link was down
has the time at which the hub heard of it.
