//! U1: the live summary under the SSH options field (plan 3.9, C1.8). Pure:
//! `ssh_options::parse` and `routes::spec` over the saved hosts with the
//! typed route, no I/O, on every keystroke. Every hop is shown as its saved
//! `user@host[:port]`; the saved hosts reach this module without display
//! names, so none can appear.
use crate::{
    hosts::{
        SavedHosts,
        routes::{self, RouteError},
        ssh_options::{self, OptionError},
    },
    setup::Setup,
    shell::add_host::TypedOptions,
};
use herdr_ssh::Target;

/// What the sheet shows under the field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Summary {
    pub(crate) options: TypedOptions,
    /// The summary line, or the refusal reason.
    pub(crate) text: String,
    /// The resolved chain, first contacted first, as saved targets.
    pub(crate) chain: Vec<String>,
    /// Other saved hosts whose route this save changes.
    pub(crate) also: Vec<String>,
}

impl Summary {
    pub(crate) fn alias(&self) -> bool {
        self.options
            .valid()
            .is_some_and(|options| options.host_key_alias.is_some())
    }

    fn refused(code: &'static str, text: String) -> Self {
        Self {
            options: TypedOptions::Refused {
                code,
                text: text.clone(),
            },
            text,
            chain: Vec::new(),
            also: Vec::new(),
        }
    }
}

/// The saved hosts the sheet checks a route against: targets, selection and
/// options from `setup`. Display names are left out on purpose (B2).
pub(crate) fn saved_hosts(setup: &Setup) -> SavedHosts {
    let mut saved = SavedHosts {
        targets: setup.hosts.clone(),
        selected: setup.target.clone(),
        names: Default::default(),
        ssh_options: setup
            .hosts
            .iter()
            .filter_map(|target| {
                setup
                    .saved_options(target)
                    .map(|options| (target.clone(), options.clone()))
            })
            .collect(),
    };
    add_qa_fixture(&mut saved, qa_fixture_enabled());
    saved
}

/// YT-11's saved hosts (a Simulator QA launch only): the fixture jump
/// `qa@qa-alpha.invalid` and `sh1@pro-dev.home.local`, which the test calls
/// by its display name `pro-dev`. They exist for the summary and the jump
/// lines of the sheet; nothing is written.
pub(crate) const QA_FIXTURE_TARGETS: [&str; 2] = ["qa@qa-alpha.invalid", "sh1@pro-dev.home.local"];

fn qa_fixture_enabled() -> bool {
    #[cfg(all(target_os = "ios", target_abi = "sim"))]
    {
        std::env::var_os("YEBISU_SSH_OPTIONS_QA").is_some()
    }
    #[cfg(not(all(target_os = "ios", target_abi = "sim")))]
    {
        false
    }
}

pub(crate) fn add_qa_fixture(saved: &mut SavedHosts, enabled: bool) {
    if !enabled {
        return;
    }
    for target in QA_FIXTURE_TARGETS {
        if !saved.targets.iter().any(|saved| saved == target) {
            saved.targets.push(target.to_owned());
        }
    }
}

/// The summary of `text` typed for `host` over `saved`.
pub(crate) fn summarize(saved: &SavedHosts, host: &str, text: &str) -> Summary {
    let host = host.trim();
    let options = match ssh_options::parse(text, &saved.targets, host) {
        Ok(options) => options,
        Err(error) => return Summary::refused(error.code(), error.text()),
    };
    let after = routes::pending_after(saved, host, &options);
    let chain = match routes::chain(&after, host) {
        Ok(chain) => chain,
        Err(error) => return route_refused(&error, host, &[]),
    };
    let pin_name = if Target::parse(host).is_ok() {
        // The whole would-be saved set, as the Scan arm checks it first
        // (F-9): a save that breaks another host's route is refused here.
        if let Err(error) = routes::validate(&after) {
            return route_refused(&error, host, &chain);
        }
        match routes::spec(saved, host, &options) {
            Ok(spec) => Some(spec.pin_name().as_str().to_owned()),
            Err(error) => return route_refused(&error, host, &chain),
        }
    } else {
        // No host yet: the route alone, and the alias when one is typed.
        options
            .host_key_alias
            .as_ref()
            .map(|alias| alias.as_str().to_owned())
    };
    let also = routes::changed(saved, &after)
        .into_iter()
        .filter(|target| target != host)
        .collect();
    Summary {
        text: line(&chain, pin_name.as_deref()),
        options: TypedOptions::Valid(options),
        chain,
        also,
    }
}

/// "Through a, then b · key checked as n", "Direct · key checked as n".
fn line(chain: &[String], pin_name: Option<&str>) -> String {
    let route = if chain.is_empty() {
        "Direct".to_owned()
    } else {
        format!("Through {}", chain.join(", then "))
    };
    match pin_name {
        Some(name) => format!("{route} · key checked as {name}"),
        None => route,
    }
}

/// A route the saved hosts would refuse: the C1.1 code, and its reason.
/// The reason names the typed host's route in C1.1's words; a break in
/// another saved host's route keeps the text that names that host.
fn route_refused(error: &RouteError, host: &str, chain: &[String]) -> Summary {
    let (code, own) = match error {
        RouteError::UnknownJump { jump, .. } => (
            "unknown-hop",
            Some(OptionError::UnknownHop { hop: jump.clone() }),
        ),
        RouteError::Cycle { .. } => (
            "repeat",
            Some(OptionError::Repeat {
                target: host.to_owned(),
            }),
        ),
        RouteError::TooManyJumps { .. } => ("too-many-jumps", Some(OptionError::TooManyJumps)),
        RouteError::Repeat { .. } => (
            "repeat",
            Some(OptionError::Repeat {
                target: repeated(chain, host),
            }),
        ),
        RouteError::SelfJump { .. } => ("self-jump", Some(OptionError::SelfJump)),
        RouteError::RepeatPinName { pin_name, .. } => (
            "repeat-pin-name",
            Some(OptionError::RepeatPinName {
                pin_name: pin_name.clone(),
            }),
        ),
        // Shared keys are checked against the pins at Trust, not by name;
        // a spec refusal after the checks above has no row of its own
        // [推測: the nearest rows, "repeat-pin-name" and "repeat"].
        RouteError::KeyShared { .. } => ("repeat-pin-name", None),
        RouteError::Spec(_) => ("repeat", None),
    };
    let text = match own {
        Some(own) if route_target(error) == Some(host) => own.text(),
        _ => error.to_string(),
    };
    Summary::refused(code, text)
}

/// The saved target whose route `error` breaks.
fn route_target(error: &RouteError) -> Option<&str> {
    match error {
        RouteError::UnknownJump { target, .. }
        | RouteError::Cycle { target }
        | RouteError::TooManyJumps { target }
        | RouteError::Repeat { target }
        | RouteError::SelfJump { target }
        | RouteError::RepeatPinName { target, .. }
        | RouteError::KeyShared { target, .. } => Some(target),
        RouteError::Spec(_) => None,
    }
}

/// The first element of `chain ++ [host]` whose host and port an earlier
/// one already has; `host` when none parses as repeated.
fn repeated(chain: &[String], host: &str) -> String {
    let mut seen: Vec<Target> = Vec::new();
    for element in chain.iter().map(String::as_str).chain([host]) {
        let Ok(parsed) = Target::parse(element) else {
            continue;
        };
        if seen
            .iter()
            .any(|earlier| earlier.host == parsed.host && earlier.port == parsed.port)
        {
            return element.to_owned();
        }
        seen.push(parsed);
    }
    host.to_owned()
}

/// The `via` part of a Hosts row: " · via a → b", or nothing for a direct
/// host or a route that does not resolve.
pub(crate) fn via(saved: &SavedHosts, target: &str) -> String {
    match routes::chain(saved, target) {
        Ok(chain) if !chain.is_empty() => format!(" · via {}", chain.join(" → ")),
        _ => String::new(),
    }
}

/// The field's text for a saved host: its options as `render` writes them.
pub(crate) fn saved_text(setup: &Setup, target: &str) -> String {
    setup
        .saved_options(target)
        .map(ssh_options::render)
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "options_summary_tests.rs"]
mod tests;
