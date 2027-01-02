//! What was built, and what Apple let it run as.
use super::{BUNDLE_ID, Finding, judged};
use std::path::Path;

/// What this build was made from. `bundle.sh` builds with `--locked`.
const LOCK: &str = include_str!("../../../../Cargo.lock");
const MANIFEST: &str = include_str!("../../../../Cargo.toml");
const PROFILE: &str = "embedded.mobileprovision";

/// The commit of a dependency from git, from the lock file.
pub(super) fn revision(package: &str) -> Option<String> {
    locked(LOCK, package)
}

fn locked(lock: &str, package: &str) -> Option<String> {
    let (_, rest) = lock.split_once(&format!("name = \"{package}\"\n"))?;
    let entry = rest.split("[[package]]").next()?;
    let source = entry
        .lines()
        .find_map(|line| line.strip_prefix("source = \""))?;
    let (_, revision) = source.trim_end_matches('"').rsplit_once('#')?;
    Some(revision.to_owned())
}

/// The commit that the workspace asks for.
fn pinned(manifest: &str, package: &str) -> Option<String> {
    let line = manifest
        .lines()
        .find(|line| line.trim_start_matches('"').starts_with(package) && line.contains("git"))?;
    let (_, rest) = line.split_once("rev")?;
    rest.split('"')
        .find(|part| is_commit(part))
        .map(str::to_owned)
}

fn is_commit(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The Herdr fork in this build is the one Cargo.toml pins.
pub(super) fn fork_pin() -> Finding {
    compare(
        locked(LOCK, "sheprd-core-client"),
        pinned(MANIFEST, "sheprd-core-client"),
    )
}

fn compare(built: Option<String>, pinned: Option<String>) -> Finding {
    match (built, pinned) {
        (Some(built), Some(pinned)) => judged(
            built == pinned,
            if built == pinned {
                built
            } else {
                format!("built from {built}, Cargo.toml pins {pinned}")
            },
        ),
        _ => Finding::Bad("the fork's commit is not known".into()),
    }
}

/// The profile in the installed bundle covers this app and is still valid. Only
/// a build for a device has one.
pub(super) fn profile(bundle: Option<&Path>) -> Finding {
    let Some(bundle) = bundle else {
        return Finding::Open("no app bundle".into());
    };
    match std::fs::read(bundle.join(PROFILE)) {
        Ok(bytes) => valid(&String::from_utf8_lossy(&bytes), chrono::Utc::now()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Finding::Open("the bundle has no profile".into())
        }
        Err(error) => Finding::Bad(error.to_string()),
    }
}

/// What follows `<key>name</key>` in the property list inside the signature.
fn value<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(&format!("<key>{name}</key>"))?;
    let (_, rest) = rest.split_once('>')?;
    rest.split_once('<').map(|(value, _)| value)
}

/// The team's letters never leave this function.
fn valid(text: &str, now: chrono::DateTime<chrono::Utc>) -> Finding {
    let Some(identifier) = value(text, "application-identifier") else {
        return Finding::Bad("the profile names no app".into());
    };
    let covered = identifier.split_once('.').is_some_and(|(_, app)| {
        app == BUNDLE_ID
            || app
                .strip_suffix('*')
                .is_some_and(|begins| BUNDLE_ID.starts_with(begins))
    });
    if !covered {
        return Finding::Bad(format!("the profile does not cover {BUNDLE_ID}"));
    }
    let ends = value(text, "ExpirationDate")
        .and_then(|date| chrono::DateTime::parse_from_rfc3339(date).ok());
    let Some(ends) = ends else {
        return Finding::Bad("the profile has no expiry date".into());
    };
    let days = ends.signed_duration_since(now).num_days();
    judged(
        ends > now,
        format!("the profile covers {BUNDLE_ID} and expires in {days} days"),
    )
}

#[cfg(test)]
#[path = "auto_build_tests.rs"]
mod tests;
