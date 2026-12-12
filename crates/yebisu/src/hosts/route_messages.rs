//! The texts of route failures (C1.6) and their diagnostic codes. Each text
//! is built from the typed failure and the route's hops, which are saved
//! `user@host[:port]` strings: never server text, never a display name.
use herdr_ssh::{Failure, JumpFailure, Target};

/// A failure's text and its static diagnostic code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Message {
    pub text: String,
    pub code: &'static str,
}

fn message(text: String, code: &'static str) -> Message {
    Message { text, code }
}

/// `failure` at jump `leg` of the route to `target` through `hops`, first
/// contacted first.
pub(crate) fn jump(hops: &[String], target: &str, leg: usize, failure: JumpFailure) -> Message {
    let Some(jump) = hops.get(leg) else {
        return message(
            "A jump host of this route failed.".into(),
            "route_jump_unreachable",
        );
    };
    let next = hops.get(leg + 1).map_or(target, String::as_str);
    let from = leg
        .checked_sub(1)
        .and_then(|previous| hops.get(previous))
        .map_or_else(String::new, |previous| format!(" from {previous}"));
    match failure {
        JumpFailure::Session(Failure::HostKeyUnknown) => message(
            format!(
                "{jump} has no trusted host key on this iPad. Open {jump} in Hosts and trust its key."
            ),
            "route_jump_host_key",
        ),
        JumpFailure::Session(Failure::HostKeyChanged) => message(
            format!("{jump}'s host key changed. Nothing was sent past {jump}."),
            "route_jump_host_key",
        ),
        JumpFailure::Session(Failure::Auth) => message(
            format!("{jump} refused this iPad's key."),
            "route_jump_auth",
        ),
        JumpFailure::Session(Failure::Timeout) => message(
            format!("{jump} did not answer in time{from}."),
            "route_jump_unreachable",
        ),
        // A protocol failure and a cancel have no row of their own; the jump
        // is reported as not reached.
        JumpFailure::Session(Failure::Unreachable | Failure::Protocol | Failure::Cancelled) => {
            message(
                format!("{jump} is unreachable{from}."),
                "route_jump_unreachable",
            )
        }
        JumpFailure::Prohibited => message(
            format!(
                "{jump} does not allow forwarding for this iPad. Install the line for {jump} shown under SSH options."
            ),
            "route_jump_prohibited",
        ),
        JumpFailure::NextUnreachable => message(
            format!("{jump} could not reach {next} ({}).", address(next)),
            "route_jump_next_unreachable",
        ),
        JumpFailure::ChannelRefused => message(
            format!("{jump} refused the connection to {next}."),
            "route_jump_channel",
        ),
        JumpFailure::ChannelTimeout => message(
            format!("{jump} did not open the connection to {next} in time."),
            "route_jump_channel",
        ),
    }
}

/// `host:port` of a saved target, IPv6 in brackets.
fn address(target: &str) -> String {
    match Target::parse(target) {
        Ok(parsed) if parsed.host.contains(':') => format!("[{}]:{}", parsed.host, parsed.port),
        Ok(parsed) => format!("{}:{}", parsed.host, parsed.port),
        Err(_) => target.to_owned(),
    }
}

/// The SDK has no route for the host.
pub(crate) fn route_unknown() -> Message {
    message(
        "This host's route is not loaded. Close and reopen Hosts.".into(),
        "route_unknown",
    )
}

/// Jump `leg` and the destination share a pinned key (F-5).
pub(crate) fn route_key_shared(hops: &[String], target: &str, leg: usize) -> Message {
    let jump = hops.get(leg).map_or("A jump host", String::as_str);
    message(
        format!("{jump} has the same host key as {target}. This route is refused."),
        "route_key_shared",
    )
}

/// The destination failed after the route reached it: today's text and the
/// last jump.
#[cfg_attr(
    not(all(test, not(target_os = "ios"))),
    allow(dead_code, reason = "U1 adds the last jump to the destination's text")
)]
pub(crate) fn through(text: &str, hops: &[String]) -> String {
    match hops.last() {
        Some(last) => format!("{text} (through {last})"),
        None => text.to_owned(),
    }
}

/// The line for `jump` would be longer than sshd reads.
#[cfg_attr(
    not(all(test, not(target_os = "ios"))),
    allow(dead_code, reason = "the U1 Hosts sheet shows the jump lines")
)]
pub(crate) fn line_too_long(jump: &str) -> String {
    format!(
        "The line for {jump} is too long for sshd (over 8 KB). Route fewer hosts through {jump}."
    )
}
