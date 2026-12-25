# yebisu-bell: answering agents while the app is closed

Decision record and operating description. The bytes and rules are in
[bell-contract.md](bell-contract.md).

## Decision

On 2026-12-24 the owner asked for agents' questions to reach the iPhone, the
Apple Watch and the Lock Screen while yebisu is closed, and to be answered
there. That reverses the P14 decision of 2026-11-10 ("no background keepalive
or APNs", [p14-notifications.md](p14-notifications.md)). P14 stays as it is for
the open iPad app. What is new:

1. **A program on the hosts.** `yebisu-bell` runs beside Herdr and never changes
   it. It is optional: a host without it behaves as before, and an agent behaves
   as if it were not installed whenever it is stopped.
2. **Pushes straight to Apple.** One host, the hub, holds the owner's own APNs
   key. No relay service and no third-party account is involved.
3. **A second app**, `com.shin1ohno.yebisu.phone`, with a notification
   extension, a widget extension and a watch app. It runs on iPhone and iPad, so
   the iPad Lock Screen is served without touching the iPad app's bundle,
   identifier, profile or Keychain group.
4. **Answers are signed by the device** and checked by the host where the agent
   runs. Nothing in between can answer, not even the hub.

### What becomes visible to whom

| Party | Before | Now |
|---|---|---|
| Apple | nothing | that yebisu sent a push, when, how large, to which device; the fixed text "エージェントが待っています"; numbers of waiting, working and finished agents |
| Hub host | its own agents | questions, commands and results of all linked hosts |
| Other hosts | their own agents | unchanged; also the public keys of the owner's devices |
| Phone, iPad, watch | nothing while closed | questions, commands, diffs; terminals when the owner opens them |
| Someone holding the locked phone | nothing | the question's text if the owner lets iOS show previews on the Lock Screen |

Question text is sealed to each device's key before it leaves the hub.

### Why these choices

- **Direct APNs instead of the fork's relay**: the owner has a developer team, so
  a relay would only add a party. The fork's relay cannot issue credentials yet.
- **One hub instead of a key on every host**: one copy of the push key, one
  pairing, one activity that shows the whole fleet, one record to compare with
  the devices. The cost is that a dead hub silences every host. The devices
  show the age of what they know, and a satellite marks an unreachable hub.
- **A waiting hook instead of typed keys for Claude Code**: the answer goes to
  the output of the one process that asked. It cannot reach another question.
  Keys typed into a terminal reach whatever has the focus at that moment.
- **A second client instead of a hook for Codex**: Codex runs its hooks before
  it draws the prompt, so a waiting hook would hide it. Its shared app server
  takes one answer per request from any client
  ([bell-codex.md](bell-codex.md)).
- **Copied, not linked, server parts**: the fork's phone server is private to
  its crate and starts the whole other application. Copies are listed in
  `PROVENANCE.tsv`.

## Threats

| Threat | What stops it | What remains |
|---|---|---|
| Lost or stolen phone, locked | allowing needs an unlocked device; dangerous calls need Face ID in the app | it can deny, and pick options of an agent's own question; revoke it with `yebisu-bell revoke` |
| Forged push | it does not open with the device's key, or its digest is wrong; the cover shows no text and no buttons | an attacker with the APNs key and a device token can make a cover appear |
| Replayed answer | request numbers and single-use questions | none known |
| Answer to an old or replaced question | question identifier, digest, epoch, one owner task per host | keys typed by the `screen` channel, which is off by default |
| Stolen push key file | it can send covers, not read or answer | revoke the key at Apple |
| Malicious repository or terminal text | text is cleaned, cut and labelled as the agent's; it is never markup, a link or a command | a person can still be persuaded by honest-looking text |
| A key pressed at the terminal just after a device answered | nothing: it reaches the agent's next question, as it does without yebisu-bell whenever a question changes under a person's hands | glance at the terminal before typing when a phone may have answered |
| Another program of the same user on a host | nothing: it can already type into every terminal of that user | use a separate user for agents you do not trust |
| Compromised hub | satellites check each signature themselves | it can hide questions, and see their text |

## Operating it

Files, in `$YEBISU_BELL_STATE`, else `$XDG_STATE_HOME/yebisu-bell`, else
`~/.local/state/yebisu-bell`. The directory is 0700, every file 0600:

| File | Content |
|---|---|
| `config.toml` | role, name, listening address, policy |
| `identity.key` | this origin's P-256 key; its public half is the host identifier |
| `tls/` | the hub's own certificate authority and certificates |
| `devices.json` | paired devices: public keys, push tokens, times |
| `apns/AuthKey.p8`, `apns/config.json` | the owner's push key, only on the hub |
| `record/*.jsonl` | the host record; never question text |
| `bell.sock`, `control.sock` | private sockets for hooks and for the commands below |

```toml
role = "hub"                    # or "satellite"
name = "pro-dev"
listen = "0.0.0.0:7444"         # hub only

[policy]
allow = "unlocked"              # "locked", "unlocked" or "presence"
lifetime_minutes = 1440
screen_channel = false          # typing answers into terminals
high_risk = []                  # extra patterns; the built-in ones always apply

subagents = "away"              # hold a subagent's question: "away", "always" or "never"
turn_end = "questions"          # notify when a turn ends: "questions", "always" or "never"
present_delay_seconds = 20      # wait this long while somebody is at the terminal

[trial]                         # test runner only; `status` says so loudly
apns_endpoint = "http://127.0.0.1:9000"
```

| Command | Purpose |
|---|---|
| `yebisu-bell serve` | run in the foreground |
| `yebisu-bell service install`, `uninstall` | systemd user unit or launch agent |
| `yebisu-bell hooks install`, `uninstall`, `status` | the entries in Claude Code's user settings |
| `yebisu-bell pair` | show the QR code, then confirm the six digits |
| `yebisu-bell devices`, `revoke DEVICE` | list, remove |
| `yebisu-bell link new`, `join CODE` | connect another host to the hub |
| `yebisu-bell apns check` | ask Apple whether the key, team and topic are accepted |
| `yebisu-bell ask-test` | a harmless question through the whole path |
| `yebisu-bell status`, `report [--since DATE] [--json]` | health; the one-by-one comparison |

Every command that prints for people has `--json` for programs.

## What proves it

Simulated pushes and made-up questions find bugs. They are not the score. The
score is a week of the owner's normal use with the iPad app closed: every `wait`
line of the host record matched with the receipts of every device. Until then
the numbers in this repository are test results and are labelled so.
