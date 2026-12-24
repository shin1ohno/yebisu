//! Automatic space names (issue #144, owner decision 9): like the official
//! app, an unnamed space is called after its folder's git checkout top,
//! found on the host over ssh, the way `DISCOVER` reads the host.
//!
//! The folders come from the document, so they are untrusted text: the
//! command carries them hex-encoded inside a quoted here-document and the
//! script decodes them as data (`names.py`); nothing of them reaches the
//! shell. Until a name arrives, the row shows the folder's last component.
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

/// The longest answer read, like discovery's bound.
#[cfg(all(target_os = "ios", not(test)))]
const MAX_OUTPUT: u64 = 16_384;

/// Folders asked about at once: `names.py` runs git for each, and the whole
/// call has three seconds.
const CHUNK: usize = 32;
/// How long the host is left alone after a failed call.
const RETRY: Duration = Duration::from_secs(30);

/// Asks for the names some folders at a time until the host answered for each.
/// A failed call keeps every name known and is made again (herdr-app issue
/// 857); an answer is never asked for twice.
#[derive(Default)]
pub(crate) struct Names {
    known: BTreeMap<String, String>,
    left: Vec<String>,
    wait: Option<Instant>,
}

impl Names {
    pub(crate) fn known(&self) -> &BTreeMap<String, String> {
        &self.known
    }

    /// The folders to name from now on.
    pub(crate) fn want(&mut self, folders: Vec<String>) {
        self.known.retain(|folder, _| folders.contains(folder));
        self.left = folders;
        self.left.retain(|folder| !self.known.contains_key(folder));
    }

    /// Takes one step; `ask` calls the host.
    pub(crate) fn step(
        &mut self,
        now: Instant,
        ask: impl FnOnce(&[String]) -> Option<BTreeMap<String, String>>,
    ) {
        if self.left.is_empty() || self.wait.is_some_and(|until| now < until) {
            return;
        }
        let chunk = &self.left[..self.left.len().min(CHUNK)];
        let Some(answer) = ask(chunk) else {
            self.wait = Some(now + RETRY);
            return;
        };
        self.wait = None;
        // An answer cut short names its first folders; the rest is asked next.
        let last = chunk.iter().rposition(|f| answer.contains_key(f));
        let done = last.map_or(chunk.len(), |last| last + 1);
        let asked = self.left.drain(..done);
        self.known.extend(
            asked.filter_map(|folder| Some((folder.clone(), answer.get(&folder)?.clone()))),
        );
    }
}

/// The script that names `folders`.
pub(crate) fn command(folders: &[String]) -> String {
    let joined = folders.join("\0");
    let hex = joined
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!(
        "if command -v python3 >/dev/null 2>&1; then\n    exec python3 -I - <<'YEBISU_CORE_NAMES'\nFOLDERS = \"{hex}\"\n{}\nYEBISU_CORE_NAMES\nfi\nexit 0\n",
        include_str!("names.py"),
    )
}

/// Each folder's display name from the script's answer: the last path
/// component of its checkout top, or `~` for the home folder (owner answer
/// Q2). An answer cut short keeps only its whole pairs.
pub(crate) fn parse(output: &[u8]) -> BTreeMap<String, String> {
    let mut fields = output.split(|byte| *byte == 0);
    let Some(home) = fields.next().map(String::from_utf8_lossy) else {
        return BTreeMap::new();
    };
    let mut names = BTreeMap::new();
    let mut rest = fields.collect::<Vec<_>>();
    // The split leaves an empty field after the last NUL.
    if rest.last().is_some_and(|last| last.is_empty()) {
        rest.pop();
    }
    for [folder, top] in rest.as_chunks::<2>().0 {
        let folder = String::from_utf8_lossy(folder).into_owned();
        let top = String::from_utf8_lossy(top);
        let name = if !home.is_empty() && top == home {
            "~".to_owned()
        } else {
            last_component(&top)
        };
        if !folder.is_empty() && !name.is_empty() {
            names.insert(folder, name);
        }
    }
    names
}

/// The name a row shows for an unnamed space in `folder`.
pub(crate) fn display(folder: &str, names: &BTreeMap<String, String>) -> String {
    let name = names
        .get(folder)
        .cloned()
        .unwrap_or_else(|| last_component(folder));
    super::session::one_line(&name)
}

fn last_component(path: &str) -> String {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// Asks the host; `None` when ssh or the script failed.
#[cfg(all(target_os = "ios", not(test)))]
pub(crate) fn ask(
    host: &str,
    folders: &[String],
    cancelled: impl Fn() -> bool,
) -> Option<BTreeMap<String, String>> {
    let (exit, output) = crate::core::remote::run_ssh_command(
        host,
        &command(folders),
        std::time::Duration::from_secs(3),
        MAX_OUTPUT,
        cancelled,
    )
    .ok()?;
    exit.success().then(|| parse(&output))
}
