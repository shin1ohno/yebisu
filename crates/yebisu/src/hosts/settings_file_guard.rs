//! Serializes host and consent mutations and invalidates stale editor tokens.
use crate::{Error, Result};
use std::{
    path::PathBuf,
    sync::{
        Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

static MUTATION: Mutex<()> = Mutex::new(());
static EPOCH: AtomicU64 = AtomicU64::new(1);
static FAILED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Token {
    pub(crate) root: PathBuf,
    pub(crate) target: String,
    pub(crate) epoch: u64,
}

pub(crate) struct Guard(MutexGuard<'static, ()>);

pub(crate) fn lock() -> Result<Guard> {
    match MUTATION.lock() {
        Ok(guard) if !FAILED.load(Ordering::Acquire) => Ok(Guard(guard)),
        _ => {
            FAILED.store(true, Ordering::Release);
            Err(Error::SettingsFileGuard)
        }
    }
}

pub(crate) fn current_epoch() -> Option<u64> {
    if FAILED.load(Ordering::Acquire) {
        None
    } else {
        Some(EPOCH.load(Ordering::Acquire))
    }
}

impl Guard {
    pub(crate) fn epoch(&self) -> Result<u64> {
        let _held = &self.0;
        current_epoch().ok_or(Error::SettingsFileGuard)
    }

    pub(crate) fn retire(&self) -> Result<()> {
        let epoch = self.epoch()?;
        match epoch.checked_add(1) {
            Some(next) => {
                EPOCH.store(next, Ordering::Release);
                Ok(())
            }
            None => {
                FAILED.store(true, Ordering::Release);
                Err(Error::SettingsFileGuard)
            }
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if std::thread::panicking() {
            FAILED.store(true, Ordering::Release);
        }
    }
}

#[cfg(all(test, not(target_os = "ios")))]
pub(super) fn exhaust_for_test() {
    EPOCH.store(u64::MAX, Ordering::Release);
}
