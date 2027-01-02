//! L7: the three-step Add host sheet. Owner: L7.
//!
//! The model is pure: it holds what each step may do and what the sheet says
//! after a failure. The sheet view and the background jobs live in
//! `hosts_sheet`; they call these methods and never decide a rule themselves.
use super::HerdrKind;
use crate::{hosts::ssh_options::SshOptions, layout::OVERLAY_MARGIN, setup::Pending};

/// Width of the Add host sheet on a wide window (design text, sheet sizes).
pub(crate) const SHEET_WIDTH: f32 = 620.0;

/// `min(620, window width - 32)`; never negative.
pub(crate) fn sheet_width(window_width: f32) -> f32 {
    (window_width - OVERLAY_MARGIN).clamp(0.0, SHEET_WIDTH)
}

/// Sheet height that stays above the software keyboard. `available_height`
/// is `Window::fully_visible_bounds`, which already excludes the keyboard
/// (frame.rs derives the keyboard from it), so it is not subtracted again.
pub(crate) fn sheet_height(available_height: f32) -> f32 {
    (available_height - OVERLAY_MARGIN).max(0.0)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum AddHostStep {
    #[default]
    Address,
    Trust,
    SignIn,
}

/// The SSH options field as the flow holds it (C1.1): its parsed options,
/// or why the text is refused, with the `qa.state` code and the reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TypedOptions {
    Valid(SshOptions),
    Refused { code: &'static str, text: String },
}

impl Default for TypedOptions {
    /// An empty field: no options.
    fn default() -> Self {
        Self::Valid(SshOptions::default())
    }
}

impl TypedOptions {
    pub(crate) fn valid(&self) -> Option<&SshOptions> {
        match self {
            Self::Valid(options) => Some(options),
            Self::Refused { .. } => None,
        }
    }

    /// `ok`, or `error:<code>` (C1.8).
    pub(crate) fn qa_code(&self) -> String {
        match self {
            Self::Valid(_) => "ok".into(),
            Self::Refused { code, .. } => format!("error:{code}"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AddHostFlow {
    pub(crate) step: AddHostStep,
    pub(crate) typed_host: String,
    /// A host-key job (a scan or a trust) is in flight.
    pub(crate) scanning: bool,
    pub(crate) scanned_fingerprint: Option<String>,
    /// The SSH options field's text and what it parses to.
    pub(crate) options_text: String,
    pub(crate) options: TypedOptions,
    /// The options the running or finished scan used; its reply and the
    /// fingerprint on screen belong to them.
    pub(crate) scanned_options: Option<SshOptions>,
    /// "I compared this fingerprint on {target} itself" is on (review N12).
    pub(crate) compared: bool,
}

/// Negative-control seam for the I-compared gate (YT-9e): a host test can
/// remove the gate on its own thread to show the row that proves it fails.
#[cfg(test)]
pub(crate) mod gate_mutant {
    use std::cell::Cell;

    thread_local! {
        static NO_COMPARED_GATE: Cell<bool> = const { Cell::new(false) };
    }

    pub(crate) fn removed() -> bool {
        NO_COMPARED_GATE.with(Cell::get)
    }

    /// Runs `body` without the gate, then restores it, also on a panic.
    pub(crate) fn without_compared_gate<T>(body: impl FnOnce() -> T) -> T {
        struct Restore;
        impl Drop for Restore {
            fn drop(&mut self) {
                NO_COMPARED_GATE.with(|gate| gate.set(false));
            }
        }
        NO_COMPARED_GATE.with(|gate| gate.set(true));
        let _restore = Restore;
        body()
    }
}

/// Whether Trust waits for "I compared…": always outside host tests.
fn compared_gate() -> bool {
    #[cfg(test)]
    {
        !gate_mutant::removed()
    }
    #[cfg(not(test))]
    {
        true
    }
}

/// What a finished scan found, already reduced to what the sheet needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ScanOutcome {
    /// The host offered a key nobody has trusted yet.
    New {
        fingerprint: String,
    },
    /// The key is already pinned; there is nothing to compare.
    Pinned {
        fingerprint: String,
    },
    /// The host offered a key that differs from the pinned one.
    Mismatch {
        expected: String,
        seen: String,
    },
    Failed(String),
}

impl AddHostFlow {
    /// The host part of `can_scan`, as before the SSH options field
    /// (scripts/ios/layout-mutations.py mutates this line: l7-double-scan).
    fn host_ready(&self) -> bool {
        !self.scanning && self.step != AddHostStep::SignIn && !self.typed_host.trim().is_empty()
    }

    pub(crate) fn can_scan(&self) -> bool {
        self.host_ready() && self.options.valid().is_some()
    }

    /// Trust only after a successful scan (`app_setup.rs:181-186`). Editing
    /// the host or the options clears the scan, so the fingerprint on screen
    /// always belongs to the host and route in the fields. A key seen through
    /// jumps also waits for "I compared…" (review N12); a direct one does not.
    pub(crate) fn can_trust(&self) -> bool {
        !self.scanning
            && self.step == AddHostStep::Trust
            && self.scanned_fingerprint.is_some()
            && (self.compared || !self.routed() || !compared_gate())
    }

    /// The scan on screen went through at least one jump.
    pub(crate) fn routed(&self) -> bool {
        self.scanned_options
            .as_ref()
            .is_some_and(|options| !options.jumps.is_empty())
    }

    /// The last jump the scanned key was seen through.
    pub(crate) fn last_jump(&self) -> Option<&str> {
        self.scanned_options
            .as_ref()
            .and_then(|options| options.jumps.last())
            .map(String::as_str)
    }

    /// Turns "I compared…" on or off; only while a routed key waits for Trust.
    pub(crate) fn set_compared(&mut self, compared: bool) -> bool {
        if self.scanning || self.step != AddHostStep::Trust || !self.routed() {
            return false;
        }
        self.compared = compared;
        true
    }

    fn clear_scan(&mut self) {
        self.scanned_fingerprint = None;
        self.scanned_options = None;
        self.compared = false;
        self.step = AddHostStep::Address;
    }

    /// Whether the host can be edited: no job runs and it is not yet trusted.
    pub(crate) fn can_edit_host(&self) -> bool {
        !self.scanning && self.step != AddHostStep::SignIn
    }

    /// The host field changed. A scan result never outlives the text it was
    /// taken for. Ignored while a job runs and after the host is trusted.
    pub(crate) fn edit_host(&mut self, text: &str) -> bool {
        if !self.can_edit_host() || self.typed_host == text {
            return false;
        }
        self.typed_host = text.to_owned();
        self.clear_scan();
        true
    }

    /// The SSH options field changed to `text`, which parses to `options`
    /// (also called when only `options` changed, as the host or the saved
    /// hosts moved). A new text clears the scan, as `edit_host` does; both
    /// are refused while a job runs and after the host is trusted.
    pub(crate) fn sync_options(&mut self, text: &str, options: TypedOptions) -> bool {
        if self.options_text == text && self.options == options {
            return false;
        }
        if !self.can_edit_host() {
            return false;
        }
        if self.options_text != text || self.options.valid() != options.valid() {
            self.clear_scan();
        }
        self.options_text = text.to_owned();
        self.options = options;
        true
    }

    /// Start a scan; returns the host to scan, or `None` when not allowed.
    /// The scan is bound to the options in the field now.
    pub(crate) fn begin_scan(&mut self) -> Option<String> {
        if !self.can_scan() {
            return None;
        }
        let options = self.options.valid().cloned();
        self.scanning = true;
        self.clear_scan();
        self.scanned_options = options;
        Some(self.typed_host.trim().to_owned())
    }

    /// Apply a scan reply for the options the scan started with.
    pub(crate) fn finish_scan(&mut self, target: &str, outcome: &ScanOutcome) -> bool {
        let options = self.scanned_options.clone().unwrap_or_default();
        self.finish_bound_scan(target, &options, outcome)
    }

    /// Apply a scan reply. A reply is bound to (target, canonical options):
    /// one for another host or other options, or when no scan runs, is stale
    /// and changes nothing. The typed host is kept on every outcome.
    pub(crate) fn finish_bound_scan(
        &mut self,
        target: &str,
        options: &SshOptions,
        outcome: &ScanOutcome,
    ) -> bool {
        if !self.scanning
            || self.step != AddHostStep::Address
            || target != self.typed_host.trim()
            || self.scanned_options.as_ref() != Some(options)
        {
            return false;
        }
        self.scanning = false;
        self.compared = false;
        match outcome {
            ScanOutcome::New { fingerprint } => {
                self.scanned_fingerprint = Some(fingerprint.clone());
                self.step = AddHostStep::Trust;
            }
            ScanOutcome::Pinned { fingerprint } => {
                self.scanned_fingerprint = Some(fingerprint.clone());
                self.step = AddHostStep::SignIn;
            }
            ScanOutcome::Mismatch { .. } | ScanOutcome::Failed(_) => {
                self.scanned_fingerprint = None;
                self.step = AddHostStep::Address;
            }
        }
        true
    }

    /// Cancel the running scan. Its late reply is dropped by the caller.
    pub(crate) fn cancel_scan(&mut self) -> bool {
        let running = self.scanning && self.step == AddHostStep::Address;
        if running {
            self.scanning = false;
        }
        running
    }

    /// The compared fingerprint was approved. `false` when Trust is not allowed.
    pub(crate) fn begin_trust(&mut self) -> bool {
        if !self.can_trust() {
            return false;
        }
        self.scanning = true;
        true
    }

    pub(crate) fn finish_trust(&mut self, trusted: bool) {
        if !(self.scanning && self.step == AddHostStep::Trust) {
            return;
        }
        self.scanning = false;
        if trusted {
            self.step = AddHostStep::SignIn;
        } else {
            self.clear_scan();
        }
    }

    /// "Not this host": back to the address with the text kept.
    pub(crate) fn reject_key(&mut self) {
        if !self.scanning && self.step == AddHostStep::Trust {
            self.clear_scan();
        }
    }
}

/// What a probe of the host reports about Herdr, as plain facts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Probe {
    /// A Herdr 1 that this client can use is installed.
    pub(crate) herdr1: bool,
    /// A Herdr 2 daemon is available.
    pub(crate) herdr2: bool,
    /// A Herdr is installed but too old for this client.
    pub(crate) outdated: bool,
    /// A Herdr 1 program is there but did not answer.
    pub(crate) silent: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SignInOutcome {
    Open(HerdrKind),
    Outdated,
    Silent,
    NoHerdr,
}

/// Step 3 opens Herdr 1 first and Herdr 2 only when Herdr 1 is not usable.
pub(crate) fn sign_in_outcome(probe: Probe) -> SignInOutcome {
    if probe.herdr1 {
        SignInOutcome::Open(HerdrKind::Herdr1)
    } else if probe.herdr2 {
        SignInOutcome::Open(HerdrKind::Herdr2)
    } else if probe.outdated {
        SignInOutcome::Outdated
    } else if probe.silent {
        SignInOutcome::Silent
    } else {
        SignInOutcome::NoHerdr
    }
}

/// The message under a step after something went wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Notice {
    ScanFailed(String),
    Mismatch { expected: String, seen: String },
    TrustFailed(String),
    SignInFailed(String),
    NoHerdr,
    HerdrSilent,
    HerdrOutdated,
    Cancelled,
}

impl Notice {
    /// Lines the sheet prints; a mismatch prints both fingerprints.
    pub(crate) fn lines(&self) -> Vec<String> {
        match self {
            Self::ScanFailed(reason) => vec![format!("Could not check the host key: {reason}")],
            Self::Mismatch { expected, seen } => vec![
                "The host key changed. Refused; nothing was trusted.".into(),
                format!("Expected: {expected}"),
                format!("Seen: {seen}"),
                "If you rebuilt this host, delete it in Hosts, add it again and compare the new fingerprint on the host itself.".into(),
                "Otherwise do not connect: another computer may be answering. A host that shows a new key each time can't be used here.".into(),
            ],
            Self::TrustFailed(reason) => vec![format!("Could not trust the host key: {reason}")],
            Self::SignInFailed(reason) => vec![format!("Sign-in failed: {reason}")],
            // The places the sign-in's probe looks in (sheprd-client).
            Self::NoHerdr => vec![
                "SSH connected, but no Herdr was found on the host.".into(),
                "Looked in PATH, ~/.local/bin, /opt/homebrew/bin, /usr/local/bin and mise.".into(),
                "Run `command -v herdr` on the host. Link the program it names into ~/.local/bin, or install Herdr, then retry.".into(),
            ],
            Self::HerdrSilent => vec![
                "SSH connected and Herdr is installed, but it did not answer.".into(),
                "Run `herdr status client --json` on the host to see why, then retry.".into(),
            ],
            Self::HerdrOutdated => vec!["Herdr on the host needs an update.".into()],
            Self::Cancelled => vec!["Scan cancelled.".into()],
        }
    }

    /// Mismatch and cancel have no Retry: the first is refused, the second is chosen.
    pub(crate) fn offers_retry(&self) -> bool {
        !matches!(self, Self::Mismatch { .. } | Self::Cancelled)
    }
}

/// Why the sheet is open: a new host, a saved host address, or opening a
/// saved host (its key is already pinned, so it starts at sign-in).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SheetMode {
    #[default]
    Add,
    Edit,
    Open,
}

impl SheetMode {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Add => "Add host",
            Self::Edit => "Edit host",
            Self::Open => "Open host",
        }
    }
}

/// The flow plus what the sheet shows after a failure.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AddHostSession {
    pub(crate) mode: SheetMode,
    /// The saved host the sheet opened for (Edit, Open); its Delete Host
    /// deletes this one even after the field was edited.
    pub(crate) saved: String,
    pub(crate) flow: AddHostFlow,
    pub(crate) notice: Option<Notice>,
    pub(crate) signing_in: bool,
    /// The last sign-in was refused for the host key: Retry cannot help.
    pub(crate) key_refused: bool,
}

/// What the sheet says after an applied scan reply.
fn scan_notice(outcome: ScanOutcome) -> Option<Notice> {
    match outcome {
        ScanOutcome::Failed(reason) => Some(Notice::ScanFailed(reason)),
        ScanOutcome::Mismatch { expected, seen } => Some(Notice::Mismatch { expected, seen }),
        ScanOutcome::New { .. } | ScanOutcome::Pinned { .. } => None,
    }
}

impl AddHostSession {
    pub(crate) fn new(mode: SheetMode, host: &str) -> Self {
        let step = match mode {
            SheetMode::Open => AddHostStep::SignIn,
            SheetMode::Add | SheetMode::Edit => AddHostStep::Address,
        };
        Self {
            mode,
            saved: host.to_owned(),
            flow: AddHostFlow {
                step,
                typed_host: host.to_owned(),
                ..AddHostFlow::default()
            },
            ..Self::default()
        }
    }

    pub(crate) fn can_sign_in(&self) -> bool {
        self.flow.step == AddHostStep::SignIn && !self.signing_in
    }

    pub(crate) fn begin_sign_in(&mut self) -> Option<String> {
        if !self.can_sign_in() {
            return None;
        }
        self.signing_in = true;
        self.key_refused = false;
        self.notice = None;
        Some(self.flow.typed_host.trim().to_owned())
    }

    /// Returns the Herdr to open, or records why none opens.
    pub(crate) fn finish_sign_in(&mut self, result: Result<Probe, String>) -> Option<HerdrKind> {
        if !self.signing_in {
            return None;
        }
        self.signing_in = false;
        match result {
            Err(reason) => self.notice = Some(Notice::SignInFailed(reason)),
            Ok(probe) => match sign_in_outcome(probe) {
                SignInOutcome::Open(kind) => return Some(kind),
                SignInOutcome::Outdated => self.notice = Some(Notice::HerdrOutdated),
                SignInOutcome::Silent => self.notice = Some(Notice::HerdrSilent),
                SignInOutcome::NoHerdr => self.notice = Some(Notice::NoHerdr),
            },
        }
        None
    }

    pub(crate) fn begin_scan(&mut self) -> Option<String> {
        let target = self.flow.begin_scan()?;
        self.notice = None;
        Some(target)
    }

    /// A failed scan, or a reply bound to the options the scan started with.
    pub(crate) fn finish_scan(&mut self, target: &str, outcome: ScanOutcome) {
        if self.flow.finish_scan(target, &outcome) {
            self.notice = scan_notice(outcome);
        }
    }

    /// A scan reply for `target` scanned with `options`; a stale one is dropped.
    pub(crate) fn finish_bound_scan(
        &mut self,
        target: &str,
        options: &SshOptions,
        outcome: ScanOutcome,
    ) {
        if self.flow.finish_bound_scan(target, options, &outcome) {
            self.notice = scan_notice(outcome);
        }
    }

    pub(crate) fn cancel_scan(&mut self) {
        if self.flow.cancel_scan() {
            self.notice = Some(Notice::Cancelled);
        }
    }

    pub(crate) fn finish_trust(&mut self, result: Result<(), String>) {
        if !(self.flow.scanning && self.flow.step == AddHostStep::Trust) {
            return;
        }
        self.flow.finish_trust(result.is_ok());
        if let Err(reason) = result {
            self.notice = Some(Notice::TrustFailed(reason));
        }
    }

    /// The options a job of this sheet sends (§3.8): Open uses what is
    /// saved. Add and Edit send the field's options: a scan the ones typed
    /// now; Trust (which saves them, review N11) and sign-in (which saves
    /// them after it succeeds) the ones the scan on screen used. `None`
    /// while the field is refused.
    pub(crate) fn pending(&self) -> Option<Pending> {
        if self.mode == SheetMode::Open {
            return Some(Pending::Saved);
        }
        let options = match self.flow.step {
            AddHostStep::Address => self.flow.options.valid(),
            AddHostStep::Trust | AddHostStep::SignIn => self
                .flow
                .scanned_options
                .as_ref()
                .or_else(|| self.flow.options.valid()),
        };
        options.cloned().map(Pending::Typed)
    }
}

#[cfg(test)]
#[path = "add_host_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "add_host_options_tests.rs"]
mod options_tests;
