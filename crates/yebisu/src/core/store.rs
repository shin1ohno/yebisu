//! Persist tab layouts per host and named Herdr 2 session.
use super::pane_tree::{Axis, Node};
use sheprd_backend::TerminalId;
use std::{
    collections::{BTreeMap, HashSet},
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// How often each host of each store was deleted since yebisu started.
static DELETED: std::sync::Mutex<BTreeMap<(PathBuf, String), u64>> =
    std::sync::Mutex::new(BTreeMap::new());
const MAX_STATE_BYTES: usize = 65_536;

#[derive(Clone, Default)]
pub(super) struct Saved {
    /// The panes in tree order (`pane_tree`'s depth-first leaf order).
    pub ids: Vec<TerminalId>,
    pub active: usize,
    /// The root split's direction, and a lone pane's next Split direction.
    pub vertical: bool,
    /// The rows and columns of a tab with nested or unequal panes; `None`
    /// is a flat row (or column) of `ids` with equal sizes. A tree whose
    /// leaves are not `ids` is ignored (`layout`).
    pub tree: Option<Node>,
    /// The user's Zoom: only the focused pane is drawn.
    pub zoomed: bool,
    /// A document layout yebisu cannot edit (a stack, a mod, a floating or
    /// root block): it is drawn one pane at a time and never changed.
    /// Never saved; the document says it again on every read.
    pub protected: bool,
    /// The size each pane has on the computer, while the tab is drawn at it
    /// (`keep.rs`). Never saved.
    pub watched: Option<Vec<(u16, u16)>>,
}

impl Saved {
    /// The tab's tree: `tree` while its leaves are `ids`, else the flat
    /// layout of `ids`. `None` without panes.
    pub fn layout(&self) -> Option<Node> {
        let ids = self.ids.iter().map(TerminalId::as_str).collect::<Vec<_>>();
        if ids.is_empty() {
            return None;
        }
        match &self.tree {
            Some(tree) if tree.terminals() == ids && tree.valid() => Some(tree.clone()),
            _ => Some(Node::flat(&ids, self.vertical)),
        }
    }

    /// Puts `new` beside the focused pane along `axis` and focuses it.
    pub fn split(&mut self, new: TerminalId, axis: Axis) -> bool {
        let Some(mut tree) = self.layout() else {
            return false;
        };
        let Some(target) = self.ids.get(self.active).cloned() else {
            return false;
        };
        let ids = (tree.fresh_id("p"), tree.fresh_id("s"));
        if !tree.split(target.as_str(), new.as_str(), ids, axis) {
            return false;
        }
        self.ids.insert(self.active + 1, new);
        self.active += 1;
        if let Node::Split { axis, .. } = &tree {
            self.vertical = axis.vertical();
        }
        self.tree = Some(tree);
        self.zoomed = false;
        true
    }

    /// Takes pane `index` out; its neighbours take its room.
    pub fn remove(&mut self, index: usize) -> Option<TerminalId> {
        if index >= self.ids.len() {
            return None;
        }
        let tree = self.layout();
        let id = self.ids.remove(index);
        self.tree = tree.and_then(|tree| tree.retain(|terminal| terminal != id.as_str()));
        self.settle();
        Some(id)
    }

    /// Keeps only the panes `keep` accepts, in their order.
    pub fn retain(&mut self, keep: impl FnMut(&TerminalId) -> bool) {
        let tree = self.layout();
        self.ids.retain(keep);
        let ids = self
            .ids
            .iter()
            .map(TerminalId::as_str)
            .collect::<HashSet<_>>();
        self.tree = tree.and_then(|tree| tree.retain(|terminal| ids.contains(terminal)));
        self.settle();
    }

    /// After panes left: the root's direction, and no tree for one pane.
    fn settle(&mut self) {
        match &self.tree {
            Some(Node::Split { axis, .. }) => self.vertical = axis.vertical(),
            _ => self.tree = None,
        }
        if self.ids.len() < 2 {
            self.zoomed = false;
        }
    }

    /// Turns the split nearest the focused pane (Toggle split direction);
    /// a lone pane turns its next Split's direction.
    pub fn turn(&mut self) -> Option<(Vec<usize>, Axis)> {
        let (Some(mut tree), Some(focused)) = (self.layout(), self.ids.get(self.active)) else {
            return None;
        };
        let Some(turned) = tree.turn_parent(focused.as_str()) else {
            self.vertical ^= true;
            return None;
        };
        if let Node::Split { axis, .. } = &tree {
            self.vertical = axis.vertical();
        }
        self.tree = Some(tree);
        Some(turned)
    }
}

#[derive(Clone)]
pub(super) struct Tab {
    pub id: String,
    pub label: String,
    pub layout: Saved,
}

#[derive(Default)]
pub(super) struct Workspace {
    pub created: u64,
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub doc_view: DocView,
    /// The document version the saved `default` tabs moved in at (#144
    /// Design G); `None` until then. Never migrated twice (AC12).
    pub migrated: Option<u64>,
    /// Whose size the drawn tab has. Never saved.
    pub keep: super::keep::Keep,
}

/// The iPad's own view of the `herdr-app` document (#144 decision 11): the
/// space drawn and each space's drawn tab. Never written to the document.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub(super) struct DocView {
    pub space: Option<String>,
    pub tabs: BTreeMap<String, String>,
}

impl DocView {
    /// `"doc_view"` of the file; a missing or malformed one is the default,
    /// so a file written by an older build still loads.
    fn read(value: &serde_json::Value) -> Self {
        let view = &value["doc_view"];
        Self {
            space: view["space"].as_str().map(str::to_owned),
            tabs: view["tabs"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(space, tab)| Some((space.clone(), tab.as_str()?.to_owned())))
                .collect(),
        }
    }
}

fn hex(value: &str) -> String {
    value
        .as_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn prefix(host: &str) -> String {
    format!("core-{}-", hex(host))
}

fn path(root: &Path, host: &str, session: &str) -> PathBuf {
    root.join(format!("{}.json", stem(host, session)))
}

fn stem(host: &str, session: &str) -> String {
    let suffix = if session == "default" {
        "default".to_owned()
    } else {
        hex(session)
    };
    format!("{}{suffix}", prefix(host))
}

pub(super) fn sessions(root: Option<&Path>, host: &str) -> crate::Result<Vec<String>> {
    let Some(root) = root else {
        return Ok(Vec::new());
    };
    let files = match std::fs::read_dir(root) {
        Ok(files) => files,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let prefix = prefix(host);
    let mut entries = Vec::new();
    for file in files {
        let file = file?;
        let name = file.file_name();
        let Some(suffix) = name
            .to_str()
            .and_then(|name| name.strip_prefix(&prefix))
            .and_then(|name| name.strip_suffix(".json"))
        else {
            continue;
        };
        let session = if suffix == "default" {
            Some("default".to_owned())
        } else {
            decode_hex(suffix)
        };
        if let Some(session) = session.filter(|name| !name.is_empty()) {
            entries.push(session);
        }
    }
    entries.sort();
    Ok(entries)
}

fn decode_hex(suffix: &str) -> Option<String> {
    if !suffix.is_ascii() || !suffix.len().is_multiple_of(2) {
        return None;
    }
    let bytes = (0..suffix.len())
        .step_by(2)
        .map(|offset| u8::from_str_radix(&suffix[offset..offset + 2], 16).ok())
        .collect::<Option<Vec<_>>>()?;
    String::from_utf8(bytes).ok()
}

/// A tab's panes. Version 3 adds `tree` and `zoomed`; there is no limit on
/// the number of panes, only on the file's size (`MAX_STATE_BYTES`).
fn layout(value: &serde_json::Value) -> crate::Result<Saved> {
    let ids = value["ids"].as_array().ok_or(crate::Error::CoreState)?;
    let ids = ids
        .iter()
        .map(|id| {
            TerminalId::new(id.as_str().ok_or(crate::Error::CoreState)?).map_err(crate::Error::from)
        })
        .collect::<crate::Result<Vec<_>>>()?;
    let active = index(value, ids.len())?;
    let tree = match value.get("tree") {
        None | Some(serde_json::Value::Null) => None,
        Some(tree) => {
            let tree = Node::from_json(tree).ok_or(crate::Error::CoreState)?;
            let leaves = ids.iter().map(TerminalId::as_str).collect::<Vec<_>>();
            if !tree.valid() || tree.terminals() != leaves {
                return Err(crate::Error::CoreState);
            }
            Some(tree)
        }
    };
    Ok(Saved {
        ids,
        active,
        vertical: value["vertical"].as_bool().ok_or(crate::Error::CoreState)?,
        tree,
        zoomed: value["zoomed"].as_bool().unwrap_or(false),
        protected: false,
        watched: None,
    })
}

pub(super) fn milliseconds(time: std::time::SystemTime) -> u64 {
    time.duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|duration| u64::try_from(duration.as_millis()).ok())
        .unwrap_or_default()
}

fn index(value: &serde_json::Value, count: usize) -> crate::Result<usize> {
    let active = value["active"]
        .as_u64()
        .and_then(|value| usize::try_from(value).ok())
        .ok_or(crate::Error::CoreState)?;
    if active >= count.max(1) {
        return Err(crate::Error::CoreState);
    }
    Ok(active)
}

/// `load_workspace` for a connection, which holds `LOCK`. A file that is not
/// JSON at all, such as one a power loss left full of zeros (herdr-app
/// #2135), is set aside and the host opens with an empty layout. A file this
/// build only does not understand (a newer version) is still refused, and
/// stays where it is.
pub(super) fn open_workspace(
    root: Option<&Path>,
    host: &str,
    session: &str,
) -> crate::Result<Workspace> {
    let error = match load_workspace(root, host, session) {
        Ok(workspace) => return Ok(workspace),
        Err(error) => error,
    };
    let Some(path) = root.map(|root| path(root, host, session)) else {
        return Err(error);
    };
    let mut bytes = Vec::new();
    std::fs::File::open(&path)?
        .take((MAX_STATE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_STATE_BYTES || serde_json::from_slice::<serde_json::Value>(&bytes).is_ok()
    {
        return Err(error);
    }
    let aside = crate::persist::set_aside(&path)?;
    tracing::warn!(aside = %aside.display(), "Herdr 2 layout file was damaged; starting empty");
    Ok(Workspace::default())
}

pub(super) fn load_workspace(
    root: Option<&Path>,
    host: &str,
    session: &str,
) -> crate::Result<Workspace> {
    let Some(root) = root else {
        return Ok(Workspace::default());
    };
    let file = match std::fs::File::open(path(root, host, session)) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Workspace::default());
        }
        Err(error) => return Err(error.into()),
    };
    let legacy_created = file.metadata()?.created().ok().map_or(0, milliseconds);
    let mut bytes = Vec::new();
    file.take((MAX_STATE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_STATE_BYTES {
        return Err(crate::Error::CoreState);
    }
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|_| crate::Error::CoreState)?;
    if value["host"] != host || value["session"] != session {
        return Err(crate::Error::CoreState);
    }
    if value["version"] == 1 && session == "default" {
        let layout = layout(&value)?;
        let tabs = layout.ids.first().map(|id| Tab {
            id: id.as_str().to_owned(),
            label: String::new(),
            layout: layout.clone(),
        });
        return Ok(Workspace {
            created: legacy_created,
            tabs: tabs.into_iter().collect(),
            active: 0,
            ..Workspace::default()
        });
    }
    if value["version"] != 2 && value["version"] != 3 {
        return Err(crate::Error::CoreState);
    }
    let mut tab_ids = HashSet::new();
    let mut panes = HashSet::new();
    let tabs = value["tabs"]
        .as_array()
        .ok_or(crate::Error::CoreState)?
        .iter()
        .map(|tab| {
            let id = tab["id"].as_str().ok_or(crate::Error::CoreState)?;
            let label = tab["label"].as_str().ok_or(crate::Error::CoreState)?;
            let layout = layout(tab)?;
            if id.is_empty()
                || !tab_ids.insert(id.to_owned())
                || layout.ids.is_empty()
                || !layout.ids.iter().all(|id| panes.insert(id.clone()))
            {
                return Err(crate::Error::CoreState);
            }
            Ok(Tab {
                id: id.to_owned(),
                label: label.to_owned(),
                layout,
            })
        })
        .collect::<crate::Result<Vec<_>>>()?;
    let active = index(&value, tabs.len())?;
    Ok(Workspace {
        created: value["created"].as_u64().unwrap_or(legacy_created),
        tabs,
        active,
        doc_view: DocView::read(&value),
        migrated: value["migrated"].as_u64(),
        ..Workspace::default()
    })
}

pub(super) fn save_workspace(
    root: Option<&Path>,
    host: &str,
    session: &str,
    workspace: &Workspace,
) -> crate::Result<()> {
    if let Some(root) = root {
        backup_before_upgrade(root, host, session)?;
    }
    save_value(
        root,
        host,
        session,
        workspace_value(host, session, workspace),
    )
}

/// Whether `workspace` fits the layout file's byte bound: a split asks
/// before it starts a terminal, so a full file refuses the split instead of
/// ending the connection at its save.
pub(super) fn fits(host: &str, session: &str, workspace: &Workspace) -> bool {
    serde_json::to_vec(&workspace_value(host, session, workspace))
        .is_ok_and(|bytes| bytes.len() <= MAX_STATE_BYTES)
}

fn workspace_value(host: &str, session: &str, workspace: &Workspace) -> serde_json::Value {
    let tabs = workspace.tabs.iter().map(|tab| {
        let mut saved = serde_json::json!({
            "id": tab.id, "label": tab.label,
            "ids": tab.layout.ids.iter().map(TerminalId::as_str).collect::<Vec<_>>(),
            "active": tab.layout.active, "vertical": tab.layout.vertical,
            "zoomed": tab.layout.zoomed
        });
        // A flat equal row needs no tree; any other layout keeps its own.
        if let Some(tree) = tab
            .layout
            .tree
            .as_ref()
            .filter(|_| tab.layout.ids.len() > 1)
        {
            saved["tree"] = tree.to_json();
        }
        saved
    });
    serde_json::json!({
        "version": 3, "host": host, "session": session, "created": workspace.created,
        "tabs": tabs.collect::<Vec<_>>(), "active": workspace.active,
        "doc_view": {"space": workspace.doc_view.space, "tabs": workspace.doc_view.tabs},
        "migrated": workspace.migrated
    })
}

/// Copies the `default` session's file to `…-default.v2.json` once, before
/// its tabs move into the document (#144 Design G), so they can be put
/// back. An existing copy is kept: this never overwrites it.
pub(super) fn backup_once(root: Option<&Path>, host: &str) -> crate::Result<()> {
    let Some(root) = root else {
        return Ok(());
    };
    let source = path(root, host, "default");
    let bytes = match std::fs::read(&source) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let backup = source.with_extension("v2.json");
    let mut file = match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&backup)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    file.write_all(&bytes)?;
    file.sync_all()?;
    std::fs::File::open(root)?.sync_all()?;
    Ok(())
}

/// Before the first version 3 write over an older file, copies it once to
/// `….pre-v3.json`, so the layout can be put back for an older build
/// (`docs/panes.md`). An existing copy is never overwritten.
fn backup_before_upgrade(root: &Path, host: &str, session: &str) -> crate::Result<()> {
    let source = path(root, host, session);
    let mut bytes = Vec::new();
    match std::fs::File::open(&source) {
        Ok(file) => file
            .take((MAX_STATE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let version = serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .and_then(|value| value["version"].as_u64());
    if !matches!(version, Some(1 | 2)) {
        return Ok(());
    }
    let backup = source.with_extension("pre-v3.json");
    let mut file = match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&backup)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    file.write_all(&bytes)?;
    file.sync_all()?;
    Ok(())
}

/// Forgets a space whose server was stopped: without its saved layout the
/// sidebar no longer lists it. A layout that is already gone is not an error.
pub(super) fn remove_workspace(
    root: Option<&Path>,
    host: &str,
    session: &str,
) -> crate::Result<()> {
    let Some(root) = root else {
        return Ok(());
    };
    match std::fs::remove_file(path(root, host, session)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// Forgets every layout saved for `host` (#250): each space's file, the
/// `default` backup and any write a crash interrupted, all of which start
/// with the host's prefix. Holds the store lock, so a worker that has not
/// seen its stop flag yet cannot write one back afterwards. A layout that is
/// already gone is not an error.
pub(super) fn forget_host(root: Option<&Path>, host: &str) -> crate::Result<()> {
    let Some(root) = root else {
        return Ok(());
    };
    let _storage = LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let deleted = (root.to_owned(), host.to_owned());
    *DELETED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .entry(deleted)
        .or_default() += 1;
    let files = match std::fs::read_dir(root) {
        Ok(files) => files,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    // Hex digits never include '-', so one host's prefix is never the start
    // of another host's.
    let prefix = prefix(host);
    let mut removed = false;
    for file in files {
        let name = file?.file_name();
        if !name.to_str().is_some_and(|name| name.starts_with(&prefix)) {
            continue;
        }
        match std::fs::remove_file(root.join(&name)) {
            Ok(()) => removed = true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    if removed {
        std::fs::File::open(root)?.sync_all()?;
    }
    Ok(())
}

/// The host's remembered agents (`status/resume.rs`), by core id. The name
/// has the host's prefix, so `forget_host` removes it, and is no session's:
/// those are hex digits.
fn agents_stem(host: &str) -> String {
    format!("{}agents", prefix(host))
}

pub(super) fn agents_path(root: &Path, host: &str) -> PathBuf {
    root.join(format!("{}.json", agents_stem(host)))
}

/// How often `host` was deleted from the store at `root`: a connection that
/// began before the last time saves nothing more (`save_agents`).
pub(super) fn deletions(root: Option<&Path>, host: &str) -> u64 {
    let Some(root) = root else {
        return 0;
    };
    let deleted = DELETED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let host = (root.to_owned(), host.to_owned());
    deleted.get(&host).copied().unwrap_or_default()
}

/// `null` when nothing was saved.
pub(super) fn load_agents(root: Option<&Path>, host: &str) -> crate::Result<serde_json::Value> {
    let Some(root) = root else {
        return Ok(serde_json::Value::Null);
    };
    let mut bytes = Vec::new();
    match std::fs::File::open(agents_path(root, host)) {
        Ok(file) => file
            .take((MAX_STATE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(serde_json::Value::Null);
        }
        Err(error) => return Err(error.into()),
    };
    serde_json::from_slice(&bytes).map_err(|_| crate::Error::CoreState)
}

/// Replaces what is remembered for `core` and keeps the host's other cores,
/// without those saved longest ago when the file is full. Writes nothing
/// after `stop`, nor once the host was deleted after `since` (`deletions`):
/// folders and session ids go with their host, however late a list comes.
pub(super) fn save_agents(
    root: Option<&Path>,
    (host, core): (&str, &str),
    mut value: serde_json::Value,
    (stop, since): (&AtomicBool, u64),
) -> crate::Result<()> {
    let Some(root) = root else {
        return Ok(());
    };
    let _storage = LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if stop.load(Ordering::Acquire) || deletions(Some(root), host) != since {
        return Ok(());
    }
    let mut all = match load_agents(Some(root), host) {
        Ok(serde_json::Value::Object(all)) => all,
        _ => serde_json::Map::new(),
    };
    value["saved"] = milliseconds(std::time::SystemTime::now()).into();
    all.insert(core.to_owned(), value);
    while serde_json::to_vec(&all).is_ok_and(|bytes| bytes.len() > MAX_STATE_BYTES) {
        let others = all.iter().filter(|(id, _)| *id != core);
        let oldest = others.min_by_key(|(_, saved)| saved["saved"].as_u64());
        let Some(oldest) = oldest.map(|(id, _)| id.clone()) else {
            break;
        };
        all.remove(&oldest);
    }
    write_value(root, &agents_stem(host), &all.into())
}

fn save_value(
    root: Option<&Path>,
    host: &str,
    session: &str,
    value: serde_json::Value,
) -> crate::Result<()> {
    let Some(root) = root else {
        return Ok(());
    };
    write_value(root, &stem(host, session), &value)
}

/// Writes `<stem>.json` in `root`.
fn write_value(root: &Path, stem: &str, value: &serde_json::Value) -> crate::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(|_| crate::Error::CoreState)?;
    if bytes.len() > MAX_STATE_BYTES {
        return Err(crate::Error::CoreState);
    }
    let (name, pending) = (format!("{stem}.json"), format!("{stem}.pending"));
    Ok(crate::persist::write_atomic(root, &name, &pending, &bytes)?)
}

#[cfg(test)]
pub(super) fn load(root: Option<&Path>, host: &str) -> crate::Result<Saved> {
    let workspace = load_workspace(root, host, "default")?;
    Ok(workspace
        .tabs
        .into_iter()
        .nth(workspace.active)
        .map_or_else(Saved::default, |tab| tab.layout))
}

#[cfg(test)]
pub(super) fn save(root: Option<&Path>, host: &str, saved: &Saved) -> crate::Result<()> {
    save_value(
        root,
        host,
        "default",
        serde_json::json!({
            "version": 1, "host": host, "session": "default",
            "ids": saved.ids.iter().map(TerminalId::as_str).collect::<Vec<_>>(),
            "active": saved.active, "vertical": saved.vertical
        }),
    )
}
