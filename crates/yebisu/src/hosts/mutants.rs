//! Negative-control seams for M1's tests (YT-3b, YT-5, YT-9). Each names one
//! step that a host test can remove on its own thread, to show that the row
//! proving the step fails without it. Outside host tests every step runs.

/// One removable step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mutant {
    /// NC-1: `Store::commit` forgets no orphaned pins.
    NoForget,
    /// NC-2: the target's own name is not a forget candidate.
    NoOwnName,
    /// NC-3: candidates are forgotten without the owner check.
    NoOwnerCheck,
    /// YT-5l: the commit skips the baseline check (F-4).
    NoBaseline,
    /// YT-3b, YT-5m: the key disjointness checks are skipped (F-5).
    NoKeyCheck,
    /// YT-9b: the Scan arm builds its spec from the saved options.
    ScanSavedOptions,
    /// YT-9f: the Scan arm scans before it validates (F-9).
    ScanFirst,
    /// YT-12a: the connect-time check scans a host with jumps directly.
    ConnectScanDirect,
    /// YT-12b: the connect-time check reads any refused routed scan as an
    /// untrusted key.
    ConnectRefusalAsKey,
    /// YT-13: a job started from the Hosts sheet leaves the window focus on
    /// the sheet's field (`shell/hosts_sheet/job_focus.rs`).
    JobKeepsFocus,
    /// HS-1: a finger held on the terminal never drags out a range
    /// (`handoff_view/hold_selection.rs`), as before touch and hold, then drag.
    NoHoldSelection,
    /// HS-4: the Name and SSH options fields drop UIKit's
    /// `setSelectedTextRange:` (`shell/hosts_sheet/field_selection.rs`).
    NoFieldSelection,
    /// HS-5: the lift of a touch and hold, then drag, shows the iPadOS edit
    /// menu beside the edit bar, two menus at once
    /// (`handoff_view/hold_selection.rs`), as before SH1-758.
    LiftNativeMenu,
    /// HS-6: the edit bar is drawn during the drag and stays at the
    /// terminal's top after the lift (`shell/edit_bar_place.rs`), as before
    /// SH1-758, instead of where the iPadOS edit menu goes.
    EditBarAtTop,
    /// HS-7: a long press or a secondary click on an existing selection
    /// shows the iPadOS edit menu beside the edit bar, which stays at the
    /// terminal's top (`edit_menu_gestures.rs`), as before SH1-758.
    SelectionNativeMenu,
    /// A0: Background leaves every view's link connected (`suspend.rs`).
    SuspendKeepsLinks,
    /// M0: a diagnostic's `ms` is wall-clock time, not the time since the
    /// process started (`diagnostics.rs`).
    WallClockMs,
    /// A1 (2): the grace's end gives nothing up (`reconnect.rs`).
    GraceKeepsAtExpiry,
    /// A1 (3): a return within the grace dials every view again, as a
    /// return after Background did (`reconnect.rs`).
    GraceRedialsAll,
    /// A1 (6), review 14: a grace timer of an earlier hold ends the current
    /// one (`grace.rs`).
    GraceIgnoresGeneration,
    /// A1, review 13: a Herdr 2 link counts as alive while `Core::is_lost`
    /// is false, without asking it anything (`core/liveness.rs`).
    LivenessReadsFlag,
    /// A1, review 15: a return later than the grace leaves the port
    /// forwards as they are (`liveness.rs`).
    LateKeepsForwards,
    /// A1, review 15 and B2: a hold in which the app stopped running counts
    /// as one in which it ran throughout: a return within the grace leaves
    /// the port forwards as they are, and the grace's timer that runs as
    /// the app comes back gives the links up (`grace.rs`).
    GraceIgnoresStall,
    /// A1, review B1: a held hidden Herdr 2 view that did not answer keeps
    /// its silent session, so an auto-connected one is never dialed again
    /// (`liveness.rs`).
    SilentSessionKept,
    /// A1, review 15: a return after a grace that may have run out closes
    /// again the paused forward it has just opened, so it connects twice
    /// (`forwards.rs`).
    ReopenClosesResumed,
    /// A2: the retained frame's metadata is drawn with a newer surface
    /// (`terminal_view/retained.rs`).
    RetainedPairsNewSurface,
    /// A2: Background keeps the selected view's Live, and with it an input
    /// destination, instead of keeping only its frame (`suspend.rs`).
    RetainKeepsLive,
    /// E2a: an ET destination counts as inside the tailnet wherever it
    /// resolves (`et/destination.rs`).
    EtAnyAddress,
    /// E2b: a host without an ET setting dials ET at its own address, as if
    /// ET were the default (`et/transport.rs`).
    EtByDefault,
    /// E2a: the server side's cuts never pin a host to SSH
    /// (`et/pinning.rs`).
    EtIgnoresCuts,
    /// E2a: a session made under other credential and trust revisions
    /// still counts as valid (`et/registry.rs`).
    EtIgnoresRevisions,
    /// E2a: a core that lets its ET stream go leaves the session running on
    /// the host (`et/transport.rs`).
    EtKeepsOnDrop,
    /// E3: Background gives up a link carried by ET like any other
    /// (`et/park.rs`).
    EtCoreDropped,
    /// E3: a parked ET link that does not answer on the return is kept
    /// (`liveness.rs`).
    EtLossKept,
    /// B1: a session whose watch refused to reconnect keeps its stream
    /// open, so the core never ends (`et/transport.rs`).
    EtRefusalKept,
    /// N1: a session that cannot go on leaves its host's next dial on ET
    /// (`et/transport.rs`).
    EtFailureNotLost,
    /// N2: Background parks the ET link of a view that the return does not
    /// ask (`et/park.rs`).
    EtParksUnasked,
    /// Destination limit: a host set to no limit still dials ET only inside
    /// the tailnet (`et/destination.rs`).
    EtLimitIgnored,
    /// Destination limit: a host saved without a limit, and a host the
    /// Edit host sheet switches to ET, read as no limit
    /// (`et/destination.rs`, `Limit::default`).
    EtLimitByDefault,
    /// Destination limit, review N1: no limit dials 0.0.0.0/8
    /// (`et/destination.rs`, `never_dialed`).
    EtDialsThisNetwork,
    /// Destination limit, review N1: no limit dials 127.0.0.0/8.
    EtDialsLoopback,
    /// Destination limit, review N1: no limit dials 169.254.0.0/16.
    EtDialsLinkLocal,
    /// Destination limit, review N1: no limit dials 224.0.0.0/4.
    EtDialsMulticast,
    /// Destination limit, review N1: no limit dials 240.0.0.0/4, the
    /// broadcast address 255.255.255.255 included.
    EtDialsReserved,
    /// Optional destination: no limit refuses an empty ET destination as
    /// Tailscale only does, so the Edit host sheet cannot save it and the
    /// settings file does not read it (`et/destination.rs`, `HostEt::new`).
    EtEmptyRefused,
    /// Optional destination: a host set to no limit without a destination
    /// of its own resolves nothing and dials SSH, instead of resolving the
    /// address SSH connects to (`et/destination.rs`, `HostEt::name_for`).
    EtNoHostAddress,
    /// Optional destination: a host with a destination of its own resolves
    /// the address SSH connects to instead (`HostEt::name_for`).
    EtHostAddressFirst,
    /// Review N2: a dial registers its session without asking whether
    /// anything revoked it while the dial ran (a change of the host's ET
    /// setting, its removal, other credential or trust revisions), as
    /// before, so the session outlives the change (`et/registry.rs`,
    /// `register`).
    EtRegistersRevoked,
}

#[cfg(all(test, not(target_os = "ios")))]
thread_local! {
    static ACTIVE: std::cell::Cell<Option<Mutant>> = const { std::cell::Cell::new(None) };
}

/// Whether `mutant`'s step is removed on this thread.
#[cfg(all(test, not(target_os = "ios")))]
pub(crate) fn mutated(mutant: Mutant) -> bool {
    ACTIVE.with(|active| active.get() == Some(mutant))
}

/// Whether `mutant`'s step is removed: never outside host tests.
#[cfg(not(all(test, not(target_os = "ios"))))]
pub(crate) fn mutated(_mutant: Mutant) -> bool {
    false
}

/// Runs `body` with `mutant`'s step removed on this thread, then restores it,
/// also when `body` panics.
#[cfg(all(test, not(target_os = "ios")))]
pub(crate) fn with<T>(mutant: Mutant, body: impl FnOnce() -> T) -> T {
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            ACTIVE.with(|active| active.set(None));
        }
    }
    ACTIVE.with(|active| active.set(Some(mutant)));
    let _restore = Restore;
    body()
}
