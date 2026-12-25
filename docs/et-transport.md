# EternalTerminal transport for Herdr 2

yebisu can carry a Herdr 2 `hc connect` stream over EternalTerminal (ET)
instead of SSH, so that a link survives a long background period or a network
change without a new SSH handshake. ET is opt-in per host. SSH stays the
default and the fallback. Each ET host also has a destination limit,
Tailscale only by default ("Destination limit" below). Herdr 1 is out of
scope, and the Herdr fork is not changed.

The client is the `crates/yebisu-et` crate, which depends on neither GPUI nor
iOS. This document freezes its contract (C-ET) and records the trust design,
including a takeover risk that ET 7.1.1 does not let us close.

Sources, pinned:

- `ET:` is EternalTerminal at tag et-v7.1.1, commit
  a8318ca4598756ca3c5f4711cce12a65faeff57d
  (https://github.com/MisterTea/EternalTerminal/tree/et-v7.1.1). Where master
  is cited, it is 1475ffa0a8e28ed72758e64c39acba39e98c7510. The takeover facts
  below hold for both.
- `F:` is the Herdr fork at 23a1c60 (crates/), as pinned in Cargo.lock.
- `Y:` is crates/yebisu/src/ and `R:` is this repository's root.

## Crate layout

The modules are listed bottom up. Each module uses only the modules above it.

| Module | Unit | Responsibility |
|---|---|---|
| `secret` | E1a | `Passkey` (32 ASCII letters or digits) and `ClientId` (16), memory only |
| `wire` | E1a | Frame lengths and serialized packets, for untrusted bytes |
| `proto` | E1a | ET's protobuf messages and the packets this client sends and accepts |
| `crypto` | E1a | Per-direction XSalsa20-Poly1305 and the handshake proofs |
| `handshake`, `backed` | E1b | Challenge handshake, sequence and catchup recovery |
| `session`, `stream`, `keepalive`, `bootstrap` | E1c | `EtStream`, liveness, start-up over SSH |
| `wake`, `bell` | E1c | What the stream's worker and its reader wait on |

Errors are the crate root `Error` and `Result` (thiserror, R:AGENTS.md:6-7).
No variant carries key material, a client id, a proof or decrypted bytes. On
an established connection every error is a loss: the caller drops the
connection and either reconnects or falls back to SSH.

New third-party dependencies are `prost` (hand-derived messages, no build
script and no protoc) and `crypto_secretbox` (owner decision D8). `blake2`,
`zeroize` and `rustix` (poll(2) without unsafe code) were already in
Cargo.lock.

## Wire facts the crate relies on

- Handshake and recovery messages (ConnectRequest, ConnectResponse,
  ConnectAuth, SequenceHeader, CatchupBuffer) are framed by an 8-byte
  little-endian signed length, then the protobuf
  (ET:src/base/SocketHandler.hpp:101-145). A length outside `0..=limit` is
  refused before any body is read. The limit is 4 KiB for the handshake
  messages and 144 MiB for CatchupBuffer (ET:src/base/SocketHandler.hpp:74-85).
- Data packets are framed by a 4-byte big-endian length, then
  `[encryption flag][type][ciphertext]` (ET:src/base/BackedWriter.cpp:48-57,
  ET:src/base/Packet.hpp:80-85). A length below 2 or above 128 MiB is refused
  (ET:src/base/BackedReader.cpp:52-84). A CatchupBuffer entry is one serialized
  packet without its length (ET:src/base/Connection.cpp:186-188).
- **Data packet cap.** This client accepts a data packet of at most 1 MiB
  (`backed::MAX_DATA_PACKET`), far below ET's 128 MiB, and refuses a larger
  declared length before any of its body is read. etterminal reads a pipe
  session's output 16 KiB at a time
  (ET:src/terminal/UserTerminalHandlerUnix.cpp:295-296, :394, :433), so
  etserver's packets stay near 16.4 KiB and no genuine packet is refused. A
  larger packet ends the session, because the next catchup would carry it
  again. The same cap applies to every CatchupBuffer entry.
- **Catchup memory budget.** This client accepts a CatchupBuffer of at most
  32 MiB (`backed::CATCHUP_BUDGET`) and refuses a larger declared length before
  any of its body is read; that ends the session and E2a falls back to SSH.
  etserver may hold more after a long disconnection with heavy output (64 MiB
  plus a disconnect buffer, ET:src/base/BackedWriter.hpp:31-34). The frame is
  moved out of the receive buffer, not copied, and its entries are opened one
  at a time in place, so a recovery holds at most the frame (32 MiB), the entry
  being opened (its ciphertext and plaintext, 1 MiB each), the output waiting
  for the reader (4 MiB plus one packet) and this client's own catchup, built
  from the backup below.
- **Backup.** This client keeps the packets it sent, at most 8 MiB
  (`backed::BACKUP_LIMIT`, proposed), for etserver's next recovery, and drops
  the oldest beyond that, as ET trims while connected
  (ET:src/base/BackedWriter.cpp:37-40). A recovery that asks for a dropped
  packet, or claims more packets than were sent, ends the session
  (ET:src/base/BackedWriter.cpp:87-111).
- **Counting.** A packet counts toward the SequenceHeader only once it
  authenticates, decodes as its type and fits the session's order (below). A
  packet whose type or flag was rewritten leaves the count where it was, so
  the next recovery asks for the genuine packet again, as ET's reader uncounts
  a packet that does not decode (ET:src/base/BackedReader.cpp:39-45).
- The ciphertext is `crypto_secretbox_easy` (XSalsa20-Poly1305, tag first)
  under the 32-byte passkey. Each direction keeps a 24-byte nonce that starts
  at zero with its last byte 0 (client to server) or 1 (server to client), and
  increments it as a little-endian number before every packet
  (ET:src/base/CryptoHandler.cpp:102-116, :185-193, :216-225,
  ET:src/base/Headers.hpp:217-218). A receiver advances its nonce only for an
  authentic packet (ET:src/base/CryptoHandler.cpp:195-214).
- The handshake proofs are keyed BLAKE2b-256 (`crypto_generichash`) over
  NUL-separated fields (ET:src/base/CryptoHandler.cpp:11-50).
- The packet type and the encryption flag are outside the MAC. The client
  therefore refuses a flag other than 1, an unknown type, a type only a client
  sends, a KEEP_ALIVE whose payload is neither empty nor `ET_SESSION_KILLED_V1`
  (ET:src/terminal/TerminalServer.cpp:603-608, :742-743), and a payload that
  does not decode as its type. Each of these is a loss.
- This client never rekeys. A reconnection answered with NEW_CLIENT or
  `resetRequired`, or a SequenceHeader that asks for a reset, ends the session
  before anything more is sealed, so a key and nonce pair cannot repeat (T16).

## C-ET: the contract (frozen in W0)

### Read and write

- `EtStream` meets the requirements of `Core::over`
  (F:sheprd-core-client/src/connection.rs:138-147).
- A read without output returns `TimedOut`, also while disconnected. Core
  treats that kind as waiting (F:sheprd-core-client/src/connection.rs:378-383).
  A read returns EOF only when the session has ended and its output has been
  read. When it returns `TimedOut` was amended on 2026-12-24 ("When a read
  returns" below). W0 had frozen it at about every 10 ms.
- A write goes into a bounded resend buffer: 256 KiB of input not yet sealed
  (`session::INPUT_LIMIT`), then the backup. When the buffer is full, the write
  waits at most 5 s and then returns `TimedOut`
  (F:sheprd-core-client/src/connection.rs:32).
- While 4 MiB of output (`session::OUTPUT_LIMIT`) wait for the reader, the
  session stops reading the socket and leaves the rest to TCP's window. Its
  clocks pause meanwhile: a reader that stalls is not a dead link.
- A TERMINAL_BUFFER marked `is_stderr`
  (ET:src/terminal/UserTerminalHandlerUnix.cpp:37-60) never enters the Herdr 2
  stream. It goes to a separate 64 KiB buffer that drops its oldest bytes, and
  is used only for the detail of a loss reason.
- Errors are the crate root thiserror `Error` and `Result`.

### When a read returns (amended 2026-12-24)

W0 took over the 10 ms that `Core::over` asks for
(F:sheprd-core-client/src/connection.rs:142-143). Core has one thread for both
directions, which writes what is queued only between two reads, so a key
waited for the end of a read there, and then for the end of another one in the
worker of this crate, which read its socket the same way. On localhost that
was 13 ms on average and 22 ms at the 95th percentile, before the network. The
owner's typing-latency brief of 2026-12-24 asks for a path that does not look
for work at fixed intervals. The 10 ms were only ever there to end the read,
and this crate owns that read, so it now ends when there is a reason:

- **At once** after `EtHandle::nudge()`, after a write, and after a dial that
  failed.
  - A nudge is sticky. One that comes between Core's last look at its queue
    and the read returns that read. Nudges count once until a read returns.
    Queue first, then nudge.
  - The read after a write returns because Core writes at most 64 queued
    frames before it reads (F:sheprd-core-client/src/connection.rs:47-48), and
    one nudge may stand for more.
  - The read after a failed dial returns because the app's stream sees a
    refusal only between two reads (Y:et/transport.rs, `Carrying`).
- **After `Timing::poll`, still 10 ms**, while the caller has never nudged, or
  while a guard of `EtHandle::lively()` lives. `Core::call` queues its request
  and waits for the answer inside one function, so its caller cannot nudge in
  between and holds a guard instead. Guards count. yebisu drops it when the
  request's frame is out (Y:core/stream.rs, `Calls`), so that the wait for the
  answer, a round trip, is a sleep.
- **After `Timing::idle`**, 1 s here and 2 s in yebisu (Y:et/client.rs), in
  every other case. Whatever is queued without a nudge or a guard waits up to
  that long.

A caller that nudges therefore nudges after everything Core's thread is to
act on, which the app's seam lists (Y:et/seam.rs, `Link::nudge`). A caller
that never does gets the contract of W0.

The worker has no interval of its own any more. It waits in poll(2) for its
socket, for the session's next deadline (`Session::next_deadline`: handshake,
keep-alive or probe) or the next dial, and for a pipe that a write, a
`check_now()`, a `kill()`, the drop of the stream and a read that makes room
in a full output ring. While the output is full, the socket is not part of
that wait, because poll(2) reports a closed peer whatever it is asked for. No
clock, bound or error changed. An idle stream wakes its two threads 1.4 times
a second together, where it was about 220 times.

### Liveness

- The client sends a KEEP_ALIVE every 5 s (ET:src/base/Headers.hpp:225-228).
  If no reply has arrived by the next send time, it closes the connection and
  reconnects (ET:src/terminal/TerminalClient.cpp:687-697). Sending does not
  extend the timer (the same as the fix in ET master 1e7a769).
- After a handshake, a connection does not count as connected until one
  authenticated packet has been received on it (adversarial review item 3: a
  recorded handshake can be replayed). CatchupBuffer entries do not count,
  because a recorded catchup can be replayed with the handshake. Right after a
  recovery the client sends one KEEP_ALIVE, so etserver's echo, sealed after
  it, confirms the connection. Until it is confirmed, the connection is lost
  when 5 s pass with no step completing and no byte arriving, so a large
  catchup on a slow link completes as long as it keeps arriving (review
  7d32a9f0, item 1). A peer that trickles bytes can hold an unconfirmed
  connection open, but nothing beyond the recovery's KEEP_ALIVE is sealed on
  it.
- **Start order** (review of W0, item 2). On a new session the first packet
  sealed is the INITIAL_PAYLOAD and the first packet accepted is etserver's
  INITIAL_RESPONSE (ET:src/terminal/TerminalServer.cpp:417-418, :796-799).
  KEEP_ALIVE, input, `check_now()` and `kill()` start only after the
  INITIAL_RESPONSE. Any other packet before it, and any INITIAL_RESPONSE after
  it, is a loss: an empty payload decodes both as KEEP_ALIVE and as
  INITIAL_RESPONSE, and the type byte that tells them apart has no MAC.
- **Accepted outcomes.** The first connection succeeds only with NEW_CLIENT
  and `resetRequired` false, a reconnection only with RETURNING_CLIENT and
  `resetRequired` false, in both cases after the reset proof verifies
  (ET:src/base/ClientConnection.cpp:193-207). Every other proven answer ends
  the session before anything more is sealed (T5, T16).
- **Answers without a proof.** A final answer without a challenge or a proof
  (INVALID_KEY, MISMATCHED_PROTOCOL, RETRY_LATER,
  ET:src/base/ServerConnection.cpp:76-79, :135-160) is a loss. RETRY_LATER is
  retried after 1 s on a reconnection, at most 30 times in a row
  (`session::RETRY_LATER_LIMIT`); INVALID_KEY, MISMATCHED_PROTOCOL and an
  answer that skips the challenge end the session. Every failure before
  etserver's INITIAL_RESPONSE ends the session, RETRY_LATER on the first
  connection, a failed dial and a timeout included, so a passkey never starts
  a second session (T16; review 7d32a9f0, item 3).
- `check_now()` sends one KEEP_ALIVE and reports the link alive if an
  authenticated reply arrives within 3 s. The probe has its own 3 s deadline,
  apart from the keep-alive clock's, and a probe left unanswered loses the
  connection (review 7d32a9f0, item 2). While the output waits for its reader,
  the session reads nothing and sends the probe only once the reader catches
  up, so `check_now()` reports false without losing the connection. It runs on
  a worker and never blocks the UI thread (R:AGENTS.md:9).
- `kill()` sends KILL_SESSION (ET:docs/protocol.md:143): a TERMINAL_INFO with
  `command = KILL_SESSION` and `commandversion = 1`
  (ET:src/terminal/TerminalClient.cpp:438-443).

### Start-up

- Over an SSH exec channel, the client finds `etterminal` among candidate
  paths: `command -v`, /opt/homebrew/bin, /usr/local/bin and /usr/bin. The C++
  client relies on a fixed path on the Mac
  (ET:src/terminal/TerminalClientMain.cpp:544-546).
- It passes `-l "$HOME/.local/state/yebisu-et"` (mode 700) and writes one line
  to etterminal's standard input:
  `XXX<13 letters or digits>/<32 letters or digits>_xterm-256color`, a
  16-character id as the C++ client sends
  (ET:src/terminal/SshSetupHandler.cpp:184-188,
  ET:src/terminal/TerminalMain.cpp:146-161). Unlike the C++ client, it never
  puts the line in an argv `echo` (ET:src/terminal/SshSetupHandler.cpp:98-99).
- Because the `XXX` prefix makes etterminal generate a new id and passkey
  (ET:src/terminal/TerminalMain.cpp:149-155), the client reads the real pair
  from the `IDPASSKEY:` line (ET:src/terminal/TerminalMain.cpp:233), with a
  bounded, strict parser (ET:src/terminal/SshSetupHandler.cpp:19-48): the
  first `IDPASSKEY:` counts, the line must start within 64 KiB of output, and
  the placeholder passkey printed back is refused.
- The InitialPayload is a pipe session: `no_pty = true`, the command
  `sheprd_client::core_connect_command(session)`
  (F:sheprd-client/src/ssh/core.rs:6-18, also used at Y:core.rs:915),
  `supports_exit_status = true`, and `disconnect_timeout_seconds` from D5
  (ET:proto/ETerminal.proto:82-99). The command runs under a non-login
  `/bin/sh -c` (ET:src/terminal/PipeUserTerminalUnix.hpp:82-87), so `hc` is
  found among candidate paths as well.

## Trust design

- **Passkey storage and lifetime.** The passkey lives only in the device's
  memory. A pipe session cannot continue after the client process dies
  (ET:docs/protocol.md:131-137), so storing it would be of no use. `Passkey`
  has no Debug, Display, Clone or serde and is never logged. Its own bytes are
  zeroized on drop, but the wipe is best effort: moving a value may leave its
  bytes in the old stack slot, each secretbox cipher keeps its own key copy,
  and blake2's MAC keeps the key in a block that it wipes only under blake2's
  `zeroize` feature, which stays off because enabling it changes Cargo.lock.
  Its lifetime is the shorter of the process and D5 (proposed 1 h).
  The client sends KILL_SESSION on an explicit disconnect, on host removal and
  on the revocation conditions of E2a.
- **Instead of host-key pinning.** The passkey is received only inside an SSH
  connection whose host key was pinned. After that, every packet's payload is
  kept secret and tamper-evident by a secretbox keyed with the passkey
  (ET:src/base/CryptoHandler.cpp:102-116). The server-side reconnection
  authentication can be bypassed (see "Reconnection takeover"), so **the
  passkey protects the content only, not who owns the connection.** Because a
  handshake can be replayed, the client does not count itself connected until
  it has received an authenticated packet.
- **Revocation.** When a device is lost, its public key is removed from
  `authorized_keys`. Its sessions are found by the `-l` directory of C-ET and
  stopped with `pkill -u <user> -f 'etterminal -l [^ ]*/yebisu-et'`, which
  leaves desktop ET sessions alone. At the latest they end after D5.
- **etserver exposure.** etserver runs as root
  (https://github.com/MisterTea/EternalTerminal/blob/1475ffa0a8e28ed72758e64c39acba39e98c7510/deployment/debian_SOURCE/et.service#L5-L8).
  H1 upgrades it to 7.1.1 or later, H2 narrows who can reach port 2022, and
  yebisu dials ET only at tailnet addresses, except for a host the owner set
  to no limit ("Destination limit").
- **Fallback to SSH.** SSH is the default and ET a per-host opt-in. A failed
  start-up, a failed handshake, a reset, a response without a challenge, a
  destination outside what the host's limit allows, repeated cuts, or a
  revocation while the dial runs ("A change while a dial runs") all fall
  back to SSH with host-key pinning.

| # | Threat | Mitigation | Verified by |
|---|---|---|---|
| T1 | The passkey leaks from device memory, a crash log or diagnostics | Memory only, best-effort zeroize, no Debug, diagnostics allowlist | E1a type tests, E1d log grep |
| T2 | The passkey appears in the host's argv or logs | Passed on standard input. `XXX` makes etterminal generate a new one | E1d grep with a control, E2a command string test |
| T3 | Impersonation of the server on reconnection (instead of a pin) | A replayed handshake cannot be prevented, so the client is not connected until an authenticated packet arrives on the connection. Every payload is MACed | E1b replay test (tests/handshake.rs), E1d |
| T4 | Replay of the client's proof | The proof is bound to the challenge (ET:src/base/CryptoHandler.cpp:34-50). The bypass through the legacy request is T9 | E1b |
| T5 | A forced reset breaks the Herdr 2 frame | A reset is a loss, and SSH dials anew | E1b, E3 |
| T6 | Nonce reuse across reconnections | One crypto state per direction that never goes back | E1a property test |
| T7 | No forward secrecy | The tailnet's WireGuard is required under the default limit. A host set to no limit has none. Lifetime D5 | H2 reachability check, E2a |
| T8 | Pre-authentication flaws in the root etserver | 7.1.1 or later, H2, watchdog and synthetics | H1 version check, H2 |
| T9 | Takeover through the plaintext client id and the legacy handshake (ET:src/base/ServerConnection.cpp:105-116) | Tailnet destinations only unless the owner sets a host to no limit, H2, closing the id's leak paths, SSH pinning after repeated cuts. DoS and history loss remain | E1d hijack.rs, H2 |
| T10 | Other users on the host | The registration endpoint is a 0777 unix socket (ET:src/terminal/UserTerminalRouter.cpp:13-16), but replacing a terminal needs the same passkey (:142-148) and the uid comes from the peer credentials (:116-125). What leaks is the log file name and the client id in logs, material for T9, closed by the private `-l` directory and D9 | E1d log permissions |
| T11 | Lost device | Key revocation, stopping by the marker, D5 | E4 |
| T12 | Crafted packets from a malicious host | Bounded, strict decoders that never panic; the 1 MiB packet cap and the 32 MiB catchup budget | E1a, E1b |
| T13 | A rewritten SequenceHeader makes catchup skip data | The nonce advances only for authentic packets that decode as their type (ET:src/base/CryptoHandler.cpp:201-212). A gap is a loss | E1b |
| T14 | Supply chain of the new crate and of CI's PPA | Cargo.lock pinning, the PPA's .deb pinned by SHA-256, SHA-pinned actions | E1d review |
| T15 | Rewriting the packet type or encryption flag (outside the MAC) | Flag other than 1, a KEEP_ALIVE with a payload, an INITIAL_RESPONSE out of order and unknown types are losses that leave the count, so recovery resends the genuine packet. On the tailnet, WireGuard prevents on-path rewriting | E1a, E1b |
| T16 | Key and nonce reuse by retrying the first connection | A failed first connection discards its passkey. NEW_CLIENT or `resetRequired` on reconnection is a loss before anything is encrypted | E1b negative control |

## Reconnection takeover (unsolved in ET 7.1.1)

### Facts

These facts are the same in 7.1.1 and in master 1475ffa.

- A ConnectRequest without `supportsChallenge` is a legacy peer and is
  authenticated without any passkey proof
  (ET:src/base/ServerConnection.cpp:105-116).
- If the session already has a connection, the server goes on to
  `recoverClient` (ET:src/base/ServerConnection.cpp:217-238), returns the
  encrypted catchup for the sequence number the peer sent
  (ET:src/base/Connection.cpp:183-188) and, on success, closes the genuine
  socket and puts the new one in its place
  (ET:src/base/ServerClientConnection.cpp:71-78).
- The client id travels in plaintext in every ConnectRequest
  (ET:proto/ET.proto:12-19).

### What an attacker who knows the client id can do

- Cut the genuine connection again and again.
- Receive ciphertext.
- Stop the disconnect timeout, which counts only while no socket is attached
  (ET:src/terminal/TerminalServer.cpp:651-655).
- Make the server discard history by holding the connection while more than
  64 MiB of output accumulates (ET:src/base/BackedWriter.cpp:113, :121-124).
  The genuine client cannot resume after that.
- Occupy the 8 handshake threads (ET:src/base/ServerConnection.cpp:9, :26-31).

The attacker can neither read nor inject content. etserver refuses a packet
with the encryption flag 0 (ET:src/base/Packet.hpp:42-50), and every payload
is authenticated.

### Options considered

- (a) etserver cannot be configured to require the challenge: its options are
  port, bindip, cfgfile, disconnect-timeout and the like
  (ET:src/terminal/TerminalServerMain.cpp:55-86), the legacy path has no
  condition, and master is the same.
- (b) Upstream PR #891 (https://github.com/MisterTea/EternalTerminal/pull/891)
  requires the challenge on both ends in protocol 7 and protects the packet
  type with the AEAD, but it is a draft with no update since 2026-10-13 (its
  compatibility part, #898, shipped in 7.1.0). It is tracked, not adopted. A
  later unit E5 moves to protocol 7 once #891 is released.
- (c) A one-line local patch that refuses legacy peers works, but means
  building the root daemon ourselves for three Linux families and the Mac and
  locks out clients older than 7.0. It stays an option for D12.
- (d) Wrapping ET in SSH direct-tcpip brings back an SSH handshake and
  signature on every reconnection, which defeats the purpose of ET.
- (e) Carrying ET over Tailscale's WireGuard hides both the id and the content
  from the path. **This is the option taken.**

### Mitigations adopted

1. E2a uses ET only when the ET destination resolves inside the tailnet's
   100.64.0.0/10 (https://tailscale.com/docs/concepts/tailscale-ip-addresses),
   and SSH otherwise. Every role that installs etserver also installs
   Tailscale. This is the default destination limit. The owner can lift it
   per host ("Destination limit").
2. H2 is required and is a dependency of E2a: port 2022 accepts only the
   tailnet, the LAN prefix of D4 and loopback.
3. etterminal's log file name contains the client id and defaults to the temp
   directory (ET:src/terminal/TerminalMain.cpp:80-81, :219-222), so `-l` moves
   it to a private directory. etserver's log also records the id
   (ET:src/base/ServerConnection.cpp:94). E1d checks its permissions, and D9 is
   a premise.
4. If the server side cuts a live path 3 times within 10 minutes, the host is
   pinned to SSH until the app exits, and diagnostics show `et_pinned_ssh`.
5. E1d carries a test that reproduces the takeover, so that an upstream fix
   that changes the result is noticed.

### Residual risk

The owner accepts or refuses this risk under D3, D4 and D12. Any tailnet node or
LAN device that learns a client id can still do everything listed above. After
mitigations 1 and 3, those who can learn an id are the host's root, readers of
its logs, and compromised nodes. What remains is repeated disconnection (DoS)
and the loss of history above 64 MiB while the connection is held.
Confidentiality and tamper detection of the content are kept. D4 confirms that
these devices are the owner's, and a tailnet ACL could narrow port 2022 to the
owner's devices (setup does not manage the ACL today). A host set to no limit
widens this to every network its ET connection crosses ("Destination
limit").

## Destination limit (per host)

The owner sets a limit for each ET host in the Edit host sheet, next to the
ET destination. The choices are **Tailscale only** and **No limit** (owner
decision of 2026-12-21, because Tailscale is not always available). The
limit exists so that the session never goes to a network the owner did not
expect.

- **Tailscale only** is the default. A host the owner switches to ET starts
  there. A host saved before the limit existed reads as Tailscale only,
  because its entry in `yebisu-et.json` has no `"limit"` key. The app writes
  the key only for no limit, so such an entry is written back as it was. ET
  is used only when the destination resolves inside 100.64.0.0/10.
  Otherwise the dial takes SSH and records `et_ssh_outside_tailnet`.
  Tailscale only needs a destination. While the field is empty, Save
  transport stays off.
- **No limit** dials ET at the first IPv4 address, or IPv4-mapped IPv6
  address, that the destination resolves to, in the system resolver's
  order. That address can be on any network, for example a LAN, a public
  address or the tailnet. Five classes stay refused under no limit (owner
  decision of 2026-12-21, review N1):
  - 0.0.0.0/8, the "this network" block,
  - loopback 127.0.0.0/8,
  - link-local 169.254.0.0/16,
  - multicast 224.0.0.0/4,
  - the reserved 240.0.0.0/4, with the broadcast address 255.255.255.255.

  None of them reaches an etserver on the owner's hosts. A DNS sinkhole
  answers 0.0.0.0, and a connect to that address reaches the iPad itself,
  so whatever listens there would read the client id. An answer with no
  other address takes SSH and records `et_ssh_no_usable_address`. IPv6 is
  not dialed under either limit. A link that goes outside the tailnet
  records `et_dialed_outside_tailnet` besides `et_dialed`.
- **No limit without a destination.** Under no limit the ET destination may
  stay empty (owner request of 2026-12-21). The dial then uses the host's
  own address: the host part of its saved target (`user@host[:port]`),
  which is the address SSH connects to (herdr-ssh `exec/legs.rs`, `tcp`).
  There is no second address field. The dial resolves that name once and
  applies the same rules as to a typed destination: the first IPv4 address
  in the resolver's order, never one of the five refused classes, and
  `et_ssh_no_usable_address` when no address is left. A host saved with an
  IPv6 address has no name to resolve, so it takes SSH with the same code.
  A destination the owner typed always wins over the host's address. A link
  dialed at the host's address records `et_dialed_host_address` besides
  `et_dialed`. The settings file writes such a host as `{"limit": "any"}`,
  without a `"destination"` key (`et/destination.rs`, `HostEt::new` and
  `name_for`). An entry without a destination under Tailscale only, or with
  an empty `"destination"` value, refuses the file. The host's address
  cannot change under a running session, because the saved target is the
  host itself: an edited Host field saves another host.
- **Where no limit carries ET today.** H2 accepts port 2022 only from
  loopback, the tailnet and 192.168.1.0/24 (setup
  `cookbooks/eternal-terminal/lib/port_guard.rb`, `FIXED` and `defaults`).
  That prefix holds the home LAN, the ITM site, which is bridged into the
  home LAN, and the remote VPN pool. With the current H2, no limit therefore
  carries ET only when the connection comes from the tailnet, the home LAN,
  the ITM site or the remote VPN. From any other network, for example a
  cellular network without Tailscale, the guard drops the connection. Each
  dial then spends the SSH bootstrap and the 5-second connect timeout
  (`CONNECT_TIMEOUT` in `et/client.rs`) before it falls back to SSH. ET from
  other networks needs a wider H2. A wider H2 exposes the root etserver
  (T8) to those networks, so it is a separate decision.
- **Consequence of no limit.** The client id then travels that network in
  clear in every ConnectRequest, and no WireGuard hides the path. Anyone on
  the path, or anyone who answers the name in its place, learns the id.
  That party can carry out every step of "What an attacker who knows the
  client id can do", as far as it can reach etserver. **Only the
  server-side port guard (H2) limits who can connect to port 2022 then.**
  Three things stay the same. The passkey is still received only inside
  the pinned SSH bootstrap and never crosses the ET connection. Every
  payload stays secret and tamper-evident under the passkey. A server that
  answers without the passkey cannot complete a session that counts as
  connected (T3).
- **The address is fixed per session.** The limit applies once, when the
  dial resolves the destination, or the host's address for a host set to
  no limit without one (`et/destination.rs`, `pick`). The session dials
  that one address for its whole life, reconnections included. A new dial
  reads the setting and resolves the name again.
- **Every other rule holds under either limit.** The checks before the
  answer refuse ET in the same order under both limits. They are an ET
  client in the build, no jumps, no history QA, not pinned, not right after
  a lost ET link, and readable revisions. Three server-side cuts within 10
  minutes pin the host to SSH until the app exits. A change of the
  credential or trust revisions revokes the session. A failed start, or a
  core that does not start over ET, falls back to SSH within the same dial.
- **A change revokes.** Save transport writes the limit with the
  destination. Any change of either, the limit alone included, ends the
  host's running ET sessions with KILL_SESSION, as a change of the ET option
  does (`et/settings.rs`, `change`). Typing a destination into an empty
  field, or clearing one under no limit, is such a change. Removing the
  host ends them the same way (`settings::forget`).
- **A change while a dial runs.** A dial reads the setting once and then
  spends seconds in the SSH bootstrap before its session registers
  (`et/transport.rs`, `dial`), and a revocation finds only registered
  sessions. The order is therefore fixed (review N2, `et/registry.rs`):
  1. Before the dial reads the host's setting, it takes the host's epoch,
     the count of the host's revocations so far (`registry::epoch`, called
     in `core/transport.rs`).
  2. A change of the setting, or the host's removal, writes the file and
     then revokes. Under one lock, the revocation moves the host's epoch on
     and removes every session registered so far. It then kills those
     sessions (`registry::revoke_host`).
  3. The new session registers only while its credential and trust
     revisions are still those it was made under, and only while the
     host's epoch is still the one its dial took. The epoch is compared
     under the same lock (`registry::register`). Otherwise the session is
     killed with KILL_SESSION, its watch refuses every reconnection, and it
     is never registered. The dial takes SSH and records `et_ssh_revoked`.
     The dial after it reads the setting again.

  Each session is therefore either registered before the revocation,
  which kills it, or compared after it and ended. A dial that took its
  epoch after the revocation read the setting after the write, so it dials
  what was saved. A dial that took its epoch between the write and the
  revocation is ended as well, although it read the new setting. It then
  dials SSH, which every setting allows. Sessions registered before a
  change of the revisions end as before, at their next check or
  reconnection.
- **Older builds.** A build from before the limit refuses, as a whole, a
  settings file that has a `"limit"` key. It then dials every saved host
  over SSH rather than over ET outside the tailnet. A build that has the
  limit but not the optional destination (PR #359) refuses, in the same
  way, a file with an entry that has no destination.

## Verification in this crate

- Tests live in `crates/yebisu-et/tests/`, one file per layer: `secret.rs`,
  `wire.rs`, `proto.rs`, `crypto.rs`, `handshake.rs`, `backed.rs`,
  `keepalive.rs`, `session.rs`, `stream.rs` and `bootstrap.rs`. They run under
  `just test` (`cargo test --workspace`).
- Five more hold the event-driven stream to its contract. `deadlines.rs` looks
  at a session only at its own deadlines, in simulated time, also through
  random cuts, silences and stalled readers. `nudge.rs` checks when a read
  returns. `latency.rs` measures key to socket and socket to read
  (`--nocapture` prints them) and fails on a median that a poll would give.
  `idle.rs` counts both threads' wakeups in Linux's /proc. `cuts.rs` types
  over localhost for 12 s while the link is cut, torn in mid-packet or silent,
  and compares both directions byte for byte. `YEBISU_ET_CUTS_SECONDS` runs it
  longer and `YEBISU_ET_CUTS_SEED` with other decisions.
- `tests/support/fake_server.rs` is a fake etserver: the server side of the
  handshake, recovery and session, with hostile answers on demand. Its proofs
  are built from CryptoHandler.cpp's message layout, apart from the crate's
  `Prover`. The session tests drive it with simulated time, so a 600 s stall
  takes no wall time; the stream tests serve it on a localhost TCP port.
- Known-answer vectors are in `tests/support/*_vectors.rs`, generated by
  `crates/yebisu-et/scripts/et-vectors.py` from ET's source at the pinned
  commit and from libsodium, the library etserver links. The script also
  checks every `#[prost(...)]` field of `src/proto.rs` against ET's `.proto`
  files. `et-vectors.py --check` needs a local ET clone and libsodium, so it
  runs on a workstation, not in CI.
- `crates/yebisu-et/scripts/mutations.py` is the negative control of every
  check: each case breaks one property in the source and requires the test
  that guards it to fail (`--check-anchors` validates the cases without
  cargo). One check has no case: the packet counters' `CounterExhausted`
  needs 2^64 packets to reach.
- E1d runs the client against a real etserver 7.1.1 in its own workflow,
  `.github/workflows/et-interop.yml`: one Ubuntu 24.04 job, actions pinned by
  SHA, read-only permissions, on a push or pull request that touches the
  crate, and on dispatch. It is not a required check. `scripts/et-interop.sh`
  installs the PPA's noble .deb, pinned by SHA-256, with telemetry off, and
  refuses to run outside CI. `tests/interop.rs` checks all 256 byte values
  both ways, recovery without loss after a FIN cut and after a silent drop
  that only the keep-alive notices (etserver's catchup and the client's
  backup), and the refusal of a wrong passkey. `tests/hijack.rs` records the
  T9 takeover: a legacy ConnectRequest takes the connection with the client
  id alone, the attacker gets only ciphertext, and the client takes the
  connection back with nothing lost. `tests/support/etserver.rs` starts
  etterminal with `bootstrap::COMMAND` and relays the link so that a test can
  cut or silence it. These tests are `#[ignore]`d, so `just test` skips them.
- After the tests, the script audits the logs (T1, T2, T10): etterminal's
  `-l` directory is mode 700 and its logs are not readable by others,
  etserver's log modes are printed, and no passkey appears in either log.
  Each session's client id is the control: it must be in etserver's log, and
  an id that no session used must not be. Every bootstrap records its id and
  passkey in a file of its own, since the tests run in parallel. The script's
  negative controls break one property each (a changed input byte, a sequence
  claimed one too high, a "wrong" passkey that is the right one, the capture
  opened with another key) and require the guarding test to fail.
