//! The recordings on this iPad's disk. Workers only: every call may read, write
//! or wait for the disk.
//!
//! ```text
//! hosts                        which saved host is which recorder
//! recent                       the queries used last
//! <host>/catalog               the host's list of files, and how far it was read
//! <host>/report                the last report received
//! <host>/text/<id>.<p>         piece p of a search index file
//! <host>/terminals/<uid>/key   that terminal's own random key, wrapped
//! <host>/terminals/<uid>/<n>.<p>   piece p of segment n
//! ```
//!
//! Every file is sealed, all of it under a key that only this iPad's Keychain
//! holds. A file of the host is kept in pieces of [`PIECE`] bytes, and its last
//! piece is written only once the whole was found to have the announced SHA-256.
//! So a file whose last piece is there is complete, and one that was
//! interrupted goes on behind the pieces that are.
//!
//! A piece may be lost in a crash of the iPad; that shows when it is read, and
//! then the file is dropped and fetched again. The catalog is never lost: its
//! cursor moves only once the files that had to go are gone and the catalog
//! itself is on the disk.
#[cfg(target_os = "ios")]
mod backup;
pub(crate) mod catalog;
pub(crate) mod disk;
mod download;
pub(crate) mod paged;
mod room;
mod stored;
pub(crate) mod vault;

pub(crate) use download::{Download, Progress};
pub(crate) use room::Room;
#[cfg(test)]
pub(crate) use stored::is_damage;
pub(crate) use stored::{Bad, Stored};

use crate::{Error, Result};
use catalog::{Catalog, Item, Leaving};
use disk::{Disk, Watched};
use paged::{Blocks, Paged};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};
use stored::copy;
use vault::{Refused, Vault};
use yebisu_recall::{
    Error as Damage,
    codec::{Reader, Writer},
    model::{HostId, Moment, TerminalUid},
    sealed::{Key, Opened, seal},
    sync::{Called, Change, FileName, MAX_GET},
};

/// Bytes of one piece in the clear: what one request brings, so that every
/// answer that arrived is kept.
pub(crate) const PIECE: u64 = MAX_GET as u64;
/// Bytes kept of all hosts together, until the owner chooses.
pub(crate) const LIMIT: u64 = 10_000_000_000;
/// Bytes of the iPad's disk that recordings leave to iPadOS, to other apps and to
/// what this app keeps besides.
pub(crate) const RESERVE: u64 = 2_000_000_000;
/// Bytes of the catalog and of a report, sealed.
const MAX_SMALL: u64 = 128 << 20;
/// Hosts remembered: far more than can be saved.
const MAX_HOSTS: usize = 256;

/// Why there is no store.
#[derive(Debug)]
pub(crate) enum Shut {
    Locked,
    KeyLost,
    Failed(Error),
}

impl From<io::Error> for Shut {
    fn from(error: io::Error) -> Self {
        Self::Failed(error.into())
    }
}

impl From<Error> for Shut {
    fn from(error: Error) -> Self {
        Self::Failed(error)
    }
}

pub(crate) struct Store {
    root: PathBuf,
    key: Key,
    disk: Watched,
    limit: u64,
    /// Bytes of this iPad's disk that others need.
    reserve: u64,
    inner: Mutex<Inner>,
    /// Held from the moment files are given up until they have left the disk:
    /// nothing of them may be fetched again before that.
    leaving: Mutex<()>,
    /// Held while a catalog or `hosts` is written, so that the newer one is
    /// the one that stays.
    writing: Mutex<()>,
}

#[derive(Default)]
struct Inner {
    targets: BTreeMap<String, HostId>,
    hosts: BTreeMap<HostId, Shelf>,
}

/// One host's part.
#[derive(Default)]
pub(crate) struct Shelf {
    pub(crate) catalog: Catalog,
    /// Bytes stored of all its files.
    pub(crate) stored: u64,
    /// Grows with every change of the catalog or of what is stored.
    pub(crate) revision: u64,
    /// The catalog knows something that its file does not. Never the cursor.
    dirty: bool,
    /// Only the moment of the last look at the list is newer than the file:
    /// that alone is not worth a write each time.
    looked: bool,
    keys: BTreeMap<TerminalUid, Key>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Writes down what of a file is there; false when there is no such file.
fn note(item: Option<&mut Item>, pieces: u64) -> bool {
    item.map(|item| item.stored = item.len.min(pieces * PIECE))
        .is_some()
}

/// How many pieces a file has.
fn pieces(len: u64) -> u64 {
    len.div_ceil(PIECE).max(1)
}

fn read_small(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_SMALL + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_SMALL {
        return Err(Damage::Invalid("size of a sealed file").into());
    }
    Ok(bytes)
}

/// Whether anything was stored here: then the key must be the one it had.
fn used(root: &Path) -> io::Result<bool> {
    let names = disk::names(root)?;
    Ok(names
        .iter()
        .any(|name| !disk::is_unfinished(Path::new(name))))
}

impl Store {
    /// Opens the store, and sets it up where nothing is yet.
    pub(crate) fn open(
        root: &Path,
        vault: &dyn Vault,
        disk: Arc<dyn Disk>,
        limit: u64,
    ) -> Result<Self, Shut> {
        disk.create_folder(root)?;
        #[cfg(target_os = "ios")]
        if !backup::exclude(root) {
            tracing::warn!("recordings could not be kept out of backups");
        }
        let shut = |refused| match refused {
            Refused::Locked => Shut::Locked,
            Refused::Failed => Shut::Failed(Error::RecordingKey),
        };
        let key = match vault.read().map_err(shut)? {
            Some(key) => key,
            None if used(root)? => return Err(Shut::KeyLost),
            None => {
                let key = Key::generate().map_err(Error::from)?;
                vault.save(&key).map_err(shut)?;
                key
            }
        };
        let store = Self {
            root: root.to_owned(),
            key,
            disk: Watched::new(disk),
            limit,
            reserve: 0,
            inner: Mutex::default(),
            leaving: Mutex::default(),
            writing: Mutex::default(),
        };
        store.load()?;
        Ok(store)
    }

    /// Leaves `reserve` bytes of the disk to iPadOS and other apps.
    pub(crate) fn reserving(self, reserve: u64) -> Self {
        Self { reserve, ..self }
    }

    /// Deletes everything that is stored: the key for it is lost, or the owner
    /// asked. The key itself stays, if there is one.
    pub(crate) fn wipe(root: &Path, disk: &dyn Disk) -> Result<()> {
        for name in disk::names(root)? {
            let path = root.join(name);
            disk::gone(if path.is_dir() {
                disk.remove_folder(&path)
            } else {
                disk.remove_file(&path)
            })?;
        }
        Ok(disk.sync_folder(root)?)
    }

    fn load(&self) -> Result<(), Shut> {
        let hosts = self.root.join("hosts");
        let known = match self.unseal(&hosts, "hosts") {
            Ok(plain) => read_targets(&plain).ok(),
            Err(Error::Storage(error)) if error.kind() == io::ErrorKind::NotFound => None,
            Err(Error::Recording(_)) => None,
            Err(error) => return Err(error.into()),
        };
        let (mut opened, mut refused) = (known.is_some(), false);
        let mut inner = Inner::default();
        for name in disk::names(&self.root)? {
            let path = self.root.join(&name);
            if disk::is_unfinished(&path) {
                // A file that was being written, or a host that was being
                // removed.
                disk::gone(if path.is_dir() {
                    self.disk.remove_folder(&path)
                } else {
                    self.disk.remove_file(&path)
                })?;
                continue;
            }
            let Ok(id) = name.parse::<HostId>() else {
                continue;
            };
            let catalog = match self.unseal(&path.join("catalog"), &label(id, "catalog")) {
                Ok(plain) => {
                    opened = true;
                    Catalog::decode(&plain).unwrap_or_default()
                }
                Err(Error::Storage(error)) if error.kind() != io::ErrorKind::NotFound => {
                    return Err(Error::Storage(error).into());
                }
                Err(error) => {
                    refused |= matches!(error, Error::Recording(_));
                    Catalog::default()
                }
            };
            inner.hosts.insert(
                id,
                Shelf {
                    catalog,
                    ..Shelf::default()
                },
            );
        }
        // Not one file opens with this key: it is not theirs. One damaged file
        // beside others that open is only that.
        if refused && !opened {
            return Err(Shut::KeyLost);
        }
        for (id, shelf) in &mut inner.hosts {
            self.look(*id, shelf)?;
        }
        inner.targets = known.clone().unwrap_or_default();
        *lock(&self.inner) = inner;
        if known.is_none() {
            // Also the first file of a new store: from now on the key matters.
            self.save_targets()?;
        }
        Ok(())
    }

    /// Finds out what of the catalog is on the disk, and removes what is not in
    /// the catalog.
    fn look(&self, id: HostId, shelf: &mut Shelf) -> Result<()> {
        let home = self.home(id);
        let texts = home.join("text");
        let known = &mut shelf.catalog.texts;
        self.look_in(&texts, disk::names(&texts)?, |id, pieces| {
            note(known.get_mut(&id), pieces)
        })?;
        let terminals = home.join("terminals");
        for name in disk::names(&terminals)? {
            let folder = terminals.join(&name);
            let uid = name.parse::<TerminalUid>().ok();
            let known = uid.and_then(|uid| shelf.catalog.terminals.get_mut(&uid));
            let names = disk::names(&folder)?;
            let Some(known) = known.filter(|_| names.iter().any(|name| name == "key")) else {
                // Without its key nothing in it can be read.
                self.disk.remove_folder(&folder)?;
                continue;
            };
            self.look_in(&folder, names, |index, pieces| {
                let index = u32::try_from(index).ok();
                note(
                    index.and_then(|index| known.segments.get_mut(&index)),
                    pieces,
                )
            })?;
        }
        shelf.count();
        Ok(())
    }

    /// Tells `note` how many pieces of each file are there from its start on.
    /// When that knows no such file, the pieces go.
    fn look_in(
        &self,
        folder: &Path,
        names: Vec<String>,
        mut note: impl FnMut(u64, u64) -> bool,
    ) -> Result<()> {
        let mut found: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
        for name in names {
            let parts = name.split_once('.');
            let parts =
                parts.and_then(|(file, piece)| Some((file.parse().ok()?, piece.parse().ok()?)));
            match parts {
                Some((file, piece)) => found.entry(file).or_default().push(piece),
                None if name == "key" => {}
                None => disk::gone(self.disk.remove_file(&folder.join(name)))?,
            }
        }
        for (file, mut there) in found {
            there.sort_unstable();
            let whole = there
                .iter()
                .zip(0..)
                .take_while(|(got, want)| **got == *want);
            if note(file, whole.count() as u64) {
                continue;
            }
            for piece in there {
                let path = folder.join(format!("{file}.{piece}"));
                disk::gone(self.disk.remove_file(&path))?;
            }
        }
        Ok(())
    }

    fn home(&self, id: HostId) -> PathBuf {
        self.root.join(id.to_string())
    }

    fn folder(&self, id: HostId, name: &FileName) -> PathBuf {
        match name {
            FileName::Segment { uid, .. } => self.home(id).join("terminals").join(uid.to_string()),
            FileName::Index { .. } => self.home(id).join("text"),
        }
    }

    fn unseal(&self, path: &Path, label: &str) -> Result<Vec<u8>> {
        let sealed = read_small(path)?;
        Ok(Opened::open(&self.key, label, sealed)?.read_all()?)
    }

    fn save_targets(&self) -> Result<()> {
        let _writing = lock(&self.writing);
        let mut plain = Vec::new();
        {
            let inner = lock(&self.inner);
            plain.number(inner.targets.len() as u64);
            for (target, id) in &inner.targets {
                plain.text(target);
                plain.extend_from_slice(&id.0);
            }
        }
        let sealed = seal(&self.key, "hosts", &plain)?;
        Ok(disk::replace(
            &self.disk,
            &self.root.join("hosts"),
            &sealed,
        )?)
    }

    fn save_catalog(&self, id: HostId) -> Result<()> {
        let _writing = lock(&self.writing);
        let (plain, before) = match lock(&self.inner).hosts.get_mut(&id) {
            Some(shelf) => {
                let before = (shelf.dirty, shelf.looked);
                (shelf.dirty, shelf.looked) = (false, false);
                (shelf.catalog.encode(), before)
            }
            None => return Ok(()),
        };
        let saved = self.write_catalog(id, &plain);
        if saved.is_err()
            && let Some(shelf) = lock(&self.inner).hosts.get_mut(&id)
        {
            // It is still to be written, whoever comes next.
            shelf.dirty |= before.0;
            shelf.looked |= before.1;
        }
        saved
    }

    fn write_catalog(&self, id: HostId, plain: &[u8]) -> Result<()> {
        let sealed = seal(&self.key, &label(id, "catalog"), plain)?;
        let home = self.home(id);
        self.disk.create_folder(&home)?;
        Ok(disk::replace(&self.disk, &home.join("catalog"), &sealed)?)
    }

    /// Runs `read` on a host's part. It holds up the other workers: no files.
    pub(crate) fn with<T>(&self, id: HostId, read: impl FnOnce(&Shelf) -> T) -> Option<T> {
        lock(&self.inner).hosts.get(&id).map(read)
    }

    pub(crate) fn targets(&self) -> BTreeMap<String, HostId> {
        lock(&self.inner).targets.clone()
    }

    pub(crate) fn ids(&self) -> Vec<HostId> {
        lock(&self.inner).hosts.keys().copied().collect()
    }

    pub(crate) fn stored(&self) -> u64 {
        lock(&self.inner).hosts.values().map(|one| one.stored).sum()
    }

    /// The host that has a terminal.
    pub(crate) fn find(&self, uid: TerminalUid) -> Option<HostId> {
        let inner = lock(&self.inner);
        let mut hosts = inner.hosts.iter();
        hosts
            .find(|(_, shelf)| shelf.catalog.terminals.contains_key(&uid))
            .map(|(id, _)| *id)
    }

    /// `target` answered as this recorder.
    pub(crate) fn bind(&self, target: &str, id: HostId) -> Result<()> {
        {
            let mut inner = lock(&self.inner);
            inner.hosts.entry(id).or_default();
            if inner.targets.get(target) == Some(&id) {
                return Ok(());
            }
            if inner.targets.len() >= MAX_HOSTS {
                return Err(Damage::Invalid("number of hosts").into());
            }
            inner.targets.insert(target.to_owned(), id);
        }
        self.save_targets()
    }

    /// Deletes what no saved host stands for any more. `saved` must come from a
    /// list that was read without an error.
    pub(crate) fn keep_hosts(&self, saved: &[String]) -> Result<()> {
        let (gone, changed) = {
            let mut inner = lock(&self.inner);
            let mut removed = Vec::new();
            inner.targets.retain(|target, id| {
                let kept = saved.contains(target);
                removed.extend((!kept).then_some(*id));
                kept
            });
            let changed = !removed.is_empty();
            let bound: Vec<HostId> = inner.targets.values().copied().collect();
            // One that nothing saved is known to be may belong to a host whose
            // name was lost, and which shows itself when it answers again.
            let all_known = saved
                .iter()
                .all(|target| inner.targets.contains_key(target));
            let goes = |id: &&HostId| !bound.contains(id) && (all_known || removed.contains(id));
            let gone: Vec<HostId> = inner.hosts.keys().filter(goes).copied().collect();
            for id in &gone {
                inner.hosts.remove(id);
            }
            (gone, changed)
        };
        for id in gone {
            // Out of the way in one step; the rest a start finishes.
            let home = self.home(id);
            let away = self.root.join(format!("{id}.new"));
            disk::gone(self.disk.remove_folder(&away))?;
            disk::gone(self.disk.rename(&home, &away))?;
            self.disk.sync_folder(&self.root)?;
            disk::gone(self.disk.remove_folder(&away))?;
        }
        if changed { self.save_targets() } else { Ok(()) }
    }

    /// Takes in one page of the host's list: what is gone leaves the disk first,
    /// then the cursor moves. Returns the terminals of which no replay is left.
    pub(crate) fn apply(&self, id: HostId, page: Listed, now: Moment) -> Result<Vec<TerminalUid>> {
        let mut leaving = Leaving::default();
        // A page that says something impossible is not counted as read, but
        // what it said must go before that goes.
        let mut bad = None;
        let before = {
            let mut inner = lock(&self.inner);
            let shelf = inner.hosts.entry(id).or_default();
            let before = shelf.catalog.cursor;
            if page.reset {
                shelf.catalog.restart();
            }
            for change in page.changes {
                bad = shelf.catalog.change(change, &mut leaving).err();
                if bad.is_some() {
                    break;
                }
            }
            if bad.is_none() {
                shelf.catalog.learn(page.named);
                if !page.more {
                    shelf.catalog.finish(now, &mut leaving);
                }
                shelf.catalog.cursor = Some(page.next);
            }
            for uid in &leaving.terminals {
                shelf.keys.remove(uid);
            }
            shelf.count();
            before
        };
        let kept = self
            .leave(id, &leaving)
            .and_then(|()| self.save_catalog(id));
        if kept.is_err() {
            // Read the page again: it changes nothing twice.
            let mut inner = lock(&self.inner);
            if let Some(shelf) = inner.hosts.get_mut(&id) {
                shelf.catalog.cursor = before;
                // The rest of it is known, and still to be written.
                shelf.dirty = true;
            }
        }
        kept.and(bad.map_or(Ok(leaving.terminals), |bad| Err(bad.into())))
    }

    /// The host confirmed that a terminal is forgotten.
    pub(crate) fn forget(&self, id: HostId, uid: TerminalUid) -> Result<()> {
        let mut leaving = Leaving::default();
        {
            let mut inner = lock(&self.inner);
            let shelf = inner.hosts.entry(id).or_default();
            shelf.catalog.forget(uid, &mut leaving)?;
            shelf.keys.remove(&uid);
            shelf.dirty = true;
            shelf.count();
        }
        self.leave(id, &leaving)?;
        self.save_catalog(id)
    }

    /// Lets index files go that the host has merged into others, if all of those
    /// are here. Returns whether any went.
    pub(crate) fn settle(&self, id: HostId) -> Result<bool> {
        let mut leaving = Leaving::default();
        if let Some(shelf) = lock(&self.inner).hosts.get_mut(&id) {
            shelf.catalog.settle(&mut leaving);
            if !leaving.files.is_empty() {
                shelf.count();
            }
        }
        if leaving.files.is_empty() {
            return Ok(false);
        }
        // A kill before the list is written costs nothing: a merged file that is
        // not there is not asked for again.
        self.leave(id, &leaving)?;
        self.save_catalog(id)?;
        Ok(true)
    }

    fn leave(&self, id: HostId, leaving: &Leaving) -> Result<()> {
        let _leaving = lock(&self.leaving);
        for uid in &leaving.terminals {
            let folder = self.home(id).join("terminals").join(uid.to_string());
            if folder.is_dir() {
                // The key first: from here on nothing in the folder can be read.
                disk::gone(self.disk.remove_file(&folder.join("key")))?;
                self.disk.sync_folder(&folder)?;
                disk::gone(self.disk.remove_folder(&folder))?;
            }
        }
        for name in &leaving.files {
            self.unlink(id, name)?;
        }
        Ok(())
    }

    /// Removes every piece of a file, the last ones first, so that what stays
    /// after a kill is never taken for a whole file.
    fn unlink(&self, id: HostId, name: &FileName) -> Result<()> {
        let folder = self.folder(id, name);
        let file = match name {
            FileName::Segment { index, .. } => u64::from(*index),
            FileName::Index { id } => *id,
        };
        let mut found: Vec<u64> = match name {
            // Most segments have one piece, and a folder can have thousands.
            FileName::Segment { .. } => (0..)
                .take_while(|piece| folder.join(format!("{file}.{piece}")).exists())
                .collect(),
            FileName::Index { .. } => disk::names(&folder)?
                .iter()
                .filter_map(|name| name.split_once('.'))
                .filter(|(of, _)| of.parse() == Ok(file))
                .filter_map(|(_, piece)| piece.parse().ok())
                .collect(),
        };
        found.sort_unstable();
        for piece in found.into_iter().rev() {
            disk::gone(
                self.disk
                    .remove_file(&folder.join(format!("{file}.{piece}"))),
            )?;
        }
        Ok(())
    }

    /// The key of a terminal's files, made when its first one arrives.
    fn terminal_key(&self, id: HostId, uid: TerminalUid, make: bool) -> Result<Key> {
        if let Some(key) = self
            .with(id, |shelf| shelf.keys.get(&uid).cloned())
            .flatten()
        {
            return Ok(key);
        }
        let folder = self.home(id).join("terminals").join(uid.to_string());
        let path = folder.join("key");
        let label = label(id, &uid.to_string());
        let key = match read_small(&path) {
            Ok(wrapped) => self.key.unwrap_key(&wrapped, &label)?,
            Err(Error::Storage(error)) if make && error.kind() == io::ErrorKind::NotFound => {
                let key = Key::generate()?;
                self.disk.create_folder(&folder)?;
                disk::replace(&self.disk, &path, &self.key.wrap(&key, &label)?)?;
                key
            }
            Err(error) => return Err(error),
        };
        let mut inner = lock(&self.inner);
        if let Some(shelf) = inner.hosts.get_mut(&id)
            && shelf.catalog.terminals.contains_key(&uid)
        {
            shelf.keys.insert(uid, key.clone());
        }
        Ok(key)
    }

    fn file_key(&self, id: HostId, name: &FileName, make: bool) -> Result<Key> {
        match name {
            FileName::Segment { uid, .. } => self.terminal_key(id, *uid, make),
            FileName::Index { .. } => {
                if make {
                    self.disk.create_folder(&self.folder(id, name))?;
                }
                Ok(self.key.clone())
            }
        }
    }

    /// A whole file, for one that fits into memory.
    pub(crate) fn read(&self, id: HostId, name: &FileName) -> Result<Vec<u8>> {
        let file = self.open_file(id, name)?;
        let len = usize::try_from(file.len()).map_err(|_| Damage::Invalid("size of a file"))?;
        file.read_at(0, len)
    }

    /// Whether the disk refused something for want of room, and nothing was
    /// given up since.
    pub(crate) fn was_full(&self) -> bool {
        self.disk.is_full()
    }

    /// A file for reading any part of it. Only one that is complete opens.
    pub(crate) fn open_file(&self, id: HostId, name: &FileName) -> Result<Stored> {
        let item = self.with(id, |shelf| shelf.catalog.item(name).copied());
        let item = item.flatten().filter(Item::held);
        let item = item.ok_or(io::Error::from(io::ErrorKind::NotFound))?;
        Ok(Stored {
            folder: self.folder(id, name),
            key: self.file_key(id, name, false).map_err(copy)?,
            host: id,
            name: name.clone(),
            len: item.len,
            open: Mutex::default(),
        })
    }

    /// The same, for reading small parts of it from several threads.
    pub(crate) fn open_paged(
        &self,
        id: HostId,
        name: &FileName,
        blocks: &Arc<Blocks>,
    ) -> Result<Paged> {
        let file = self.open_file(id, name)?;
        Ok(Paged::new(file, Arc::clone(blocks)))
    }

    /// Whether all of a file is here and still wanted.
    pub(crate) fn holds(&self, id: HostId, name: &FileName) -> bool {
        let held = |shelf: &Shelf| shelf.catalog.item(name).is_some_and(Item::held);
        self.with(id, held).unwrap_or(false)
    }

    /// Whether the host has a file, or this iPad has it still.
    pub(crate) fn lists(&self, id: HostId, name: &FileName) -> bool {
        self.with(id, |shelf| shelf.catalog.item(name).is_some())
            .unwrap_or(false)
    }

    /// The files here that an earlier version of this app could not read, no
    /// longer marked as such.
    pub(crate) fn take_newer(&self) -> Vec<(HostId, FileName)> {
        let mut inner = lock(&self.inner);
        let mut found = Vec::new();
        for (id, shelf) in &mut inner.hosts {
            let names = shelf.catalog.take_newer();
            shelf.dirty |= !names.is_empty();
            found.extend(names.into_iter().map(|name| (*id, name)));
        }
        found
    }

    /// Whether a file is wanted and still to be fetched.
    pub(crate) fn misses(&self, id: HostId, name: &FileName) -> bool {
        let misses = |shelf: &Shelf| shelf.catalog.item(name).is_some_and(Item::is_wanted);
        self.with(id, misses).unwrap_or(false)
    }

    /// A complete file did not read. Returns whether it is of no use any more.
    pub(crate) fn unread(&self, id: HostId, name: &FileName, bad: Bad) -> Result<bool> {
        if !self.holds(id, name) {
            return Ok(false);
        }
        let mark = |mark: &mut dyn FnMut(&mut Item)| {
            let mut inner = lock(&self.inner);
            let shelf = inner.hosts.get_mut(&id);
            let item = shelf.and_then(|shelf| {
                shelf.revision += 1;
                shelf.dirty = true;
                shelf.catalog.item_mut(name)
            });
            item.map(mark);
        };
        match bad {
            Bad::Copy => {}
            Bad::Unreadable => mark(&mut |item| item.refused = true),
            Bad::Newer => {
                mark(&mut |item| item.newer = true);
                return Ok(true);
            }
        }
        self.damaged(id, name)?;
        Ok(true)
    }

    /// A file came, and was not what the host announced.
    pub(crate) fn missed(&self, id: HostId, name: &FileName) {
        if let Some(shelf) = lock(&self.inner).hosts.get_mut(&id)
            && let Some(item) = shelf.catalog.item_mut(name)
        {
            item.tries = item.tries.saturating_add(1);
            shelf.revision += 1;
        }
    }

    /// The owner wants what was given up to be fetched once more.
    pub(crate) fn try_again(&self, id: HostId) {
        self.learn(id, |catalog| {
            catalog.try_again();
            true
        });
    }

    /// What is here of a file goes, and it is fetched again.
    pub(crate) fn damaged(&self, id: HostId, name: &FileName) -> Result<()> {
        let _leaving = lock(&self.leaving);
        {
            let mut inner = lock(&self.inner);
            let Some(shelf) = inner.hosts.get_mut(&id) else {
                return Ok(());
            };
            if shelf.catalog.is_merged(name) {
                // The host has it no longer: what is in it comes merged.
                shelf.catalog.remove(name);
            } else if let Some(item) = shelf.catalog.item_mut(name) {
                item.stored = 0;
            }
            if let FileName::Segment { uid, .. } = name {
                // Perhaps it was the key that did not read.
                shelf.keys.remove(uid);
            }
            shelf.count();
        }
        if let FileName::Segment { uid, .. } = name
            && matches!(self.terminal_key(id, *uid, false), Err(Error::Recording(_)))
        {
            // Then nothing of that terminal reads.
            let folder = self.folder(id, name);
            disk::gone(self.disk.remove_folder(&folder))?;
            let mut inner = lock(&self.inner);
            if let Some(shelf) = inner.hosts.get_mut(&id) {
                if let Some(terminal) = shelf.catalog.terminals.get_mut(uid) {
                    terminal
                        .segments
                        .values_mut()
                        .for_each(|item| item.stored = 0);
                }
                shelf.count();
            }
            return Ok(());
        }
        self.unlink(id, name)
    }

    /// Changes what is known of a host besides its files. It is kept with the
    /// next page, or by [`Self::flush`].
    pub(crate) fn learn(&self, id: HostId, learn: impl FnOnce(&mut Catalog) -> bool) {
        if let Some(shelf) = lock(&self.inner).hosts.get_mut(&id)
            && learn(&mut shelf.catalog)
        {
            shelf.dirty = true;
            shelf.revision += 1;
        }
    }

    /// The host's list was read to its end, and nothing was new.
    pub(crate) fn looked(&self, id: HostId, at: Moment) {
        if let Some(shelf) = lock(&self.inner).hosts.get_mut(&id) {
            shelf.catalog.complete_at = Some(at);
            shelf.looked = true;
            shelf.revision += 1;
        }
    }

    /// Writes down what [`Self::learn`] changed, and at the `end` of a session
    /// also when the list was last read.
    pub(crate) fn flush(&self, id: HostId, end: bool) -> Result<()> {
        match self.with(id, |shelf| shelf.dirty || (end && shelf.looked)) {
            Some(true) => self.save_catalog(id),
            _ => Ok(()),
        }
    }

    /// Whether anybody forgot this terminal.
    pub(crate) fn is_forgotten(&self, uid: TerminalUid) -> bool {
        let inner = lock(&self.inner);
        let mut hosts = inner.hosts.values();
        hosts.any(|shelf| shelf.catalog.forgotten.contains(&uid))
    }

    pub(crate) fn save_recent(&self, queries: &[String]) -> Result<()> {
        let mut plain = Vec::new();
        plain.number(queries.len() as u64);
        queries.iter().for_each(|query| plain.text(query));
        let sealed = seal(&self.key, "recent", &plain)?;
        Ok(disk::replace(
            &self.disk,
            &self.root.join("recent"),
            &sealed,
        )?)
    }

    pub(crate) fn load_recent(&self) -> Result<Vec<String>> {
        const WHAT: &str = "recent queries";
        let plain = self.unseal(&self.root.join("recent"), "recent")?;
        let mut from = Reader::new(&plain);
        let count = from.count(MAX_HOSTS, WHAT)?;
        let queries = (0..count).map(|_| Ok(from.text(4096, WHAT)?.to_owned()));
        queries.collect()
    }

    /// Keeps the last report as it came, with the moment it did.
    pub(crate) fn save_report(&self, id: HostId, at: Moment, json: &[u8]) -> Result<()> {
        let mut plain = Vec::with_capacity(json.len() + 10);
        plain.number(at.0);
        plain.extend_from_slice(json);
        let sealed = seal(&self.key, &label(id, "report"), &plain)?;
        let home = self.home(id);
        self.disk.create_folder(&home)?;
        Ok(disk::replace(&self.disk, &home.join("report"), &sealed)?)
    }

    pub(crate) fn load_report(&self, id: HostId) -> Result<(Moment, Vec<u8>)> {
        let plain = self.unseal(&self.home(id).join("report"), &label(id, "report"))?;
        let mut from = Reader::new(&plain);
        let at = Moment(from.number("report")?);
        let start = plain.len() - from.remaining();
        Ok((at, plain[start..].to_vec()))
    }
}

impl Shelf {
    fn count(&mut self) {
        self.stored = self.catalog.items().map(|(_, item)| item.stored).sum();
        self.revision += 1;
    }
}

/// One answer to a request for the list.
#[derive(Debug, Default)]
pub(crate) struct Listed {
    pub(crate) changes: Vec<Change>,
    pub(crate) next: u64,
    pub(crate) more: bool,
    pub(crate) reset: bool,
    /// Whose text is in the index files among the changes.
    pub(crate) named: Vec<Called>,
}

/// What a sealed file is bound to: one cannot stand in for another.
fn label(id: HostId, what: &str) -> String {
    format!("{id} {what}")
}

fn read_targets(plain: &[u8]) -> Result<BTreeMap<String, HostId>> {
    const WHAT: &str = "list of hosts";
    let mut from = Reader::new(plain);
    let mut targets = BTreeMap::new();
    for _ in 0..from.count(MAX_HOSTS, WHAT)? {
        let target = from.text(4096, WHAT)?.to_owned();
        targets.insert(target, HostId(from.array(WHAT)?));
    }
    Ok(targets)
}

#[cfg(test)]
#[path = "store/store_tests.rs"]
mod tests;
