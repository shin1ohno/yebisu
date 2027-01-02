# yebisu-bell: answering agents while the app is closed

Decision record and operating description. The bytes and rules are in
[bell-contract.md](bell-contract.md), the HTTPS calls of the devices in
[bell-api.md](bell-api.md), the comparison of a week in
[bell-report.md](bell-report.md).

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
| Apple | nothing | that yebisu sent a push, when, how large, to which device, and which pushes are about the same question; the fixed texts "エージェントが待っています" and "更新があります"; numbers of waiting, working and finished agents |
| Hub host | its own agents | questions, commands and results of all linked hosts |
| Other hosts | their own agents | unchanged; also the public keys of the owner's devices |
| Phone, iPad, watch | nothing while closed | questions, commands, diffs; terminals when the owner opens them |
| Someone holding the locked phone | nothing | the question's text if the owner lets iOS show previews on the Lock Screen |

Question text is sealed to each device's key before it leaves the hub for Apple.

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
- **No key of its own for `unlocked`**: a button pressed on the watch under a
  mirrored notice runs in the iPhone app while the iPhone is locked, where a
  stricter key would fail. A modified app could therefore claim `unlocked`.
  Apple does not say whether an unlocked watch passes the gate while its iPhone
  is locked, so `policy.allow` is adjustable.
- **Applied only with proof**: an answer counts as applied only when the agent's
  own records say so. For a command that runs for minutes they say at once that
  it began, and only at its end who had allowed it. Until then the word is
  `started`, and the report counts it by what the agent said later. A hook that has printed an answer may have lost against a
  key at the terminal, and then the devices say so.
- **No reply to the end of a turn**: every way into a waiting session can reach a
  later turn or stops the person's own typing, and Claude Code tells the model
  that such text is not from the user. Wording it as if it were would defeat a
  guard that protects the owner.
- **The terminal comes first**: Claude Code draws its dialog beside the waiting
  hook. A question that would be hidden by waiting, such as that of a subagent,
  is held only while nobody is at that terminal.
- **Copied, not linked, server parts**: the fork's phone server is private to
  its crate and starts the whole other application. Copies are listed in
  `PROVENANCE.tsv`.

## Threats

| Threat | What stops it | What remains |
|---|---|---|
| Lost or stolen phone, locked | allowing needs an unlocked device; dangerous calls need Face ID in the app | it can deny, and pick options of an agent's own question; `yebisu-bell revoke` ends its rights and those of the watches it enrolled, but what it already has stays on it ([Removing a device](#removing-a-device)) |
| Somebody between phone and hub while pairing | the code pins the hub's certificate authority; the six digits cover all keys and are typed at the hub | none known |
| Stranger who reaches the hub's port | nothing about agents is told without a session, and nothing is done without a signature; tries per address are limited; refused envelopes are counted, not recorded; a full server ends connections of strangers first, and one device keeps 16 at most and none once it is revoked | from behind the owner's own address it can use up that address's connections |
| Forged push | it does not open with the device's key, or its digest is wrong; the cover shows no text and no buttons | an attacker with the APNs key and a device token can make a cover appear |
| Replayed answer | request numbers and single-use questions | none known |
| Answer to an old or replaced question | question identifier, digest, epoch, one owner task per host | keys that a person types into a terminal in the open app; they need Face ID and are no answer to a question |
| Stolen push key file | it can send covers, not read or answer | revoke the key at Apple |
| Malicious repository or terminal text | text is cleaned, cut and labelled as the agent's; it is never markup, a link or a command; a call whose end is out of sight needs Face ID in the app | a person can still be persuaded by honest-looking text |
| Dangerous call that no rule recognises | rules raise the need for what they know and for what they cannot read | they help against slips and are no security boundary; a script file is not opened |
| A key pressed at the terminal just after a device answered | nothing: it reaches the agent's next question, as it does without yebisu-bell whenever a question changes under a person's hands | glance at the terminal before typing when a phone may have answered |
| Another program of the same user on a host | nothing: it can already type into every terminal of that user | use a separate user for agents you do not trust |
| Compromised hub | satellites check each signature themselves, against the devices the owner accepted on that host or let in with a known device's Face ID; it cannot add one, bring one back on a host where that one had counted, or type into their terminals | it can list a key of its own as "iPad" and hope that the owner vouches for it without comparing the sixteen digits; it can hide questions, see their text and terminals, hold back a genuine answer and deliver it later while the question is still open, and keep quiet about a revoked device, which then still gets in at a host that joined later or was away if a trusted one had vouched for it; `yebisu-bell unlink` on the satellite ends all of it |
| Compromised satellite | it speaks for itself only, under the name it joined with; how much it may ask and write is limited, and it cannot push others out of what the devices see | it can show made-up questions of its own, and it sees the public keys of the devices |
| Somebody sees a join code | it works once, for ten minutes, and `link new` names who used it | whoever is faster joins as a host; `yebisu-bell unlink HOST` |

## Operating it

How the program gets onto a host is in [bell-release.md](bell-release.md), how the
app gets onto the devices in [testflight-phone.md](testflight-phone.md).

Files, in `$YEBISU_BELL_STATE`, else `$XDG_STATE_HOME/yebisu-bell`, else
`~/.local/state/yebisu-bell`. The directory is 0700, every file 0600:

| File | Content |
|---|---|
| `config.toml` | role, name, listening address, policy; without it every default applies |
| `identity.key` | this origin's P-256 key; its public half is the host identifier |
| `tls/` | the hub's own certificate authority and certificates |
| `devices.json` | paired devices: public keys, push tokens, times |
| `removed.json` | identifiers of every device that was removed |
| `links.json` | the hosts that joined this hub |
| `link.json` | on a satellite: its hub, and the devices it accepts |
| `apns/AuthKey.p8` | the owner's push key, only on the hub |
| `apns/config.json` | `{"key_id":"ABC1234567","team_id":"ABC1234567","topic":"com.shin1ohno.yebisu.phone"}` |
| `record/*.jsonl` | the host record; never question text |
| `codex-seats.json` | which Codex programs show each thread and were there when an open question was asked |
| `bell.sock`, `control.sock` | private sockets for hooks and for the commands below |

```toml
role = "hub"                    # or "satellite"
name = "pro-dev"                # else the system's own name
listen = "0.0.0.0:7444"         # the default; hub only, a satellite must not have it

[policy]
allow = "unlocked"              # "locked", "unlocked" or "presence"
lifetime_minutes = 1440         # 1 to 10080
subagents = "away"              # hold a subagent's question: "away", "always" or "never"
turn_end = "questions"          # show the end of a turn: "questions", "always" or "never"
present_delay_seconds = 20      # 0 to 600; wait this long while somebody is at Claude Code's terminal
high_risk = []                  # at most 64 patterns of 256 bytes, added to the built-in ones
screen_channel = false          # typing answers into terminals; no source does it, and `status` says so if set

[trial]                         # test runner only; `status` says so loudly
apns_endpoint = "http://127.0.0.1:9000"  # this machine only
lifetime_ms = 5000              # optional, in place of lifetime_minutes
```

`turn_end`: `questions` shows the last message of a turn when it asks the person
something, in Japanese or English, or with a question mark in any other language.
`always` shows the end of every turn, unless something in the background wakes the
session again. Such a question can be read on the devices and answered only at the
terminal, which the app opens. The [contract](bell-contract.md#channels-to-an-agent)
says why.

A word the program does not know is an error, so a typing mistake cannot leave a
weaker policy in force. A `high_risk` pattern matches when its text occurs in
the call; `*` stands for anything in between, and case and the amount of white
space do not matter. The built-in rules know calls that delete in bulk, use
another user's rights, discard work, write to disks, devices or outside the
agent's folder, change access rights, touch keys, install something that runs
later, deploy, publish, delete data of a database, change the system, or leave
the sandbox. What they cannot read counts as risky, too.

| Command | Purpose |
|---|---|
| `yebisu-bell serve` | run in the foreground |
| `yebisu-bell service install`, `uninstall` | systemd user unit or launch agent |
| `yebisu-bell hooks install`, `uninstall`, `status` | the entries in Claude Code's user settings |
| `yebisu-bell pair` | show the QR code, then take the six digits that the device shows |
| `yebisu-bell devices`, `revoke DEVICE` | list, [remove](#removing-a-device). `revoke` ends with 1 when the removal is not on disk yet or a connected host has not confirmed it |
| `yebisu-bell link new`, `links`, `unlink HOST` | on the hub: let another host join, list, take out |
| `yebisu-bell join -`, `unlink` | on the other host: join the hub with the code on the standard input, forget it |
| `yebisu-bell devices accept DEVICE` | on a joined host: a device that was paired after it joined may answer here too. `DEVICE`: its sixteen digits, identifier or name |
| `yebisu-bell apns check` | ask Apple whether the key, team and topic are accepted |
| `yebisu-bell ask-test` | a harmless question through the whole path; the report leaves it out |
| `yebisu-bell status`, `report [--since DATE] [--json]` | health; the one-by-one comparison |

Every command that prints for people has `--json` for programs.

**A full disk.** Agents that build things fill disks. The devices then get one
notice from the host itself, "このホストのディスクに空きがありません", and questions
still arrive for a while, because the program keeps a small reserve. When that is
gone they wait at their terminals until there is room again. `yebisu-bell status`
shows both. With a full disk the program does not start.

**A Herdr that cannot be understood.** Herdr updates itself. Should its interface
change so that this program cannot read it any more, `yebisu-bell status` says so
and ends with 1. Until this program is updated, Claude Code and Codex are still
asked for; other agents are silent, and no terminal opens in the app.

### Removing a device

`yebisu-bell revoke DEVICE` on the hub. From then on the device gets nothing new and no new answer of it counts; its
watches go with it. That is also true of an answer that was accepted before and waits for a slow disk, and of text
and keys that wait for a slow terminal: a long list of keys stops in the middle. What the command cannot do:

| What remains | What to do |
|---|---|
| What the device already received stays readable on it: opened questions, diffs, terminals, notices, the widget and the Live Activity. The app deletes its questions and its keys as soon as the hub has told it that it was removed, which needs a connection to the hub and an app that nobody changed | erase the phone with Apple's "Find My" |
| A question that waits at Apple for a phone without network. The hub replaces each that it sent in this run by an empty notice, and ends the Live Activity. That is tried once, for about 10 seconds; it does not reach questions from before the hub's last restart, and without a way to Apple nothing is replaced | the same |
| An answer or typed keys that an agent, its terminal server or another host already had. The command waits up to 5 seconds until nothing of the device is under way, and the other hosts confirm the removal only then. If something does not end in time, it says `NOT OVER on this host` or `NOT CONFIRMED by HOST` and ends with 1, and that may still arrive. It says the same of a host whose program was started in the last ten minutes, also after a reboot, because that one does not know what was under way before, and of a host that lost its connection in the last 15 seconds | look at the agents of the hosts that it names |
| The same at a host without a connection to the hub, which the command names under `Not connected`: what had begun there before. And at a terminal server or agent that stood still for over ten minutes and then goes on: the command no longer waits for what such a one was given. Keys that the terminal server has passed on count as arrived, although a suspended agent reads them only when it goes on | the same |
| What the device had allowed for longer: a folder in which Codex may write without asking, until that Codex session ends | end that session |
| A watch goes on showing the notices of its iPhone, because iOS mirrors them, and a button pressed there counts as the iPhone's. The watch app itself shows nothing any more after its next contact with the iPhone. While that one cannot reach the hub, the watch can read there for up to 40 seconds what it could read before, and nothing that a push brought since | unpair the watch in Apple's Watch app, or revoke the iPhone as well |
| Devices for which the removed one had vouched stay on the joined hosts; `yebisu-bell status` there names them | revoke them, or accept them there by hand |

**When the disk is full**, the command says that the device is revoked until the next restart only. Make room and run it
again; the program also tries by itself every 3 seconds. `yebisu-bell status` names the device and ends with 1 until the
removal is on disk.

**After restoring the hub's files from a backup**, run `yebisu-bell devices` and revoke lost devices again. An old
`devices.json` alone brings nobody back, because `removed.json` and the host record know better, and `status` says whom
they left out. When all files come from the backup, the hub itself knows nothing of a later removal. Joined hosts that had
heard of it still refuse the device; the hub's own agents do not.

### Another host

1. On the hub: `yebisu-bell link new`. It shows a code and waits.
2. On the other host: `yebisu-bell join -`, then paste the code and press Enter. It
   names the devices that may answer for this host from now on; if one is not yours,
   run `yebisu-bell unlink`. Without a `config.toml` it also writes `role = "satellite"`.
   `yebisu-bell join CODE` does the same, but every user of that host can read the
   arguments of a program, and whoever is faster joins with the code.
3. There: `yebisu-bell service install` and `yebisu-bell hooks install`, then
   `yebisu-bell ask-test`.

A satellite dials the hub and listens nowhere. It needs no push key and no
pairing. When a device is paired later, open the app on one that the satellites know,
compare the sixteen digits on both screens and confirm with Face ID; that is good for
all satellites. This keeps a hub that was taken over from making a key of its own count
on another host. It does not help when you confirm digits that you did not compare, and
such a hub can still keep quiet about a device that you revoked. Without a known device
at hand, run `yebisu-bell devices accept` on each satellite with the digits that the new
one shows. The watches of an accepted phone need nothing, and neither does the first
device of a hub that had none. When a lost device had vouched for others, `yebisu-bell
status` on the satellite names them.

**A hub without Tailscale needs a fixed address.** Its router can otherwise give
it another one while a joined host is away. That host then only has the hub's
`.local` name to find it by. The program asks the local network for it by itself,
also on Linux without a name service for it, but not every network and host
answers. `link new` warns when the hub has only local addresses. If a host has
lost its hub (`yebisu-bell status` there says that no address answers), write the
new one into its `config.toml` and restart the service; nothing has to be joined
or accepted again:

```toml
[link]
hub = ["192.168.1.20:7444"]
```

On macOS a launch agent may need "Local Network" in the privacy settings before
it can dial an address of the LAN. This was not tried yet.

The app shows a satellite's terminals and does not type into them. Only the hub
sees who is typing, so whoever has the hub could run anything here in the name of
a device that this host accepts. To allow it all the same, add this to the satellite's `config.toml`:

```toml
[link]
typing = true               # beside `hub`, if that is there
```

## What proves it

Simulated pushes and made-up questions find bugs. They are not the score. The
score is a week of the owner's normal use with the iPad app closed: every `wait`
line of the host record matched with the receipts of every device. Until then
the numbers in this repository are test results and are labelled so.
