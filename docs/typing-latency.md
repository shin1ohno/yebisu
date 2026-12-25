# Typing latency inside yebisu (Herdr 2)

What a key and its echo wait for in the app itself, between the network and
the view, before and after the transport became event-driven. Measured on
2026-12-24.

## Method

`core/typing_latency_tests.rs` starts a session as the app does (worker,
status and document threads) against a real herdr-core 0.1.13 in a private
home, through a proxy that stamps every frame. Each key is a letter typed into
`cat`, at a random moment 17 to 41 ms after the last, so it falls on any phase
of a timer. 300 keys in a tab of one pane, 300 in a tab of two.

- **Send to wire**: from `Session::send(Command::Input)` until the proxy has
  read the key's DATA frame.
- **Wire to inbox**: from the moment the proxy passes the echo on until the
  inbox holds a `Live` that shows it. The probe looks every 20 us or so, which
  is in the number.
- **Idle wakeups**: voluntary context switches of every thread of the session
  over 10 s (`/proc/self/task/*/status`), nothing typed, two panes.
- **SSH** is the socket pair on which `herdr-ssh` hands a channel over. **ET**
  is the app's own dial and client against `yebisu-et`'s fake etserver on
  localhost; its wire is the server's TCP socket.

    YEBISU_HERDR_CORE_TEST_BINARY=/path/to/herdr-core \
      cargo test -p yebisu typing_latency -- --ignored --nocapture --test-threads=1

"Before" is the app code of 2c5fd08 with the probe added. Host: 4 virtual
CPUs, Linux 6.18, CONFIG_HZ=250, where a 10 ms socket timeout fires after
about 16 ms. Both binaries were built with `opt-level=2` for the crates on a
key's path (yebisu, the emulator, the client) and ran twice, alternating,
under `chrt -r 5`, because other builds shared the host. The numbers are the
range of the two runs. Without the real-time priority, on the same host at a
load of 8 to 13, wire to inbox averaged 1.3-2.6 ms now and 1.4-3.6 ms before;
send to wire stayed within 0.3 ms of the table.

## Numbers

Milliseconds:

| | panes | mean, before | mean, now | p95, before | p95, now | max, before | max, now |
|---|---|---|---|---|---|---|---|
| SSH, send to wire | 1 | 11.9-12.3 | 0.14-0.18 | 20.3-21.1 | 0.19-0.26 | 25.5 | 0.7 |
| SSH, send to wire | 2 | 12.2-12.9 | 0.16 | 20.7-21.7 | 0.20-0.21 | 27.4 | 0.8 |
| SSH, wire to inbox | 1 | 0.79-0.88 | 0.52-0.53 | 0.93-1.07 | 0.63-0.65 | 2.7 | 0.8 |
| SSH, wire to inbox | 2 | 3.1-3.5 | 0.59-0.60 | 8.4-8.8 | 0.70-0.71 | 9.8 | 1.2 |
| ET, send to wire | 1 | 18.0-18.2 | 0.31-0.33 | 27.5-28.9 | 0.40 | 33.8 | 0.6 |
| ET, send to wire | 2 | 18.2-18.7 | 0.33-0.34 | 28.3-28.9 | 0.42-0.43 | 35.7 | 1.9 |
| ET, wire to inbox | 1 | 1.0-1.1 | 0.63-0.68 | 1.14-1.15 | 0.80-0.82 | 45.1 | 1.1 |
| ET, wire to inbox | 2 | 2.6 | 0.74-0.79 | 8.6-8.9 | 0.90-0.94 | 9.7 | 1.1 |

Both directions together, one pane: SSH 12.7-13.2 ms before and 0.66-0.71 ms
now; ET 19.0-19.3 ms before and 0.94-1.01 ms now. The probe of "before" could
still take an event line for an echo, so its wire-to-inbox maxima may be too
high; that was corrected before "now" was measured.

A receipt (`Live::received`) for a key that a program neither echoes nor reads
comes 0.9 ms after the key was sent on average over SSH (200 keys, p50 0.5,
p95 1.6, no network).

Wakeups per second of an idle connection:

| Thread | SSH, before | SSH, now | ET, before | ET, now |
|---|---|---|---|---|
| `herdr-core` (the client) | 61-62 | 1.8-1.9 | 158-159 | 1.7-1.9 |
| `yebisu-core` | 118-119 | 0.2 | 118 | 0.2 |
| `yebisu-core-status` | 21 | 0.2 | 20-21 | 0.2 |
| `yebisu-core-doc` | 4.4 | 0.6 | 4.4 | 0.6 |
| `yebisu-doc-news`, `yebisu-receipt` | - | 0.1 | - | 0.1-0.2 |
| `yebisu-et` | - | - | 59-60 | 1.1 |
| All | 204-206 | 2.9-3.0 | 360-362 | 3.9-4.2 |

What is left is the document's read every 5 s (`DOC_POLL`), the core's
heartbeats, the fallback timers, and over ET its keepalive every 5 s.

## What was removed

| Wait | Before | Now |
|---|---|---|
| Command queued, worker asleep in a pane's read | 0-8 ms | the worker's signal |
| Frame queued, client thread asleep in the socket read | 0-10 ms | a nudge that ends the read |
| Echo for a pane other than the one that waits | 0-8 ms | the worker's signal |
| A blocking call's frame | 0-10 ms | the call guard: 1 ms at most over SSH, 10 ms over ET |
| A key's destination compared by composing a whole frame | on every key | the destination alone |
| Status list | every 1 s, slept in 50 ms steps | the core's events, 0.25 s apart at least |
| An intent for the document | 0-250 ms | the reader's signal |

The parts are described where they are: `core/stream.rs` (the stream and its
wake), `core/backend.rs` (the only way to the client; every enqueue nudges),
`core/signal.rs`, the end of the loop in `core/worker.rs`, `core/receipt.rs`,
and `docs/et-transport.md` ("When a read returns") for ET. Fallback timers
remain (2 s in the stream, 5 s in the worker). Nothing relies on them:
`core/event_driven_tests.rs` and `core/backend_tests.rs` run with a minute
instead.

A key is written as soon as it is queued, never held to go with the next: two
keys leave as far apart as they were sent, but for the times above. Codex
takes keys that arrive about 1 ms apart for a paste. Keys typed while the
worker waits for the core's answer (a tab switch, a split) still leave
together afterwards.

## Not measured

- The view. At 2c5fd08 it looked at the inbox every 33 ms: 0 to 33 ms more,
  16.5 on average (computed, not measured). It now wakes on each publication
  (`event_loop.rs`). That wake, layout, paint and the display's refresh come
  after these numbers.
- iOS. The code compiles for it and passes clippy; nothing ran on a device or
  a Simulator. poll(2) there has whole milliseconds, which only the 1 ms wait
  of the call guard sees.
- What `herdr-ssh` adds between the socket pair and the network. It works by
  events; its keepalive is one wakeup in 15 s.
- A real etserver.
- The discovery poll of the iPad (`core/discovery.rs`). Its rest between two
  runs no longer wakes, but each run, every 5 s, is a new SSH connection.
