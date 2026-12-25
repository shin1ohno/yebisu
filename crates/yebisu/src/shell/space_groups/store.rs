//! The groups on disk (#1136): one small file beside the agent pins, read
//! and written on the background executor, never on the UI thread.
use super::{
    Book, Group, MAX_GROUPS, MAX_MEMBERS, clean_name,
    identity::{MAX_TEXT, Mark, Member, Seen},
};
use crate::{Error, Result, app::Smoke};
use gpui::Context;
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

const FILE: &str = "yebisu-space-groups.json";
/// A file that could not be read is kept under the first free of these
/// names. No older copy is overwritten: once all are taken no more is kept.
const SET_ASIDE: [&str; 3] = [
    "yebisu-space-groups.unreadable.json",
    "yebisu-space-groups.unreadable-2.json",
    "yebisu-space-groups.unreadable-3.json",
];
const PENDING: &str = "yebisu-space-groups.pending";
/// Room for `MAX_MEMBERS` of the longest members, escaped.
const MAX_FILE: u64 = 2 * 1024 * 1024;
const VERSION: u64 = 1;

fn invalid() -> Error {
    Error::Settings("Invalid space group data".into())
}

fn text(value: &Value) -> Option<String> {
    let text = value.as_str()?;
    (!text.is_empty() && text.len() <= MAX_TEXT).then(|| text.to_owned())
}

fn member(value: &Value) -> Option<Member> {
    let mark = match value["herdr"].as_u64()? {
        1 => Mark::Herdr1 {
            boot: text(&value["boot"])?,
            seen: match (text(&value["name"]), text(&value["repo"])) {
                (Some(name), _) => Some(Seen::Named(name)),
                (None, Some(repo)) => {
                    text(&value["branch"]).map(|branch| Seen::Checkout { repo, branch })
                }
                (None, None) => None,
            },
        },
        2 => Mark::Herdr2 {
            core: text(&value["core"]),
        },
        _ => return None,
    };
    Some(Member {
        id: text(&value["id"])?,
        mark,
    })
}

fn member_value(member: &Member) -> Value {
    match &member.mark {
        Mark::Herdr1 { boot, seen } => {
            let mut value = json!({"herdr": 1, "id": member.id, "boot": boot});
            match seen {
                Some(Seen::Named(name)) => value["name"] = json!(name),
                Some(Seen::Checkout { repo, branch }) => {
                    value["repo"] = json!(repo);
                    value["branch"] = json!(branch);
                }
                None => {}
            }
            value
        }
        Mark::Herdr2 { core } => json!({"herdr": 2, "id": member.id, "core": core}),
    }
}

impl Book {
    /// A file of another version or shape is refused whole. In one of ours,
    /// a host, group or space that does not read is left out by itself.
    fn parse(bytes: &[u8]) -> Result<Self> {
        let file: Value = serde_json::from_slice(bytes).map_err(|_| invalid())?;
        if file["version"].as_u64() != Some(VERSION) {
            return Err(invalid());
        }
        let hosts = file["hosts"].as_array().ok_or_else(invalid)?;
        let mut book = Self::default();
        for saved in hosts {
            let (Some(host), Some(groups)) = (text(&saved["host"]), saved["groups"].as_array())
            else {
                tracing::warn!("a saved host's space groups do not read");
                continue;
            };
            for saved in groups {
                let room = MAX_MEMBERS - book.members();
                let name = saved["name"].as_str().and_then(clean_name);
                let spaces = saved["spaces"].as_array().map_or(&[][..], Vec::as_slice);
                let members = spaces.iter().filter_map(member).take(room);
                let members = members.collect::<Vec<_>>();
                if members.len() < spaces.len() {
                    tracing::warn!("a saved space group lost spaces that do not read");
                }
                let Some(name) = name.filter(|_| !members.is_empty()) else {
                    continue;
                };
                if book.groups(&host).len() < MAX_GROUPS {
                    book.next_id += 1;
                    let id = book.next_id;
                    book.hosts.entry(host.clone()).or_default().push(Group {
                        id,
                        name,
                        folded: saved["folded"].as_bool().unwrap_or(false),
                        members,
                    });
                }
            }
        }
        Ok(book)
    }

    /// The saved groups, or none when there is no file. A file that is not
    /// ours to read is set aside, so groups go on working.
    pub(super) fn load(root: &Path) -> Result<Self> {
        let mut file = match File::open(root.join(FILE)) {
            Ok(file) => file.take(MAX_FILE + 1),
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error.into()),
        };
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        let book = if bytes.len() as u64 > MAX_FILE {
            Err(invalid())
        } else {
            Self::parse(&bytes)
        };
        book.or_else(|error| {
            tracing::warn!(%error, "space groups set aside");
            for name in SET_ASIDE {
                let aside = root.join(name);
                // Free only when nothing at all is there.
                if fs::symlink_metadata(&aside)
                    .is_err_and(|error| error.kind() == ErrorKind::NotFound)
                {
                    fs::rename(root.join(FILE), aside)?;
                    break;
                }
            }
            Ok(Self::default())
        })
    }

    /// Writes every host's groups but the demo's, which ends with it.
    pub(super) fn save(&self, root: &Path) -> Result<()> {
        let hosts = self
            .hosts
            .iter()
            .filter(|(host, _)| !crate::shell::demo::is(host))
            .map(|(host, groups)| {
                let groups = groups.iter().map(|group| {
                    json!({
                        "name": group.name,
                        "folded": group.folded,
                        "spaces": group.members.iter().map(member_value).collect::<Vec<_>>(),
                    })
                });
                json!({"host": host, "groups": groups.collect::<Vec<_>>()})
            })
            .collect::<Vec<_>>();
        let bytes = serde_json::to_vec(&json!({"version": VERSION, "hosts": hosts}))
            .map_err(|_| invalid())?;
        if bytes.len() as u64 > MAX_FILE {
            return Err(invalid());
        }
        fs::create_dir_all(root)?;
        let pending = root.join(PENDING);
        let result = (|| -> Result<()> {
            let mut file = File::create(&pending)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            fs::rename(&pending, root.join(FILE))?;
            File::open(root)?.sync_all()?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(pending);
        }
        result
    }
}

#[derive(Debug, Default)]
pub(super) enum Store {
    #[default]
    Initial,
    Loading,
    Ready {
        root: PathBuf,
        saved: u64,
        writing: bool,
    },
    /// Host tests: groups work and nothing touches the disk.
    #[cfg(all(test, not(target_os = "ios")))]
    Memory,
    Unavailable,
}

impl Store {
    /// Whether groups may change: never before the saved ones are read.
    pub(super) fn editable(&self) -> bool {
        match self {
            Self::Ready { .. } => true,
            #[cfg(all(test, not(target_os = "ios")))]
            Self::Memory => true,
            _ => false,
        }
    }
}

fn state_dir() -> Option<PathBuf> {
    sheprd_client::local_path::state_dir()
}

impl Smoke {
    /// Reads the saved groups once, then writes them whenever they changed,
    /// one write at a time and always the newest.
    pub(crate) fn flush_space_groups(&mut self, cx: &mut Context<Self>) {
        #[cfg(all(test, not(target_os = "ios")))]
        if matches!(self.shell.sidebar.groups.store, Store::Initial) {
            self.shell.sidebar.groups.store = Store::Memory;
        }
        self.join_new_space();
        if matches!(self.shell.sidebar.groups.store, Store::Initial) {
            self.load_space_groups(state_dir(), cx);
        }
        let groups = &mut self.shell.sidebar.groups;
        let book = groups.book.get_mut();
        let Store::Ready {
            root,
            saved,
            writing,
        } = &mut groups.store
        else {
            return;
        };
        if *writing || *saved == book.revision {
            return;
        }
        *writing = true;
        let (root, book) = (root.clone(), book.clone());
        let revision = book.revision;
        let save = cx
            .background_executor()
            .spawn(async move { book.save(&root) });
        cx.spawn(async move |weak, cx| {
            let result = save.await;
            let _ = weak.update(cx, |this, cx| {
                if let Store::Ready { saved, writing, .. } = &mut this.shell.sidebar.groups.store {
                    *writing = false;
                    // A failed write is tried again with the next change.
                    *saved = revision;
                }
                if let Err(error) = result {
                    this.terminal.live.status = format!("Space groups not saved: {error}");
                }
                this.flush_space_groups(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn load_space_groups(&mut self, root: Option<PathBuf>, cx: &mut Context<Self>) {
        let Some(root) = root else {
            self.shell.sidebar.groups.store = Store::Unavailable;
            return;
        };
        self.shell.sidebar.groups.store = Store::Loading;
        let path = root.clone();
        let load = cx
            .background_executor()
            .spawn(async move { Book::load(&path) });
        cx.spawn(async move |weak, cx| {
            let result = load.await;
            let _ = weak.update(cx, |this, cx| {
                let groups = &mut this.shell.sidebar.groups;
                let forgotten = std::mem::take(&mut groups.forgotten);
                groups.store = match result {
                    Ok(mut book) => {
                        let saved = book.revision;
                        for host in forgotten {
                            book.forget_host(&host);
                        }
                        groups.book.replace(book);
                        Store::Ready {
                            root,
                            saved,
                            writing: false,
                        }
                    }
                    Err(error) => {
                        this.terminal.live.status = format!("Space groups not read: {error}");
                        Store::Unavailable
                    }
                };
                this.flush_space_groups(cx);
                cx.notify();
            });
        })
        .detach();
    }
}
