# Host settings file entry (SH1-371)

Settings > Appearance stores a separately known absolute file path and consent for the fixed `python3-isolated-1` reader, per exact saved-host target on this iPad. The path is file data: the app does not discover, expand, trim, normalize or follow links. It rejects invalid or oversized input. The page reads only after **Save & Read** or **Read again**. Opening, editing, reconnecting and toggling approval ON do not read. Save path works while disconnected. The file contains source settings only; daemon-effective state is unverified.

OFF immediately hides the current value and denies further reads in this process while the durable revocation is written and read back. A failure is **Not saved** and can be retried; the denial survives editor closure and host switches for this app process. If the app exits before a failed revocation is repaired, the last durable approval may still be ON on relaunch, but relaunch does not read automatically. Deleting a host forgets its approval before removing the host, and a newly added target cannot inherit an orphan approval. The reader creates a new read-only SSH connection using the already-retained connection authority; it never recovers or creates a key or changes the host.

## Controller preparation before the owner device check

The controller fills the following items before the owner's P15 device check. The device check is blocked until this preparation is complete; device results remain UNVERIFIED.

- **M4 path observer:** controller assigns a read-only observer, records the host, exact independently known path, complete per-component `lstat`/`namei` commands and the file value. Resolve any link off-band and recheck the resulting path; the production reader keeps NOFOLLOW. Compare the same stable file during the owner read.
- **M5 daemon observer:** controller records the actual service/process, baseline/end commands and timestamps, process identity, restart counters and independently proven reload-record coverage over the owner's exact read window. Unchanged PID or unverified log silence does not establish no reload. If reload coverage is unavailable, the no-reload device claim remains UNVERIFIED.
- **Disposable host:** owner and controller identify a saved test target with no other saved target sharing its host/port pin and no valuable layouts. Record the actual host and preparation without changing the real host from this task.

## Owner device sequence after the merged build is installed

Record the final SHA, TestFlight build, iPad/iPadOS and the real target. Connect using the existing owner trust workflow and compare the fingerprint. Open Appearance and verify no read occurs. Enter the M4-verified full path with approval OFF, save it and compare the displayed committed bytes, including spaces and hyphens. Turn approval ON and press Save & Read; compare `experimental.pane_history` with the independently inspected file and distinguish false, unset and failure. Press Read again explicitly. The assigned observer checks the M5 evidence during the same read window.

After a value is shown, the owner deletes the prepared disposable **non-pin-sharing** saved host. Confirm that its value disappears and no read occurs until the host is re-added, re-trusted, given a fresh path and approval, and explicitly read. Record each result and the receiving-side evidence. Device in-flight trust/key invalidation is **UNVERIFIED**: navigating to those controls cancels the page first. Mac private-SSH in-flight revision tests are host-only evidence.

Physical key replacement is **DEFERRED** by `decision-a5-defer.json` to the next real rotation, including the SSM public-key update and all-host convergence; it is not a current SH1-371 acceptance step. No key replacement, SSM or authorized_keys change is performed by this task. Physical input, keyboard and IME behavior remain owner checks; Simulator results do not establish them.

## Evidence tiers

- Host tests: guarded storage, UI lifecycle, publication fences and negative mutations.
- Mac private SSH: fixed command, private software key, receiver audit, trust/key revision invalidation and channel/receiver observation. This is not physical-key or real-host proof.
- Installed Simulator: exact-head installed bundle hash identity (structural Mach-O admission not applied to dynamic apps), typed entry, isolated sidecar, `qa.state` and terminal FIFO. Its mock peer has no retained SSH authority.
- Owner device: the sequence above, with separately recorded real host and daemon observations.

Run `just check`, `just lint-ios` and `just test` at the final head. The isolated receiving suite additionally uses `P15_RECEIVING=1 just guarded cargo test --locked -p yebisu -- host_settings --include-ignored --test-threads=1`. The entry Simulator driver requires an owned root, full head and explicitly leased Simulator; see `docs/ci-simulator.md`. Run all Mac builds, tests and Simulator work through the shared slot. Existing Linux kernel-open-flag evidence remains a separate obligation in `TODO.md`.
