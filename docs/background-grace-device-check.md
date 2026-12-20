# Background grace device checks (owner, physical iPad)

Wave A's device steps, kept out of [device-check.md](device-check.md) so that
file does not grow further past 1,000 lines. The Background rule changed
(docs/p5-design.md): an iPad keeps its links for a 20 s grace while iPadOS
grants background time. SH1-155 steps 4 and 7 in device-check.md expect the
connection to close at Background; read them as "after the grace". Host tests
drive the grace with a test clock and Simulator QA launches have no grace, so
only a device shows the following. Keep the diagnostics log of each run
(`target/ios-device/yebisu/yebisu.jsonl` once copied): its `ms` field orders
`background`, `grace_held`, `grace_expired`, `grace_return`,
`grace_return_late`, `grace_return_stalled`, `grace_redial_unanswered` and
`herdr2_connected` within one process (docs/logging.md); it does not count the
time the iPad slept.

1. With a Herdr 1 host and a Herdr 2 space open, and a hidden host of each kind
   where available, go to the Home screen and come back within 10 s. Expect the
   terminal to answer the first key at once, with no Connecting status and no
   `herdr2_connected` after `grace_return` in the log.
2. Go to the Home screen and wait 30 s with the screen on. Expect
   `grace_expired` about 20 s after `background`, the hosts' sessions detached
   on the server side, and the return to reconnect as before.
3. Lock the iPad within the grace, wait one minute, unlock and open yebisu.
   Expect `grace_return_late` or `grace_return_stalled` (or `grace_expired` if
   iPadOS ran the timer while the app still ran), only the links that no
   longer answer dialed again, and each port forward reachable from Safari
   again on its port.
4. Within the grace, turn Wi-Fi off and on again, then return. Expect the Herdr
   2 space dialed again within about 3 s of the return
   (`grace_redial_unanswered`), a hidden space auto-connect opened as well,
   and the Herdr 1 host after the fork's liveness timeout.
5. Repeat step 1 with Return: Tap reconnect and with a version-mismatched host:
   neither is dialed on the return.
6. On a Mac, minimise the window for 30 s and restore it: nothing changes from
   before (no grace codes in the log).
7. After step 2, and after a Herdr 2 dial of step 4, watch the return: the last
   screen stays drawn under a veil, the status bar reads Connecting, and the
   new screen replaces it. Type during the veil: nothing typed then reaches
   the host. Switch host during the veil: the other host's screen shows, not
   the veiled one.

Record the device, iPadOS version, build, the log lines with `ms`, and each
outcome in the PR QA.
