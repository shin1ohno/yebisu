# P5 connection and persistence contract

Each host target has a monotonically increasing in-memory attempt generation.
The selected Link also has a monotonically increasing token across host switches.
Connection completions must match both; readers own their original inbox, and
paint callbacks must match the Link token. A different host or a return from
background never inherits an old inbox, held input, key state, or composition.

The container-local `yebisu-hosts.json` is version 1 with `targets` (up to 32
validated target strings) and `selected`. First load imports the legacy
`yebisu-target` if the new file is absent. Writes validate, write and fsync a
pending file, rename it, and fsync its parent. Invalid/future versions are errors,
not an empty replacement. The existing known_hosts file alone supplies trust;
saving an address never trusts it. All file, SSH and Keychain calls run on a
background worker. The UI serializes store jobs and displays errors.

Inactive invalidates nothing. On an iPad, Background keeps the links for a
20 s grace while the system grants background time, and invalidates them as
before at the grace's end, when the system refuses background time, and at
Disconnected; a Mac's Background counts as Inactive. Port forwards stay open
during the grace and close at once at its end. Active sends each kept link a
request with a short deadline and dials again only one that fails: a Herdr 2
link that does not answer `Core::list` within 3 s (a hidden view first gives
its silent session up, so one auto-connect opened is dialed again while its
server answers), a Herdr 1 link the fork's liveness check ends. Active later
than the grace, or after the app stopped running for more than 3 s within it
because the system ended the background time early, does the same and also
closes and reopens the port forwards, since the system may have suspended the
app and taken their sockets meanwhile. A grace timer that runs after the app
stopped running runs as the app comes back: it leaves the links to that
return. The grace measures time on the system clock, which runs while the
device sleeps; its timer and its marks that the app still runs count only for
their own hold, and a clock set back counts as a late return. Host tests and
Simulator QA launches get no grace unless a test grants it. A Herdr 2 link
carried by ET (docs/et-transport.md) is not given up where the grace would give
it up: Active asks its ET session instead, and one that does not answer or was
revoked is killed and dialed again over SSH (`et/park.rs`).

While the selected view's link is dialed again after Background, or after a
kept link did not answer, the view keeps drawing its last coherent snapshot and
surface pair under a veil. Only the pair is kept: input, the size sent, the
focus report and observations read the view's own Live, which starts over, so
nothing typed meanwhile reaches any destination. The kept pair goes on the
view's first coherent frame, a host switch or a version mismatch, and a new
surface alone is never drawn with the kept snapshot. A Herdr 1 view reads
Connecting meanwhile, until its dial ends.
The device steps for both rules are in
[background-grace-device-check.md](background-grace-device-check.md).

Active after suspension makes one new attempt by default, through the existing
P2 scan/authentication gate and independently pin-checking SSH connection.
Version mismatch disables automatic attempts. Network failure is displayed;
there is no continuous retry loop. Tap Reconnect or return from background to
try again. Duplicate lifecycle events do not produce duplicate attempts.
The runtime policy button switches between automatic return and manual tap.

Persistence is incremental, not dependent on a final background save callback.
The runtime reconnect policy and generation counters are intentionally not saved.
Simulator QA uses a compile-time Simulator-only private peer branch; it proves
lifecycle, state and rendering, not SSH host-key acceptance or physical IME.
