//! Which failures belong to one request or one pane, and which end the link.
//!
//! herdr-core answers a request it cannot serve with a refusal: a shell that
//! does not start, a terminal of an added machine that does not answer. The
//! session, its other panes and its other tabs are fine then, so the user is
//! told and the worker goes on. Only a lost or broken link ends it.
use crate::{core::other_machine, shell::herdr2_frame::session::one_line};
use sheprd_core_client::Error;

/// Whether `error` is about one request: the core refused it or did not
/// answer it in time. The link itself is checked on every pass (`is_lost`).
pub(super) fn one_request(error: &crate::Error) -> bool {
    matches!(
        error,
        crate::Error::Core(Error::Refused { .. } | Error::Timeout(_) | Error::Busy)
    )
}

/// Whether `error` is about the terminal `address` alone. A core that does
/// not answer for its own terminal in time is a link in trouble; one that
/// waits for another machine is not.
pub(super) fn one_pane(address: &str, error: &Error) -> bool {
    match error {
        Error::Refused { .. } => true,
        Error::Timeout(_) | Error::FirstPaintTimeout => other_machine(address).is_some(),
        _ => false,
    }
}

/// `error` as one bounded line: a refusal carries the host's own words.
pub(super) fn said(error: &impl std::fmt::Display) -> String {
    one_line(&error.to_string())
}

/// How a close goes on after herdr-core did not end the terminal `address`.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Unended {
    /// It has no program any more: closed.
    Gone,
    /// It is on another machine that did not confirm. Its pane closes here,
    /// as a view of it, and the user reads this.
    ClosedHere(String),
    /// It may still run on this core: its pane stays.
    Kept,
}

pub(super) fn unended(address: &str, error: &Error) -> Unended {
    if let Error::Refused {
        kind: Some(kind), ..
    } = error
        && matches!(kind.as_str(), "finished" | "not_found")
    {
        return Unended::Gone;
    }
    match other_machine(address) {
        Some((machine, _)) if one_pane(address, error) => Unended::ClosedHere(one_line(&format!(
            "Closed here only; the program may still run on {}: {}",
            machine_name(machine),
            said(error)
        ))),
        _ => Unended::Kept,
    }
}

/// An added machine's name for a message: the host chose it.
pub(super) fn machine_name(machine: &str) -> String {
    let name = one_line(machine).chars().take(40).collect::<String>();
    if name.is_empty() {
        "the other machine".into()
    } else {
        name
    }
}

#[cfg(test)]
#[path = "failure_tests.rs"]
mod tests;
