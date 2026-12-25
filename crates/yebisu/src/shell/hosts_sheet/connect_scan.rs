//! The host-key check before a connect (C1.7 connect sites: the Herdr 1
//! terminal in `terminal_view.rs`, Herdr 2 in `core.rs`, a forward in
//! `forwards/worker.rs`). A saved host with jumps or a HostKeyAlias is
//! scanned through its saved route, under its saved pin name, as Add host
//! scanned it (the `setup.rs` Scan arm): a host with jumps is never scanned
//! directly, because this iPad may not reach it, and an alias's pins are not
//! under the target's own name. Any other host keeps the direct scan. The connect
//! itself resolves the SDK's route table and checks the pins again; this
//! check decides whether to dial and what a failure says.
use super::connect_errors::stop_error;
use crate::{
    Error, Result,
    hosts::{
        SavedHosts, authentication_gate,
        mutants::{Mutant, mutated},
        reach, routes,
        stage::{self, Stage},
    },
    setup::{RoutedFound, ScanStop},
};
use sheprd_client::ssh::{HostKeyScan, RouteSpec, SshFailure};

/// The scan a connect to a target asks for.
#[derive(Debug)]
pub(crate) enum Plan {
    /// No saved jumps and no alias: the target itself, as before routes.
    Direct,
    /// Saved jumps or an alias: the saved route, with its jumps (none for an
    /// alias alone) as saved targets, first contacted first, for the failure
    /// texts.
    Routed { spec: RouteSpec, hops: Vec<String> },
}

/// The two scans a check can ask for: the SDK's in the app, a recorder in
/// tests.
pub(crate) trait Scanner {
    /// Scans `target` itself.
    fn direct(&self, target: &str) -> std::result::Result<HostKeyScan, ScanStop>;
    /// Scans `spec`'s destination through its jumps.
    fn routed(&self, spec: &RouteSpec) -> std::result::Result<RoutedFound, ScanStop>;
    /// Where a connection to `target`, which was not reached, stopped.
    fn stage(&self, target: &str) -> Option<Stage>;
}

/// `target`'s plan over `saved`. A saved route that no longer holds is
/// refused before anything is scanned.
pub(crate) fn plan(saved: &SavedHosts, target: &str) -> Result<Plan> {
    let hops = routes::chain(saved, target).map_err(Error::Route)?;
    let options = saved.options_of(target);
    if (hops.is_empty() && options.host_key_alias.is_none()) || mutated(Mutant::ConnectScanDirect) {
        return Ok(Plan::Direct);
    }
    let spec = routes::spec(saved, target, &options).map_err(Error::Route)?;
    Ok(Plan::Routed { spec, hops })
}

/// Ok only when `target`'s key is the trusted one, after ONE scan as `plan`
/// asks. A failure at a jump has its C1.6 text, naming the jump.
pub(crate) fn gate(saved: &SavedHosts, target: &str, scanner: &impl Scanner) -> Result<()> {
    match plan(saved, target)? {
        Plan::Direct => {
            let scan = scanner
                .direct(target)
                .map_err(|stop| stop_error(stop, &[], target))?;
            refusal(scan, &[], target, || scanner.stage(target))
        }
        Plan::Routed { spec, hops } => {
            let found = scanner
                .routed(&spec)
                .map_err(|stop| stop_error(stop, &hops, target))?;
            refusal(found.into_scan(), &hops, target, || scanner.stage(target))
        }
    }
}

/// A scan's outcome as a connect and a sign-in read it: only a trusted key
/// passes. A new, changed or refused key is an untrusted host; a host that
/// was not reached keeps its own failure, and is no key failure. `stage` says
/// where the connection to a host without jumps stopped; it chooses the text.
pub(crate) fn refusal(
    scan: HostKeyScan,
    hops: &[String],
    target: &str,
    stage: impl FnOnce() -> Option<Stage>,
) -> Result<()> {
    match scan {
        HostKeyScan::Refused(failure)
            if failure != SshFailure::HostKey && !mutated(Mutant::ConnectRefusalAsKey) =>
        {
            let failure = Error::Ssh(match failure {
                SshFailure::Unreachable if hops.is_empty() => reach::stopped(target, stage()),
                failure => reach::scan_failure(failure),
            });
            Err(stop_error(ScanStop::Other(failure), hops, target))
        }
        scan => authentication_gate(&scan),
    }
}

/// The SDK's scans.
#[cfg(target_os = "ios")]
pub(crate) struct Sdk;

#[cfg(target_os = "ios")]
impl Scanner for Sdk {
    fn direct(&self, target: &str) -> std::result::Result<HostKeyScan, ScanStop> {
        sheprd_client::ssh::scan_host_key(target).map_err(ScanStop::from)
    }

    fn routed(&self, spec: &RouteSpec) -> std::result::Result<RoutedFound, ScanStop> {
        sheprd_client::ssh::scan_host_key_routed(spec)
            .map(RoutedFound::from)
            .map_err(ScanStop::from)
    }

    fn stage(&self, target: &str) -> Option<Stage> {
        stage::find(target, &stage::System)
    }
}

/// The check before every connect: `gate` over the hosts as saved, which the
/// route table was published from. Blocks on the file and the network: call
/// it off the UI thread.
#[cfg(target_os = "ios")]
pub(crate) fn check(target: &str) -> Result<()> {
    let saved = crate::setup::store()?.load_hosts()?;
    gate(&saved, target, &Sdk)
}

/// The desktop scan, which host tests reach when they dial without a test
/// client. Off iOS no route table exists (C2.7), so every host is direct.
#[cfg(not(target_os = "ios"))]
struct Desktop;

#[cfg(not(target_os = "ios"))]
impl Scanner for Desktop {
    fn direct(&self, target: &str) -> std::result::Result<HostKeyScan, ScanStop> {
        sheprd_client::ssh::scan_host_key(target)
            .map_err(|error| ScanStop::Other(Error::Ssh(error.to_string())))
    }

    fn routed(&self, _: &RouteSpec) -> std::result::Result<RoutedFound, ScanStop> {
        Err(ScanStop::RouteUnknown)
    }

    fn stage(&self, target: &str) -> Option<Stage> {
        stage::find(target, &stage::System)
    }
}

/// `check` off iOS: host tests only, with no saved hosts.
#[cfg(not(target_os = "ios"))]
pub(crate) fn check(target: &str) -> Result<()> {
    gate(&SavedHosts::default(), target, &Desktop)
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "connect_scan_tests.rs"]
mod tests;
