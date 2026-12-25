//! All Keychain, network and filesystem work lives in background jobs.
#[cfg(target_os = "ios")]
use crate::hosts::commit::Baseline;
use crate::hosts::{
    HostName, Store,
    accounts::Accounts,
    mutants::{Mutant, mutated},
    reach, route_messages,
    routes::{self, RouteError},
    settings_file_guard,
    ssh_options::SshOptions,
    stage,
};
use crate::{
    Error, Result,
    hosts::SavedHosts,
    shell::{add_host::Probe, hosts_sheet::connect_scan},
};
use herdr_ssh::JumpFailure;
#[cfg(target_os = "ios")]
use sheprd_client::ssh;
use sheprd_client::ssh::{HostKeyFingerprint, HostKeyScan, NewHostKey, RouteSpec, SshFailure};
use std::collections::BTreeMap;

/// The SSH options a job uses for its target (C1.1): what is saved for it,
/// or the options typed in the Hosts sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pending {
    Saved,
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "the U1 Hosts sheet sends typed options")
    )]
    Typed(SshOptions),
}

impl Pending {
    /// The options this job uses: the typed ones, or `target`'s saved ones.
    pub(crate) fn options(&self, saved: &SavedHosts, target: &str) -> SshOptions {
        match self {
            Self::Saved => saved.options_of(target),
            Self::Typed(options) => options.clone(),
        }
    }
}

#[derive(Default)]
pub(crate) struct Setup {
    pub(crate) busy: bool,
    pub(crate) hosts: Vec<String>,
    /// Which saved hosts are one account, from their pins.
    pub(crate) accounts: Accounts,
    /// The last read of `accounts` that was started.
    pub(crate) accounts_read: u64,
    host_names: BTreeMap<String, String>,
    /// The saved hosts' SSH options, for the Hosts sheet (U1).
    #[cfg_attr(not(test), allow(dead_code, reason = "the U1 Hosts sheet reads them"))]
    host_options: BTreeMap<String, SshOptions>,
    pub(crate) status: String,
    pub(crate) target: String,
    pub(crate) fingerprints: String,
    pub(crate) pending: Option<(String, NewHostKey)>,
    /// Bumped by Cancel; a reply that carries an older value is dropped.
    pub(crate) epoch: u64,
    /// The job in flight is the startup Load.
    pub(crate) loading: bool,
    /// The startup Load answered (with hosts or with an error).
    pub(crate) loaded: bool,
    /// The saved hosts could not be read: `hosts` is empty because they are
    /// unknown, not because there are none. Until any later read succeeds.
    pub(crate) load_failed: bool,
    /// Every job started, in order: its kind and host.
    #[cfg(test)]
    pub(crate) started: Vec<String>,
}

#[cfg(any(target_os = "ios", test))]
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
pub(crate) enum Job {
    Load,
    SaveFailure,
    Scan(String, Pending),
    Trust(String, NewHostKey, Option<String>, Pending),
    Authenticate(String, Option<String>, Pending),
    /// Forget a saved host and every record of it (#250).
    Delete(String),
    /// Add the hosts of a pasted host list (`hosts/transfer.rs`).
    Import(String),
}

#[cfg(test)]
impl Job {
    /// The job's kind and host, for a test's record of what was started.
    pub(crate) fn label(&self) -> String {
        match self {
            Self::Load => "load".into(),
            Self::SaveFailure => "save failure".into(),
            Self::Scan(target, _) => format!("scan {target}"),
            Self::Trust(target, ..) => format!("trust {target}"),
            Self::Authenticate(target, ..) => format!("authenticate {target}"),
            Self::Delete(target) => format!("delete {target}"),
            Self::Import(text) => format!("import {text}"),
        }
    }
}

#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
pub(crate) enum Reply {
    Loaded(String, String),
    Hosts(SavedHosts, String),
    /// The target, the options the scan used, what it found and the shown
    /// fingerprints.
    Scanned(
        String,
        #[cfg_attr(
            target_os = "ios",
            allow(dead_code, reason = "the U1 Hosts sheet keeps the scan's options")
        )]
        SshOptions,
        HostKeyScan,
        String,
    ),
    /// The host offered a key that differs from the pinned one: both
    /// fingerprints, nothing trusted.
    Mismatch {
        target: String,
        #[cfg_attr(
            target_os = "ios",
            allow(dead_code, reason = "the U1 Hosts sheet keeps the scan's options")
        )]
        options: SshOptions,
        expected: String,
        seen: String,
    },
    Saved(SavedHosts, String),
    // Only tests still send it (setup/tests.rs, live/tests.rs): the L7 sign-in
    // replies SignedIn. Drop it with those tests' move to SignedIn.
    #[cfg_attr(target_os = "ios", allow(dead_code))]
    Authenticated(SavedHosts, String),
    /// Sign-in succeeded; the probe says which Herdr the host runs.
    SignedIn(SavedHosts, String, Probe),
    /// The saved host (the `String`) is forgotten; what is saved now.
    Deleted(SavedHosts, String),
    /// A pasted host list was read: what is saved now, and what it added.
    Imported(SavedHosts, String),
}

#[cfg(target_os = "ios")]
fn probe_facts(probe: &ssh::HostProbe) -> Probe {
    use ssh::HostProbe;
    let (herdr1, herdr2, outdated) = match probe {
        HostProbe::Running | HostProbe::Stopped => (true, false, false),
        HostProbe::CoreAvailable => (false, true, false),
        HostProbe::OutdatedCoreAvailable => (false, true, true),
        HostProbe::Outdated => (false, false, true),
        HostProbe::Missing | HostProbe::SshFailed(_) => (false, false, false),
    };
    Probe {
        herdr1,
        herdr2,
        outdated,
        silent: false,
    }
}

fn join_fingerprints(list: &[HostKeyFingerprint]) -> String {
    list.iter()
        .map(|f| format!("{} {}", f.kind, f.fingerprint))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(target_os = "ios")]
pub(crate) fn store() -> Result<Store> {
    let root = sheprd_client::local_path::state_dir()
        .ok_or_else(|| Error::Ssh("missing application container".into()))?;
    Ok(Store { root })
}

/// The accounts of the hosts saved now. Reads files: a worker thread only.
/// `None` keeps what is known; a list that cannot be read makes no two hosts
/// one.
pub(crate) fn read_accounts() -> Option<Accounts> {
    #[cfg(target_os = "ios")]
    return Some(
        store()
            .and_then(|store| Ok(Accounts::read(&store, &store.load_hosts()?)))
            .unwrap_or_default(),
    );
    #[cfg(not(target_os = "ios"))]
    None
}

/// The Load (C1.7, F-7): reads the hosts and publishes their routes while
/// holding the settings-file guard, before any reply, so no startup dial
/// precedes the table. On any error the published table is empty.
pub(crate) fn load_reply(store: Result<Store>) -> Result<Reply> {
    let store = match store {
        Ok(store) => store,
        Err(error) => {
            routes::publish_empty();
            return Err(error);
        }
    };
    let guard = match settings_file_guard::lock() {
        Ok(guard) => guard,
        Err(error) => {
            routes::publish_empty();
            return Err(error);
        }
    };
    let hosts = match store.load_hosts() {
        Ok(hosts) => hosts,
        Err(error) => {
            routes::publish_empty();
            return Err(error);
        }
    };
    let published = routes::publish(&hosts);
    drop(guard);
    published?;
    let target = &hosts.selected;
    let fingerprints = if target.is_empty() {
        String::new()
    } else {
        match store.fingerprints(target) {
            Ok(value) => value,
            Err(Error::UntrustedHost) => "Host has no trusted key; scan again.".into(),
            Err(e) => return Err(e),
        }
    };
    Ok(Reply::Hosts(hosts, fingerprints))
}

/// What a routed scan found: sheprd-client's `RoutedScan`, which only the
/// iOS build has.
#[derive(Debug)]
pub(crate) enum RoutedFound {
    New(NewHostKey),
    Trusted {
        pinned: Vec<HostKeyFingerprint>,
    },
    Changed {
        pinned: Vec<HostKeyFingerprint>,
        offered: Vec<HostKeyFingerprint>,
    },
    Refused(SshFailure),
}

impl RoutedFound {
    /// The outcome as the authentication gate reads it: only `Trusted`
    /// passes.
    #[cfg_attr(
        not(target_os = "ios"),
        allow(dead_code, reason = "the iOS Authenticate arm gates on it")
    )]
    pub(crate) fn into_scan(self) -> HostKeyScan {
        match self {
            Self::New(key) => HostKeyScan::New(key),
            Self::Trusted { .. } => HostKeyScan::Trusted,
            Self::Changed { .. } => HostKeyScan::Refused(SshFailure::HostKey),
            Self::Refused(failure) => HostKeyScan::Refused(failure),
        }
    }
}

#[cfg(target_os = "ios")]
impl From<ssh::RoutedScan> for RoutedFound {
    fn from(scan: ssh::RoutedScan) -> Self {
        match scan {
            ssh::RoutedScan::New(key) => Self::New(key),
            ssh::RoutedScan::Trusted { pinned } => Self::Trusted { pinned },
            ssh::RoutedScan::Changed { pinned, offered } => Self::Changed { pinned, offered },
            ssh::RoutedScan::Refused(failure) => Self::Refused(failure),
        }
    }
}

/// Why a routed scan or probe stopped before an outcome.
#[derive(Debug)]
pub(crate) enum ScanStop {
    /// Jump `leg` failed.
    Jump { leg: usize, failure: JumpFailure },
    /// Jump `leg` and the destination share a pinned key (F-5).
    RouteKeyShared { leg: usize },
    /// The SDK has no route for the host.
    RouteUnknown,
    /// Anything else, already as this app's error.
    Other(Error),
}

#[cfg(target_os = "ios")]
impl From<sheprd_client::Error> for ScanStop {
    fn from(error: sheprd_client::Error) -> Self {
        use sheprd_client::ssh::Error as Ssh;
        match error {
            sheprd_client::Error::Ssh(Ssh::Jump { leg, failure }) => Self::Jump { leg, failure },
            sheprd_client::Error::Ssh(Ssh::RouteKeyShared { leg }) => Self::RouteKeyShared { leg },
            sheprd_client::Error::Ssh(Ssh::RouteUnknown) => Self::RouteUnknown,
            other => Self::Other(Error::Ssh(other.to_string())),
        }
    }
}

impl ScanStop {
    /// The error shown: a route failure's C1.6 text from the route's saved
    /// targets `hops` (first contacted first) and `target`, with its
    /// diagnostic code recorded.
    pub(crate) fn into_error(self, hops: &[String], target: &str) -> Error {
        let message = match self {
            Self::Jump { leg, failure } => {
                let mut message = route_messages::jump(hops, target, leg, failure);
                // This iPad dials the first jump itself: say what to check.
                if let (0, JumpFailure::Session(_), Some(jump)) = (leg, failure, hops.first()) {
                    message.text = reach::explain(&message.text, jump);
                }
                message
            }
            Self::RouteKeyShared { leg } => route_messages::route_key_shared(hops, target, leg),
            Self::RouteUnknown => route_messages::route_unknown(),
            Self::Other(error) => return error,
        };
        crate::diagnostics::record(message.code);
        Error::RouteFailed { text: message.text }
    }
}

/// Scans `target` with `pending`'s options over `saved`. The would-be saved
/// hosts are validated first (F-9): options the commit would refuse never
/// reach a jump.
pub(crate) fn scan(
    saved: &SavedHosts,
    target: String,
    pending: &Pending,
    scanner: impl FnOnce(&RouteSpec) -> std::result::Result<RoutedFound, ScanStop>,
) -> Result<Reply> {
    // Before any look-up of its name, also for a jump on the way to it.
    if crate::shell::demo::is(&target) {
        return Err(Error::Ssh(crate::shell::demo::NO_NETWORK.into()));
    }
    let options = if mutated(Mutant::ScanSavedOptions) {
        saved.options_of(&target)
    } else {
        pending.options(saved, &target)
    };
    let after = routes::pending_after(saved, &target, &options);
    if mutated(Mutant::ScanFirst) {
        let spec = routes::spec(saved, &target, &options).map_err(refused)?;
        let hops = routes::chain(&after, &target).map_err(refused)?;
        let reply = scan_reply(target, options, &spec, &hops, scanner);
        routes::validate(&after).map_err(refused)?;
        return reply;
    }
    routes::validate(&after).map_err(refused)?;
    let spec = routes::spec(saved, &target, &options).map_err(refused)?;
    let hops = routes::chain(&after, &target).map_err(refused)?;
    scan_reply(target, options, &spec, &hops, scanner)
}

/// The reply of ONE scanner call over `spec`; `hops` are the spec's jumps as
/// saved targets, for the texts.
pub(crate) fn scan_reply(
    target: String,
    options: SshOptions,
    spec: &RouteSpec,
    hops: &[String],
    scanner: impl FnOnce(&RouteSpec) -> std::result::Result<RoutedFound, ScanStop>,
) -> Result<Reply> {
    match scanner(spec) {
        Ok(RoutedFound::New(key)) => {
            let fingerprints = join_fingerprints(&key.fingerprints);
            Ok(Reply::Scanned(
                target,
                options,
                HostKeyScan::New(key),
                fingerprints,
            ))
        }
        Ok(RoutedFound::Trusted { pinned }) => Ok(Reply::Scanned(
            target,
            options,
            HostKeyScan::Trusted,
            join_fingerprints(&pinned),
        )),
        Ok(RoutedFound::Changed { pinned, offered }) => Ok(Reply::Mismatch {
            expected: join_fingerprints(&pinned),
            seen: join_fingerprints(&offered),
            target,
            options,
        }),
        Ok(RoutedFound::Refused(failure)) => Ok(Reply::Scanned(
            target,
            options,
            HostKeyScan::Refused(failure),
            String::new(),
        )),
        Err(stop) => Err(stop.into_error(hops, &target)),
    }
}

/// `reply`, or for a host without jumps that was not reached the error that
/// says where the connection stopped.
#[cfg_attr(
    not(any(target_os = "ios", test)),
    allow(dead_code, reason = "the iOS Scan arm asks")
)]
pub(crate) fn staged(reply: Reply, network: &impl stage::Network) -> Result<Reply> {
    match &reply {
        Reply::Scanned(target, options, HostKeyScan::Refused(SshFailure::Unreachable), _)
            if options.jumps.is_empty() =>
        {
            Err(probe_refusal(SshFailure::Unreachable, &[], target, network))
        }
        _ => Ok(reply),
    }
}

/// The error of a Herdr check whose shell command the host refused: its exit
/// says that the command did not run, not what is installed.
#[cfg_attr(
    not(any(target_os = "ios", test)),
    allow(dead_code, reason = "the iOS Authenticate arm asks")
)]
pub(crate) fn check_refused(error: &sheprd_client::Error) -> Option<Error> {
    match error {
        sheprd_client::Error::RemoteCommand(status) => {
            Some(crate::core::host_check::refused(status.code(), b""))
        }
        _ => None,
    }
}

/// Why the sign-in's own connection failed after its scan passed: only a
/// refused key is a refusal of this iPad.
#[cfg_attr(
    not(any(target_os = "ios", test)),
    allow(dead_code, reason = "the iOS Authenticate arm reports it")
)]
pub(crate) fn probe_refusal(
    failure: SshFailure,
    hops: &[String],
    target: &str,
    network: &impl stage::Network,
) -> Error {
    let stage = || stage::find(target, network);
    match connect_scan::refusal(HostKeyScan::Refused(failure), hops, target, stage) {
        Err(error) => error,
        // A refusal never passes the gate.
        Ok(()) => Error::UntrustedHost,
    }
}

/// A refused route, with its diagnostic code.
fn refused(error: RouteError) -> Error {
    crate::diagnostics::record("route_options_invalid");
    Error::Route(error)
}

#[cfg(target_os = "ios")]
pub(crate) fn execute(job: Job) -> Result<Reply> {
    match job {
        Job::Load => load_reply(store()),
        Job::SaveFailure => Err(Error::Storage(std::io::Error::other(
            "Developer-injected save failure; saved hosts unchanged",
        ))),
        Job::Scan(target, pending) => {
            // Saved hosts give the jumps, their pin names and chains only.
            let saved = store()?.load_hosts()?;
            let reply = scan(&saved, target, &pending, |spec| {
                ssh::scan_host_key_routed(spec)
                    .map(RoutedFound::from)
                    .map_err(ScanStop::from)
            })?;
            staged(reply, &stage::System)
        }
        Job::Trust(target, key, name, pending) => {
            let store = store()?;
            let saved = store.load_hosts()?;
            let baseline = Baseline::of(&saved, &target);
            let options = pending.options(&saved, &target);
            // The owner is saved first, then the key is pinned under its pin
            // name, between two trust-revision bumps (`hosts/commit.rs`).
            let hosts =
                store.save_and_trust(&target, name.as_deref(), &options, &key, &baseline)?;
            Ok(Reply::Saved(
                hosts,
                store.fingerprints_named(key.pin_name())?,
            ))
        }
        Job::Authenticate(target, name, pending) => {
            let store = store()?;
            let saved = store.load_hosts()?;
            let baseline = Baseline::of(&saved, &target);
            let options = pending.options(&saved, &target);
            // The same checks as the Scan arm, before anything is dialed (F-9).
            let after = routes::pending_after(&saved, &target, &options);
            routes::validate(&after).map_err(refused)?;
            let spec = routes::spec(&saved, &target, &options).map_err(refused)?;
            let hops = routes::chain(&after, &target).map_err(refused)?;
            // Scan sends no credentials. The authenticated probe independently checks
            // pins on its new connection, closing the scan/connect race.
            let found = ssh::scan_host_key_routed(&spec)
                .map(RoutedFound::from)
                .map_err(|error| ScanStop::from(error).into_error(&hops, &target))?;
            connect_scan::refusal(found.into_scan(), &hops, &target, || {
                stage::find(&target, &stage::System)
            })?;
            let probe = ssh::probe_host_routed("default", &spec).map_err(|error| {
                check_refused(&error)
                    .unwrap_or_else(|| ScanStop::from(error).into_error(&hops, &target))
            })?;
            if let ssh::HostProbe::SshFailed(failure) = probe {
                return Err(probe_refusal(failure, &hops, &target, &stage::System));
            }
            let mut facts = probe_facts(&probe);
            // Typed options are saved only after the sign-in; `Saved` keeps
            // what is stored (F-4 option B).
            let options = match &pending {
                Pending::Typed(options) => Some(options),
                Pending::Saved => None,
            };
            let hosts = store.save_host(&target, name.as_deref(), options, Some(&baseline))?;
            crate::settings::key_memory::signed_in(&store.root, &target);
            // The SDK's probe has one answer for no Herdr, a Herdr 1 that did
            // not answer and a check for Herdr 2 that failed, and it does not know
            // every place Herdr 2 can be (`core/remote_core.rs`). Saved by now, the
            // host can be asked which it is; a failure leaves that answer.
            if !facts.herdr1 && !facts.herdr2 {
                let there = crate::core::host_check::found(&target).unwrap_or_default();
                facts.herdr2 = there.herdr2;
                facts.silent = there.herdr1;
            }
            Ok(Reply::SignedIn(
                hosts,
                format!("SSH authenticated: {probe:?}"),
                facts,
            ))
        }
        Job::Delete(target) => {
            let store = store()?;
            let hosts = store.delete(&target, crate::core::workspace_root().as_deref())?;
            // Its ET setting goes too, and its ET sessions end (E2a).
            crate::et::settings::forget(&store.root, &target);
            if let Err(error) = crate::core::running_only::set(&store.root, &target, false) {
                tracing::warn!(%error, "running-only choice of a deleted host not removed");
            }
            Ok(Reply::Deleted(hosts, target))
        }
        Job::Import(text) => {
            let (hosts, added) = store()?.import(&text)?;
            Ok(Reply::Imported(hosts, added.text()))
        }
    }
}

impl Setup {
    #[cfg(any(target_os = "ios", test))]
    pub(crate) fn saved_name(&self, target: &str) -> Option<&str> {
        self.host_names.get(target).map(String::as_str)
    }

    #[cfg(any(target_os = "ios", test))]
    pub(crate) fn host_name(&self, target: &str) -> HostName {
        let demo = crate::shell::demo::name(target);
        HostName::with_saved(target, self.saved_name(target).or(demo))
    }

    /// The saved options of `target`, if it has any.
    #[cfg_attr(not(test), allow(dead_code, reason = "the U1 Hosts sheet reads them"))]
    pub(crate) fn saved_options(&self, target: &str) -> Option<&SshOptions> {
        self.host_options.get(target)
    }

    /// The saved hosts as last loaded or changed.
    pub(crate) fn saved(&self) -> SavedHosts {
        SavedHosts {
            targets: self.hosts.clone(),
            selected: self.target.clone(),
            names: self.host_names.clone(),
            ssh_options: self.host_options.clone(),
        }
    }

    fn set_hosts(&mut self, hosts: SavedHosts) {
        self.load_failed = false;
        self.target = hosts.selected;
        self.hosts = hosts.targets;
        self.host_names = hosts.names;
        self.host_options = hosts.ssh_options;
    }

    pub(crate) fn apply(&mut self, reply: Result<Reply>) {
        self.busy = false;
        if std::mem::take(&mut self.loading) {
            self.loaded = true;
            self.load_failed = reply.is_err();
        }
        match reply {
            Err(e) => {
                crate::diagnostics::record("setup_error");
                self.status = e.to_string();
                self.pending = None;
            }
            Ok(Reply::Loaded(target, fingerprints)) => {
                self.target = target;
                self.fingerprints = fingerprints;
                self.status = "Enter user@host[:port], then scan the host key.".into();
            }
            Ok(Reply::Hosts(hosts, fingerprints)) => {
                self.apply(Ok(Reply::Loaded(hosts.selected.clone(), fingerprints)));
                self.set_hosts(hosts);
                self.status = "Saved hosts loaded. Select a host or enter a new target.".into();
            }
            Ok(Reply::Scanned(target, _, scan, fingerprints)) => {
                self.target = target.clone();
                self.fingerprints = fingerprints;
                self.pending = None;
                match scan {
                    HostKeyScan::New(key) => {
                        self.pending = Some((target, key));
                        self.status =
                            "Compare this fingerprint on the host before tapping Trust.".into();
                    }
                    HostKeyScan::Trusted => {
                        self.status = "Pinned host key verified.".into();
                    }
                    HostKeyScan::Refused(failure) => {
                        self.status = format!(
                            "Host refused: {failure:?}. No key trusted or credentials sent."
                        );
                    }
                }
            }
            Ok(Reply::Mismatch { target, .. }) => {
                self.target = target;
                self.fingerprints.clear();
                self.pending = None;
                self.status = "Host key changed. Refused; nothing was trusted.".into();
            }
            Ok(Reply::Saved(hosts, fingerprints)) => {
                self.set_hosts(hosts);
                self.pending = None;
                self.fingerprints = fingerprints;
                self.status = "Host key trusted and connection saved.".into();
            }
            Ok(Reply::Authenticated(hosts, message) | Reply::SignedIn(hosts, message, _)) => {
                self.set_hosts(hosts);
                self.status = message;
            }
            Ok(Reply::Deleted(hosts, target)) => {
                let name = self.host_names.get(&target).cloned().unwrap_or(target);
                self.set_hosts(hosts);
                self.pending = None;
                self.fingerprints.clear();
                self.status = format!("Deleted {name}.");
            }
            Ok(Reply::Imported(hosts, message)) => {
                self.set_hosts(hosts);
                self.status = message;
            }
        }
    }
}

// Deliberately no credential regeneration in P2. A host key is forgotten
// with its saved host, or when a write leaves its pin name without a saved
// owner (`hosts/commit.rs`).

#[cfg(test)]
mod tests;

// Host UI adapter tests never access a real credential store or host.
#[cfg(all(test, not(target_os = "ios")))]
pub(crate) fn execute(_: Job) -> Result<Reply> {
    Err(Error::Ssh(
        "native setup is unavailable in host UI tests".into(),
    ))
}
