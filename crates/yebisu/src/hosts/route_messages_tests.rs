//! YT-10: every route failure of C1.6 gives its text with the hops' saved
//! targets and a listed diagnostic code; no display name and no server text
//! can reach a text.
use super::route_messages::{
    Message, jump, line_too_long, route_key_shared, route_unknown, through,
};
use herdr_ssh::{Failure, JumpFailure};

const J1: &str = "sh1@pro-dev.home.local";
const J2: &str = "alex@[fe80::1]:2200";
const HOST: &str = "alex@box.home.local:2222";

fn hops() -> Vec<String> {
    vec![J1.to_owned(), J2.to_owned()]
}

#[test]
fn every_jump_failure_row_names_the_saved_hops() {
    let rows: &[(usize, JumpFailure, &str, &str)] = &[
        (
            0,
            JumpFailure::Session(Failure::HostKeyUnknown),
            "sh1@pro-dev.home.local has no trusted host key on this iPad. Open sh1@pro-dev.home.local in Hosts and trust its key.",
            "route_jump_host_key",
        ),
        (
            1,
            JumpFailure::Session(Failure::HostKeyChanged),
            "alex@[fe80::1]:2200's host key changed. Nothing was sent past alex@[fe80::1]:2200.",
            "route_jump_host_key",
        ),
        (
            0,
            JumpFailure::Session(Failure::Auth),
            "sh1@pro-dev.home.local refused this iPad's key.",
            "route_jump_auth",
        ),
        (
            0,
            JumpFailure::Session(Failure::Unreachable),
            "sh1@pro-dev.home.local is unreachable.",
            "route_jump_unreachable",
        ),
        (
            1,
            JumpFailure::Session(Failure::Unreachable),
            "alex@[fe80::1]:2200 is unreachable from sh1@pro-dev.home.local.",
            "route_jump_unreachable",
        ),
        (
            1,
            JumpFailure::Session(Failure::Timeout),
            "alex@[fe80::1]:2200 did not answer in time from sh1@pro-dev.home.local.",
            "route_jump_unreachable",
        ),
        (
            0,
            JumpFailure::Session(Failure::Timeout),
            "sh1@pro-dev.home.local did not answer in time.",
            "route_jump_unreachable",
        ),
        (
            0,
            JumpFailure::Prohibited,
            "sh1@pro-dev.home.local does not allow forwarding for this iPad. Install the line for sh1@pro-dev.home.local shown under SSH options.",
            "route_jump_prohibited",
        ),
        (
            0,
            JumpFailure::NextUnreachable,
            "sh1@pro-dev.home.local could not reach alex@[fe80::1]:2200 ([fe80::1]:2200).",
            "route_jump_next_unreachable",
        ),
        (
            1,
            JumpFailure::NextUnreachable,
            "alex@[fe80::1]:2200 could not reach alex@box.home.local:2222 (box.home.local:2222).",
            "route_jump_next_unreachable",
        ),
        (
            1,
            JumpFailure::ChannelRefused,
            "alex@[fe80::1]:2200 refused the connection to alex@box.home.local:2222.",
            "route_jump_channel",
        ),
        (
            0,
            JumpFailure::ChannelTimeout,
            "sh1@pro-dev.home.local did not open the connection to alex@[fe80::1]:2200 in time.",
            "route_jump_channel",
        ),
    ];
    for (leg, failure, text, code) in rows {
        assert_eq!(
            jump(&hops(), HOST, *leg, *failure),
            Message {
                text: (*text).to_owned(),
                code: *code
            },
            "{leg} {failure:?}"
        );
    }
}

#[test]
fn the_route_level_rows_and_the_destination_suffix() {
    assert_eq!(
        route_unknown(),
        Message {
            text: "This host's route is not loaded. Close and reopen Hosts.".into(),
            code: "route_unknown"
        }
    );
    assert_eq!(
        route_key_shared(&hops(), HOST, 1),
        Message {
            text: "alex@[fe80::1]:2200 has the same host key as alex@box.home.local:2222. This route is refused.".into(),
            code: "route_key_shared"
        }
    );
    assert_eq!(
        through("the host is unreachable", &hops()),
        "the host is unreachable (through alex@[fe80::1]:2200)"
    );
    assert_eq!(
        through("the host is unreachable", &[]),
        "the host is unreachable"
    );
    assert!(line_too_long(J1).starts_with("The line for sh1@pro-dev.home.local is too long"));
}

/// Every text is built from the typed failure and the saved targets: with
/// display names that differ from every target and a hop that looks like
/// server text, nothing but the template and the hop strings appears.
#[test]
fn no_display_name_and_no_server_text_reach_a_text() {
    let names = ["Pro Dev", "Box", "pr\u{43e}-dev"];
    let failures = [
        JumpFailure::Session(Failure::Auth),
        JumpFailure::Session(Failure::Cancelled),
        JumpFailure::Session(Failure::HostKeyChanged),
        JumpFailure::Session(Failure::HostKeyUnknown),
        JumpFailure::Session(Failure::Protocol),
        JumpFailure::Session(Failure::Timeout),
        JumpFailure::Session(Failure::Unreachable),
        JumpFailure::ChannelRefused,
        JumpFailure::ChannelTimeout,
        JumpFailure::NextUnreachable,
        JumpFailure::Prohibited,
    ];
    // `CODES` is private to diagnostics.rs: an unlisted code is dropped there.
    let codes = include_str!("../diagnostics.rs");
    for failure in failures {
        for leg in 0..3 {
            let message = jump(&hops(), HOST, leg, failure);
            for name in names {
                assert!(!message.text.contains(name), "{message:?}");
            }
            // No server text: removing the hop strings leaves only ASCII
            // template words, with no quote or line break.
            let rest = message
                .text
                .replace(J1, "")
                .replace(J2, "")
                .replace(HOST, "");
            assert!(
                rest.chars().all(|c| c.is_ascii() && c != '"' && c != '\n'),
                "{message:?}"
            );
            assert!(
                codes.contains(&format!("    \"{}\",\n", message.code)),
                "{} is not in CODES",
                message.code
            );
        }
    }
}
