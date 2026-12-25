//! What is said about a host whose herdr-core this app cannot use. The client's
//! own text is for the desktop: it names another app, and tells every host to
//! run `hc update`, which a package manager's install refuses or undoes.
use super::remote_core;
use crate::{Error, host_text::excerpt};
use sheprd_core_client::hello::{MIN_VERSION, Mismatch};

/// Who updates the host's herdr-core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Nix,
    Homebrew,
    Mise,
    /// herdr-core itself, as far as its path tells.
    Itself,
}

impl Owner {
    /// By the program's real path, as herdr-core's own `installed_by` does.
    fn of(path: &str) -> Self {
        let within = |folder: &str| path.contains(folder);
        if within("/nix/store/") {
            Self::Nix
        } else if within("/Cellar/") {
            Self::Homebrew
        } else if within("/mise/installs/") {
            Self::Mise
        } else {
            Self::Itself
        }
    }

    const fn advice(self) -> &'static str {
        match self {
            Self::Nix => "Nix manages it; update it there",
            Self::Homebrew => "Homebrew manages it; update it with `brew`",
            Self::Mise => "mise manages it; update it with `mise`",
            Self::Itself => "Run `hc update` on the host",
        }
    }
}

/// `error`, or for a core this app cannot use the error that says which side to
/// update and how. `path` finds the host's program; it is only asked when the
/// host is the older side.
pub(super) fn explain(error: Error, path: impl FnOnce() -> Option<String>) -> Error {
    let Error::Core(sheprd_core_client::Error::Compat(mismatch)) = error else {
        return error;
    };
    // The label "Version mismatch" is chosen by these words (`offline_reason`).
    Error::CoreMismatch(match &mismatch {
        Mismatch::Newer(generation) => format!(
            "Version mismatch: herdr-core on the host speaks protocol generation {generation}; update yebisu"
        ),
        Mismatch::TooOld { .. } | Mismatch::Missing(_) => {
            let what = match &mismatch {
                Mismatch::TooOld { have } => format!(
                    "herdr-core {} on the host is older than {MIN_VERSION}",
                    excerpt(have.as_bytes())
                ),
                other => format!("{other} on the host"),
            };
            let owner = path().map_or(Owner::Itself, |path| Owner::of(&path));
            format!("Version mismatch: {what}. {}", owner.advice())
        }
    })
}

/// The real path of the program that `host` runs for Herdr 2. Blocks: call it
/// off the UI thread.
#[cfg(target_os = "ios")]
pub(super) fn path(host: &str) -> Option<String> {
    let timeout = super::remote_env::with_shell(std::time::Duration::from_secs(3));
    let script = remote_core::path_script();
    let (exit, output) =
        super::remote::run_ssh_command(host, &script, timeout, 16_384, || false).ok()?;
    exit.success().then(|| said(&output)).flatten()
}

/// The path in the output of `remote_core::path_script`, past a startup file's
/// greeting.
fn said(output: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(output);
    let (_, path) = text
        .strip_suffix('\0')?
        .rsplit_once(remote_core::PATH_MARK)?;
    Some(path.to_owned())
}

#[cfg(all(test, unix))]
#[path = "mismatch_tests.rs"]
mod tests;
