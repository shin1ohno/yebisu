//! Bounded local storage IO; this worker never obtains SSH authority.
use crate::{
    Error, Result,
    hosts::{SettingsFile, Store, settings_file_guard::Token},
};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError},
    thread,
};

#[cfg(all(test, not(target_os = "ios")))]
pub(super) static PAUSE_SAVE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
#[cfg(all(test, not(target_os = "ios")))]
pub(super) static SAVE_PAUSED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Identity {
    pub root: PathBuf,
    pub target: String,
    pub editor_epoch: u64,
    pub edit_revision: u64,
}

pub(super) enum Request {
    Load(Identity),
    Save(Identity, Token, SettingsFile),
}

pub(super) struct Reply {
    pub identity: Identity,
    pub result: Result<(Token, Option<SettingsFile>)>,
}

pub(super) struct Worker {
    input: SyncSender<Request>,
    output: Receiver<Reply>,
}

impl Worker {
    pub fn start() -> Result<Self> {
        let (input, requests) = mpsc::sync_channel::<Request>(1);
        let (replies, output) = mpsc::sync_channel::<Reply>(1);
        thread::Builder::new()
            .name("host-settings-entry".into())
            .spawn(crate::wake::inherit(move || {
                while let Ok(request) = requests.recv() {
                    let reply = execute(request);
                    if replies.send(reply).is_err() {
                        break;
                    }
                    crate::wake::raise();
                }
            }))
            .map_err(|_| Error::SettingsFileWorker)?;
        Ok(Self { input, output })
    }

    pub fn submit(&self, request: Request) -> Result<()> {
        self.input.try_send(request).map_err(|error| match error {
            TrySendError::Full(_) | TrySendError::Disconnected(_) => Error::SettingsFileWorker,
        })
    }

    pub fn poll(&self) -> Result<Option<Reply>> {
        match self.output.try_recv() {
            Ok(reply) => Ok(Some(reply)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(Error::SettingsFileWorker),
        }
    }
}

fn execute(request: Request) -> Reply {
    let (identity, operation) = match request {
        Request::Load(identity) => (identity, None),
        Request::Save(identity, token, file) => (identity, Some((token, file))),
    };
    let store = Store {
        root: identity.root.clone(),
    };
    let result = (|| {
        if let Some((token, file)) = operation {
            #[cfg(all(test, not(target_os = "ios")))]
            if PAUSE_SAVE.load(std::sync::atomic::Ordering::Acquire) {
                SAVE_PAUSED.store(true, std::sync::atomic::Ordering::Release);
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
                while PAUSE_SAVE.load(std::sync::atomic::Ordering::Acquire) {
                    if std::time::Instant::now() >= deadline {
                        return Err(Error::SettingsFileWorker);
                    }
                    thread::sleep(std::time::Duration::from_millis(1));
                }
            }
            #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
            if super::entry_fixture_enabled()
                && !file.reader_approved
                && std::env::var_os("YEBISU_P15_ENTRY_FAIL_OFF").is_some()
            {
                return Err(Error::SettingsFileWorker);
            }
            if token.root != identity.root || token.target != identity.target {
                return Err(Error::SettingsFileStale);
            }
            store.set_settings_file(&token, &file)?;
            let (read_token, read_file) = store.load_settings_file(&identity.target)?;
            if token != read_token || read_file.as_ref() != Some(&file) {
                return Err(Error::SettingsFileStale);
            }
            Ok((read_token, read_file))
        } else {
            #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
            if super::entry_fixture_enabled()
                && std::env::var_os("YEBISU_P15_ENTRY_DELAY_LOAD").is_some()
            {
                thread::sleep(std::time::Duration::from_secs(10));
            }
            store.load_settings_file(&identity.target)
        }
    })();
    Reply { identity, result }
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "worker_tests.rs"]
mod tests;
