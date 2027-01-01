//! What the tests of other modules ask this one, moved unchanged out of
//! `core.rs` to keep it under the 1,000-line rule.
use super::{discovery, escape, host_check::HERDR1_CHECK, poll, remote_core, vacate};

pub(crate) fn listed_spaces(output: &[u8]) -> std::collections::BTreeSet<String> {
    poll::listed_spaces(output)
}

pub(crate) fn running_spaces(output: &[u8]) -> std::collections::BTreeSet<String> {
    poll::running_spaces(output)
}

/// The scripts of this module that a host runs, for `remote_sh_tests.rs`.
pub(crate) fn remote_scripts() -> Vec<(&'static str, String)> {
    let expect = vacate::Expect::seen("c0ffee".into(), None);
    let elsewhere = escape::Elsewhere {
        session: "space-1".into(),
        core_id: "c0ffee".into(),
        address: "t1".into(),
    };
    vec![
        ("discovery", discovery::script(false)),
        ("Herdr 2 path", remote_core::path_script()),
        ("discovery feed", discovery::script(true)),
        ("Herdr 2 check", remote_core::installed_script()),
        ("Herdr 1 check", HERDR1_CHECK.to_owned()),
        (
            "space stop",
            vacate::stop_command("space-1", &expect).unwrap_or_else(|e| panic!("stop: {e}")),
        ),
        (
            "connect",
            remote_core::connect_script("default").unwrap_or_else(|e| panic!("{e}")),
        ),
        (
            "Esc elsewhere",
            escape::command(&elsewhere).unwrap_or_else(|e| panic!("{e}")),
        ),
    ]
}
