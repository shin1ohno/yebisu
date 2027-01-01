//! App-lifetime coordination for local entry edits and durable revocation.
use super::worker::{Identity, Reply, Request, Worker};
use crate::{
    Error, Result,
    hosts::{SettingsFile, settings_file_guard::Token},
};
use std::{collections::BTreeSet, path::PathBuf};

type Key = (PathBuf, String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum IoState {
    Loading,
    Unsaved,
    Saving,
    Saved,
    NotSaved,
}

pub(super) struct Draft {
    pub identity: Identity,
    pub path: String,
    pub approved: bool,
    pub saved: Option<SettingsFile>,
    pub token: Option<Token>,
    pub state: IoState,
    pub dirty: bool,
}

enum Flight {
    Load(Identity),
    Save(Identity, bool),
    RevokeLoad(Identity),
    RevokeSave(Identity),
}

pub(crate) struct Coordinator {
    worker: Option<Worker>,
    flight: Option<Flight>,
    pending_revoke: Option<Identity>,
    denied: BTreeSet<Key>,
    deny_all: bool,
    next_epoch: u64,
    pub(super) draft: Option<Draft>,
    pub(super) ready_read: Option<Identity>,
    #[cfg(all(test, not(target_os = "ios")))]
    completed_save: Option<Identity>,
}

impl Default for Coordinator {
    fn default() -> Self {
        Self {
            worker: None,
            flight: None,
            pending_revoke: None,
            denied: BTreeSet::new(),
            deny_all: false,
            next_epoch: 1,
            draft: None,
            ready_read: None,
            #[cfg(all(test, not(target_os = "ios")))]
            completed_save: None,
        }
    }
}

impl Coordinator {
    /// The path as it was saved, for the device session, which compares it with
    /// the one on its card and records only whether they are equal.
    #[cfg(any(test, feature = "device-check"))]
    pub(crate) fn saved_path(&self) -> Option<&str> {
        let saved = self.draft.as_ref()?.saved.as_ref()?;
        Some(&saved.path)
    }

    fn key(identity: &Identity) -> Key {
        (identity.root.clone(), identity.target.clone())
    }
    fn worker(&mut self) -> Result<&Worker> {
        if self.worker.is_none() {
            self.worker = Some(Worker::start()?);
        }
        self.worker.as_ref().ok_or(Error::SettingsFileWorker)
    }
    fn advance(&mut self) -> Result<u64> {
        let current = self.next_epoch;
        self.next_epoch = current.checked_add(1).ok_or(Error::SettingsFileGuard)?;
        Ok(current)
    }
    pub(super) fn open(&mut self, root: PathBuf, target: String) -> Result<()> {
        self.retire();
        let identity = Identity {
            root,
            target,
            editor_epoch: self.advance()?,
            edit_revision: 0,
        };
        self.draft = Some(Draft {
            identity: identity.clone(),
            path: String::new(),
            approved: false,
            saved: None,
            token: None,
            state: IoState::Loading,
            dirty: false,
        });
        if self.flight.is_some() || self.pending_revoke.is_some() {
            return Ok(());
        }
        self.start_load(identity)
    }
    fn start_load(&mut self, identity: Identity) -> Result<()> {
        self.worker()?.submit(Request::Load(identity.clone()))?;
        self.flight = Some(Flight::Load(identity));
        Ok(())
    }
    pub(super) fn retire(&mut self) {
        self.ready_read = None;
        self.draft = None;
    }
    pub(super) fn edit_path(&mut self, path: String) -> Result<()> {
        if path.len() > 4096 {
            return Err(Error::SettingsFilePath);
        }
        let draft = self.draft.as_mut().ok_or(Error::SettingsFileStale)?;
        draft.identity.edit_revision = draft
            .identity
            .edit_revision
            .checked_add(1)
            .ok_or(Error::SettingsFileGuard)?;
        draft.path = path;
        draft.dirty = true;
        if draft.state != IoState::Loading {
            draft.state = IoState::Unsaved;
        }
        self.ready_read = None;
        Ok(())
    }
    pub(super) fn reject_input(&mut self) -> Result<()> {
        self.ready_read = None;
        if let Some(Flight::Save(_, read)) = self.flight.as_mut() {
            *read = false;
        }
        let path = self
            .draft
            .as_ref()
            .ok_or(Error::SettingsFileStale)?
            .path
            .clone();
        self.edit_path(path)
    }
    pub(super) fn approve(&mut self, approved: bool) -> Result<()> {
        let draft = self.draft.as_mut().ok_or(Error::SettingsFileStale)?;
        let key = Self::key(&draft.identity);
        if approved && (self.deny_all || self.denied.contains(&key)) {
            return Err(Error::SettingsFileStale);
        }
        draft.identity.edit_revision = draft
            .identity
            .edit_revision
            .checked_add(1)
            .ok_or(Error::SettingsFileGuard)?;
        draft.approved = approved;
        draft.dirty = true;
        self.ready_read = None;
        if approved {
            draft.state = IoState::Unsaved;
            return Ok(());
        }
        if !self.denied.contains(&key) && self.denied.len() >= 32 {
            self.deny_all = true;
            draft.state = IoState::NotSaved;
            return Err(Error::SettingsFileGuard);
        }
        self.denied.insert(key);
        draft.state = IoState::Saving;
        if self.pending_revoke.is_some() {
            draft.state = IoState::NotSaved;
            return Err(Error::SettingsFileWorker);
        }
        self.pending_revoke = Some(draft.identity.clone());
        self.kick()
    }
    pub(super) fn save(&mut self, read: bool) -> Result<()> {
        if self.flight.is_some() || self.pending_revoke.is_some() {
            return Err(Error::SettingsFileWorker);
        }
        let draft = self.draft.as_ref().ok_or(Error::SettingsFileStale)?;
        if draft.state == IoState::Loading
            || self.deny_all
            || self.denied.contains(&Self::key(&draft.identity))
            || read != draft.approved
        {
            return Err(Error::SettingsFileStale);
        }
        crate::host_settings::ConfigPath::new(&draft.path).map_err(|_| Error::SettingsFilePath)?;
        let identity = draft.identity.clone();
        let token = draft.token.clone().ok_or(Error::SettingsFileStale)?;
        let file = SettingsFile {
            path: draft.path.clone(),
            reader_approved: draft.approved,
        };
        self.worker()?
            .submit(Request::Save(identity.clone(), token, file))?;
        self.flight = Some(Flight::Save(identity, read));
        if let Some(draft) = self.draft.as_mut() {
            draft.state = IoState::Saving;
        }
        Ok(())
    }
    fn kick(&mut self) -> Result<()> {
        if self.flight.is_some() {
            return Ok(());
        }
        if let Some(identity) = self.pending_revoke.take() {
            if let Err(error) = self.worker()?.submit(Request::Load(identity.clone())) {
                self.pending_revoke = Some(identity);
                return Err(error);
            }
            self.flight = Some(Flight::RevokeLoad(identity));
        } else if let Some(draft) = self.draft.as_ref()
            && draft.state == IoState::Loading
        {
            self.start_load(draft.identity.clone())?;
        }
        Ok(())
    }
    pub(super) fn poll(&mut self) -> Result<()> {
        let Some(worker) = self.worker.as_ref() else {
            return self.kick();
        };
        let polled = worker.poll();
        let Some(reply) = (match polled {
            Ok(reply) => reply,
            Err(error) => {
                self.flight = None;
                self.worker = None;
                self.note_failure();
                return Err(error);
            }
        }) else {
            return Ok(());
        };
        let Some(flight) = self.flight.take() else {
            return Err(Error::SettingsFileWorker);
        };
        self.complete(flight, reply)?;
        self.kick()
    }
    #[cfg(all(test, not(target_os = "ios")))]
    pub(super) fn pending_save(&self) -> Option<Identity> {
        match &self.flight {
            Some(Flight::Save(identity, _)) => Some(identity.clone()),
            _ => None,
        }
    }
    #[cfg(all(test, not(target_os = "ios")))]
    pub(super) fn save_completed(&self, identity: &Identity) -> bool {
        self.completed_save.as_ref() == Some(identity)
            && self.pending_save().as_ref() != Some(identity)
    }
    fn complete(&mut self, flight: Flight, reply: Reply) -> Result<()> {
        let identity = match &flight {
            Flight::Load(i)
            | Flight::Save(i, _)
            | Flight::RevokeLoad(i)
            | Flight::RevokeSave(i) => i,
        };
        if *identity != reply.identity {
            return Err(Error::SettingsFileWorker);
        }
        let key = Self::key(identity);
        let result = reply.result;
        #[cfg(all(test, not(target_os = "ios")))]
        let is_save = matches!(&flight, Flight::Save(..));
        let read_intent = matches!(&flight, Flight::Save(_, true));
        match flight {
            Flight::RevokeLoad(identity) => match result {
                Ok((token, Some(mut file))) => {
                    file.reader_approved = false;
                    if self
                        .worker()?
                        .submit(Request::Save(identity.clone(), token, file))
                        .is_err()
                    {
                        self.mark_failed(&key);
                        return Ok(());
                    }
                    self.flight = Some(Flight::RevokeSave(identity));
                }
                Ok((token, None)) => {
                    self.denied.remove(&key);
                    self.mark_revoked(&key, Some((token, None)));
                }
                Err(_) => self.mark_failed(&key),
            },
            Flight::RevokeSave(_) => match result {
                Ok((token, file)) => {
                    self.denied.remove(&key);
                    self.mark_revoked(&key, Some((token, file)));
                }
                Err(_) => self.mark_failed(&key),
            },
            Flight::Load(identity) | Flight::Save(identity, _) => {
                if let Some(draft) = self.draft.as_mut()
                    && draft.identity.editor_epoch == identity.editor_epoch
                    && Self::key(&draft.identity) == key
                {
                    match result {
                        Ok((token, saved)) => {
                            draft.token = Some(token);
                            draft.saved = saved.clone();
                            #[cfg(all(test, not(target_os = "ios")))]
                            if is_save && saved.is_some() {
                                self.completed_save = Some(identity.clone());
                            }
                            if draft.identity.edit_revision == identity.edit_revision
                                && !self.denied.contains(&key)
                            {
                                if let Some(file) = saved {
                                    draft.path = file.path;
                                    draft.approved = file.reader_approved;
                                }
                                draft.dirty = false;
                                draft.state = IoState::Saved;
                                if read_intent && draft.approved {
                                    self.ready_read = Some(identity);
                                }
                            } else if self.denied.contains(&key) {
                                if draft.identity.edit_revision == identity.edit_revision
                                    && !draft.dirty
                                    && let Some(file) = saved
                                {
                                    draft.path = file.path;
                                }
                                draft.approved = false;
                                draft.state = if self.pending_revoke.is_some() {
                                    IoState::Saving
                                } else {
                                    IoState::NotSaved
                                };
                            } else {
                                draft.state = IoState::Unsaved;
                            }
                        }
                        Err(_) => draft.state = IoState::NotSaved,
                    }
                }
            }
        }
        Ok(())
    }
    fn mark_failed(&mut self, key: &Key) {
        if let Some(draft) = self.draft.as_mut()
            && &Self::key(&draft.identity) == key
        {
            draft.state = IoState::NotSaved;
        }
    }
    fn mark_revoked(&mut self, key: &Key, entry: Option<(Token, Option<SettingsFile>)>) {
        if let Some(draft) = self.draft.as_mut()
            && &Self::key(&draft.identity) == key
        {
            if let Some((token, file)) = entry {
                draft.token = Some(token);
                draft.saved = file;
            }
            draft.approved = false;
            draft.dirty = draft
                .saved
                .as_ref()
                .map_or(!draft.path.is_empty(), |file| file.path != draft.path);
            draft.state = if draft.dirty {
                IoState::Unsaved
            } else {
                IoState::Saved
            };
        }
    }
    pub(super) fn is_current_approved(&self, identity: &Identity) -> bool {
        let Some(draft) = self.draft.as_ref() else {
            return false;
        };
        let key = Self::key(identity);
        draft.identity == *identity
            && !self.deny_all
            && !self.denied.contains(&key)
            && !draft.dirty
            && draft.state == IoState::Saved
            && draft.approved
            && draft
                .saved
                .as_ref()
                .is_some_and(|file| file.reader_approved && file.path == draft.path)
            && draft.token.as_ref().is_some_and(|token| {
                crate::hosts::settings_file_guard::current_epoch() == Some(token.epoch)
            })
    }

    pub(super) fn read_again(&mut self) -> Result<()> {
        let identity = self
            .draft
            .as_ref()
            .ok_or(Error::SettingsFileStale)?
            .identity
            .clone();
        if self.flight.is_some()
            || self.pending_revoke.is_some()
            || !self.is_current_approved(&identity)
        {
            return Err(Error::SettingsFileStale);
        }
        self.ready_read = Some(identity);
        Ok(())
    }

    pub(super) fn note_failure(&mut self) {
        if let Some(draft) = self.draft.as_mut() {
            draft.state = IoState::NotSaved;
        }
        self.ready_read = None;
    }
    pub(super) fn reconcile_saved_hosts(&mut self, root: &std::path::Path, hosts: &[String]) {
        self.denied
            .retain(|(entry_root, target)| entry_root != root || hosts.contains(target));
    }
    pub(super) fn is_denied(&self) -> bool {
        self.deny_all
            || self
                .draft
                .as_ref()
                .is_some_and(|draft| self.denied.contains(&Self::key(&draft.identity)))
    }
    pub(super) fn retry_revoke(&mut self) -> Result<()> {
        let draft = self.draft.as_mut().ok_or(Error::SettingsFileStale)?;
        if !self.denied.contains(&Self::key(&draft.identity)) || self.pending_revoke.is_some() {
            return Err(Error::SettingsFileStale);
        }
        draft.state = IoState::Saving;
        self.pending_revoke = Some(draft.identity.clone());
        self.kick()
    }
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "editor_tests.rs"]
mod tests;
