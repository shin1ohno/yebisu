//! Automatic space names (issue #144, owner decision 9): like the official
//! app, an unnamed space is called after its folder's git checkout top,
//! found on the host over ssh, the way `DISCOVER` reads the host.
//!
//! The folders come from the document, so they are untrusted text: the
//! command carries them hex-encoded inside a quoted here-document and the
//! script decodes them as data (`names.py`); nothing of them reaches the
//! shell. Until a name arrives, the row shows the folder's last component.
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

/// The longest answer read; `names.py` stops before it.
#[cfg(all(target_os = "ios", not(test)))]
const MAX_OUTPUT: u64 = 65_536;

/// Folders asked about at once: `names.py` runs git for each, and the whole
/// call has three seconds.
const CHUNK: usize = 32;
/// How long the host is left alone after a failed call, and a folder after
/// its git did not answer.
const RETRY: Duration = Duration::from_secs(30);
/// A longer folder is not asked about, in bytes.
const MAX_FOLDER: usize = 1_024;
/// The digest of a repository `names.py` sends, in hex digits.
const DIGEST: usize = 32;

/// The repository a folder is a checkout of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tree {
    /// The same for every checkout of one repository; it is never shown.
    pub(crate) repository: String,
    /// A linked worktree, not the main checkout.
    pub(crate) linked: bool,
}

/// What a call said about its folders.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Answer {
    pub(crate) names: BTreeMap<String, String>,
    pub(crate) trees: BTreeMap<String, Tree>,
    /// Folders whose git did not answer: to be asked again.
    pub(crate) unsure: BTreeSet<String>,
}

impl From<BTreeMap<String, String>> for Answer {
    fn from(names: BTreeMap<String, String>) -> Self {
        Self {
            names,
            ..Self::default()
        }
    }
}

/// Asks for the names some folders at a time until the host answered for each.
/// A failed call keeps every name known and is made again (herdr-app issue
/// 857); an answer is never asked for twice.
#[derive(Default)]
pub(crate) struct Names {
    known: BTreeMap<String, String>,
    trees: BTreeMap<String, Tree>,
    /// Folders not to ask about before then, and how many at once: unsure
    /// ones, and those of a failed call. These are asked again in halves, so
    /// one folder that hangs the host is soon asked about alone.
    later: BTreeMap<String, (Instant, usize)>,
    /// Folders the host answered nothing for: not asked about again.
    silent: BTreeSet<String>,
    wait: Option<Instant>,
}

impl Names {
    pub(crate) fn known(&self) -> &BTreeMap<String, String> {
        &self.known
    }

    pub(crate) fn trees(&self) -> &BTreeMap<String, Tree> {
        &self.trees
    }

    /// Takes one step for the document's `folders`; `ask` calls the host.
    pub(crate) fn step<A: Into<Answer>>(
        &mut self,
        folders: &BTreeSet<String>,
        now: Instant,
        ask: impl FnOnce(&[String]) -> Option<A>,
    ) {
        self.known.retain(|folder, _| folders.contains(folder));
        self.trees.retain(|folder, _| folders.contains(folder));
        self.silent.retain(|folder| folders.contains(folder));
        self.later.retain(|folder, _| folders.contains(folder));
        if self.wait.is_some_and(|until| now < until) {
            return;
        }
        let fresh = folders.iter().filter(|folder| {
            // A NUL parts the folders of a call.
            (1..=MAX_FOLDER).contains(&folder.len())
                && !folder.contains('\0')
                && !self.known.contains_key(*folder)
                && !self.silent.contains(*folder)
                && !self.later.contains_key(*folder)
        });
        let mut chunk = fresh.take(CHUNK).cloned().collect::<Vec<_>>();
        let mut size = CHUNK;
        if chunk.is_empty() {
            let due = || self.later.iter().filter(|(_, (until, _))| now >= *until);
            size = due().map(|(_, (_, size))| *size).max().unwrap_or(CHUNK);
            let alike = due().filter(|(_, (_, other))| *other == size);
            chunk = alike.map(|(f, _)| f.clone()).take(size).collect();
        }
        if chunk.is_empty() {
            return;
        }
        let Some(answer) = ask(&chunk).map(Into::into) else {
            self.wait = Some(now + RETRY);
            let part = (size.min(chunk.len()) / 2).max(1);
            let later = chunk.into_iter();
            self.later
                .extend(later.map(|folder| (folder, (now + 2 * RETRY, part))));
            return;
        };
        self.wait = None;
        if answer.names.is_empty() {
            // It has nothing to say of them, without python3 for example.
            self.silent.extend(chunk);
            return;
        }
        // An answer cut short names its first folders; the rest is asked next.
        for folder in chunk {
            let Some(name) = answer.names.get(&folder) else {
                continue;
            };
            if answer.unsure.contains(&folder) {
                self.known.entry(folder.clone()).or_insert(name.clone());
                self.later.insert(folder, (now + RETRY, CHUNK));
                continue;
            }
            self.later.remove(&folder);
            self.known.insert(folder.clone(), name.clone());
            match answer.trees.get(&folder) {
                Some(tree) => self.trees.insert(folder, tree.clone()),
                None => self.trees.remove(&folder),
            };
        }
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

/// Everything the script's answer says (`names.py`). What is no note of its
/// form says nothing.
pub(crate) fn answer(output: &[u8]) -> Answer {
    let mut answer = Answer::from(parse(output));
    let mut fields = output.split(|byte| *byte == 0).skip(1);
    let mut note: &[u8] = b"";
    while let (Some(folder), Some(text)) = (fields.next(), fields.next()) {
        if folder.is_empty() {
            note = text;
            continue;
        }
        let said = std::mem::take(&mut note);
        let folder = String::from_utf8_lossy(folder).into_owned();
        if !answer.names.contains_key(&folder) {
            continue;
        }
        if said == b"?" {
            answer.unsure.insert(folder);
        } else if let Some(tree) = tree(said) {
            answer.trees.insert(folder, tree);
        }
    }
    answer
}

fn tree(note: &[u8]) -> Option<Tree> {
    let (kind, digest) = note.split_first()?;
    let linked = match kind {
        b'm' => false,
        b'l' => true,
        _ => return None,
    };
    let whole = digest.len() == DIGEST && digest.iter().all(u8::is_ascii_hexdigit);
    let repository = String::from_utf8(digest.to_vec()).ok()?;
    whole.then_some(Tree { repository, linked })
}

/// The name a row shows for an unnamed space in `folder`.
pub(crate) fn display(folder: &str, names: &BTreeMap<String, String>) -> String {
    let name = names
        .get(folder)
        .cloned()
        .unwrap_or_else(|| last_component(folder));
    super::session::one_line(&name)
}

/// The root has no component and is called by itself.
fn last_component(path: &str) -> String {
    match path.trim_end_matches('/') {
        "" if !path.is_empty() => "/".to_owned(),
        path => path.rsplit('/').next().unwrap_or_default().to_owned(),
    }
}

/// Asks the host; `None` when ssh or the script failed.
#[cfg(all(target_os = "ios", not(test)))]
pub(crate) fn ask(host: &str, folders: &[String], cancelled: impl Fn() -> bool) -> Option<Answer> {
    let (exit, output) = crate::core::remote::run_ssh_command(
        host,
        &command(folders),
        Duration::from_secs(3),
        MAX_OUTPUT,
        cancelled,
    )
    .ok()?;
    exit.success().then(|| answer(&output))
}
