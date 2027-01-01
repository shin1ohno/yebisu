//! New space asks a picked host which Herdr versions it has. A check that
//! could not reach the host is a failure with its reason, never "no Herdr"
//! (issue 186), and what the last check found is shown at once while the
//! next one runs (issue 250). A check starts programs on the host, so what one
//! found is not asked again for [`KEPT`] (issue 292).
use super::super::HerdrKind;
use crate::hosts::key_refused;
use gpui::{Context, Task};
use sheprd_client::ssh::HostProbe;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

/// The Herdr versions a host has, or why they could not be read.
pub(super) type Checked = Result<Vec<HerdrKind>, String>;

/// How long a host's answer is used without asking again.
pub(super) const KEPT: Duration = Duration::from_secs(60);

/// Longest reason shown; the text can come from the SSH library.
const REASON_LIMIT: usize = 200;

/// What a finished check says. `core` looks for Herdr 2 alone and is asked
/// only when `primary` did not find it already.
#[cfg_attr(
    not(any(target_os = "ios", test)),
    allow(dead_code, reason = "only the iPad checks a host")
)]
pub(super) fn checked(
    host: &str,
    primary: Result<HostProbe, String>,
    core: impl FnOnce() -> Result<bool, String>,
) -> Checked {
    let shown = |reason: &str| shown(&key_refused::explain(reason, host));
    let (herdr1, herdr2) = match primary.map_err(|reason| shown(&reason))? {
        HostProbe::SshFailed(failure) => return Err(shown(&failure.to_string())),
        HostProbe::Running | HostProbe::Stopped => (true, false),
        #[cfg(target_os = "ios")]
        HostProbe::CoreAvailable | HostProbe::OutdatedCoreAvailable => (false, true),
        HostProbe::Missing | HostProbe::Outdated => (false, false),
    };
    let mut kinds = Vec::new();
    if herdr1 {
        kinds.push(HerdrKind::Herdr1);
    }
    match if herdr2 { Ok(true) } else { core() } {
        Ok(true) => kinds.push(HerdrKind::Herdr2),
        Ok(false) => {}
        // Herdr 1 answered: that much is known.
        Err(reason) if herdr1 => {
            tracing::warn!(reason = %shown(&reason), "Herdr 2 check failed");
        }
        Err(reason) => return Err(shown(&reason)),
    }
    Ok(kinds)
}

/// Why the probe gave no answer. A host without `/bin/sh` refused the command
/// itself (issue 440): its exit status alone would tell the user nothing.
#[cfg_attr(
    not(any(target_os = "ios", test)),
    allow(dead_code, reason = "only the iPad checks a host")
)]
pub(super) fn probe_reason(error: &sheprd_client::Error) -> String {
    crate::setup::check_refused(error)
        .map_or_else(|| error.to_string(), |refused| refused.to_string())
}

/// One bounded line without control characters.
fn shown(reason: &str) -> String {
    reason
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(REASON_LIMIT)
        .collect()
}

/// What the last finished check of each host found, while the app runs.
#[derive(Debug, Default)]
pub(crate) struct KnownKinds(BTreeMap<String, (Instant, Vec<HerdrKind>)>);

impl KnownKinds {
    pub(super) fn record(&mut self, host: &str, kinds: &[HerdrKind], now: Instant) {
        if kinds.is_empty() {
            self.0.remove(host);
        } else {
            self.0.insert(host.to_owned(), (now, kinds.to_vec()));
        }
    }

    pub(super) fn of(&self, host: &str) -> &[HerdrKind] {
        self.0.get(host).map_or(&[], |(_, kinds)| kinds)
    }

    /// Whether `host` answered lately enough not to be asked again.
    pub(super) fn fresh(&self, host: &str, now: Instant) -> bool {
        self.0
            .get(host)
            .is_some_and(|(at, _)| now.saturating_duration_since(*at) < KEPT)
    }

    pub(crate) fn forget(&mut self, host: &str) {
        self.0.remove(host);
    }
}

/// A test's check of a host, in place of the SSH one.
#[cfg(test)]
pub(crate) struct TestCheck(pub(super) Box<StartCheck>);

#[cfg(test)]
type StartCheck = dyn Fn(&str) -> Task<Checked>;

#[cfg(test)]
impl std::fmt::Debug for TestCheck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TestCheck")
    }
}

/// Starts the check of `host` off the UI thread; `None` where nothing can be
/// checked (host tests without their own check, the Simulator's mock core).
#[allow(
    unused_variables,
    reason = "each build uses its own: the test's check, or SSH on the iPad"
)]
pub(super) fn start(
    state: &super::super::Herdr2State,
    host: &str,
    cx: &Context<crate::app::Smoke>,
) -> Option<Task<Checked>> {
    #[cfg(test)]
    {
        state.test_check.as_ref().map(|check| (check.0)(host))
    }
    #[cfg(all(target_os = "ios", not(test)))]
    {
        if cfg!(target_abi = "sim") && std::env::var_os("YEBISU_CORE_QA").is_some() {
            return None;
        }
        let host = host.to_owned();
        Some(cx.background_executor().spawn(async move {
            checked(
                &host,
                sheprd_client::ssh::probe_host(&host, super::super::HERDR2_SESSION)
                    .map_err(|error| probe_reason(&error)),
                || crate::core::host_check::installed(&host).map_err(|error| error.to_string()),
            )
        }))
    }
    #[cfg(not(any(target_os = "ios", test)))]
    None
}
