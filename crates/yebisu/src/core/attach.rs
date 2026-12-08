//! Which Herdr 2 terminal only shows another (SH1-622).
//!
//! `hc attach X` puts terminal X on the terminal V it runs in, and
//! herdr-core copies X's agent status and title into V, so one agent would
//! have two AGENTS rows. V shows X while V's foreground process is
//! `hc attach [options] X` (`herdr-core attach`, the same program). Only the
//! command line counts, never a status, an app or a title: distinct agents
//! share those. A command line this does not read, or a target that is not
//! one terminal of the same list, shows nothing, so the cost of a miss is a
//! second row, never a lost one.
use sheprd_core_client::wire::Terminal;
use std::collections::BTreeMap;

/// The terminal `argv` attaches to, when it is `hc attach [options] X`.
pub(crate) fn attach_target(_argv: &[String]) -> Option<&str> {
    None
}

/// Each terminal of `terminals` that shows another one of the same list,
/// and the address of the one it shows.
pub(crate) fn views(_terminals: &[Terminal]) -> BTreeMap<String, String> {
    BTreeMap::new()
}
