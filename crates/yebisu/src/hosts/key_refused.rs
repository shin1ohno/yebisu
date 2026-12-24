//! What is said when a host refuses this iPad's key. The SSH client's own
//! words are for a desktop (an agent, a ControlMaster connection), so they
//! are replaced by what works on an iPad (review 1512010987).
use herdr_ssh::Failure;
use sheprd_client::ssh::SshFailure;

/// `text`, a failure of `target`, unless it says that `target` refused the key.
/// A refusal by a jump on the way keeps its words: they name the jump, and the
/// key line belongs there, not on `target`.
pub(crate) fn explain(text: &str, target: &str) -> String {
    let refused = [SshFailure::Auth.to_string(), Failure::Auth.to_string()]
        .iter()
        .any(|words| text.contains(words.as_str()));
    if refused && !text.contains("jump host ") {
        format!(
            "{target} refused this iPad's key. To sign in, copy the key line from Hosts into ~/.ssh/authorized_keys on the host."
        )
    } else {
        text.to_owned()
    }
}

#[cfg(test)]
#[path = "key_refused_tests.rs"]
mod tests;
