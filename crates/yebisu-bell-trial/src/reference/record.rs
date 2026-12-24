use std::fs::File;
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use serde_json::{Value, json};
use yebisu_bell_trial::book::unix_ms;
use yebisu_bell_trial::{Error, Result};

use crate::mutant::Mutant;

/// The append-only host record of one epoch.
pub struct Record {
    epoch: String,
    begin: Instant,
    inner: Mutex<(File, u64)>,
    mutant: Mutant,
}

impl Record {
    pub fn open(state: &Path, epoch: String, mutant: Mutant) -> Result<Self> {
        let path = state.join("record/reference.jsonl");
        let error = |source| Error::File {
            action: "open",
            path: path.clone(),
            source,
        };
        std::fs::create_dir_all(state.join("record")).map_err(error)?;
        let file = File::options()
            .create(true)
            .append(true)
            .mode(if mutant.is("opens-the-record") {
                0o644
            } else {
                0o600
            })
            .open(&path)
            .map_err(error)?;
        Ok(Self {
            epoch,
            begin: Instant::now(),
            inner: Mutex::new((file, 0)),
            mutant,
        })
    }

    /// Returns when the line is on disk.
    pub fn write(&self, event: &str, fields: Value) -> Result<()> {
        // The caller must wait for the disk, the other tasks must not.
        tokio::task::block_in_place(|| self.append(event, fields))
    }

    fn append(&self, event: &str, fields: Value) -> Result<()> {
        if self.mutant.forgets(event) {
            return Ok(());
        }
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        inner.1 += 1;
        if self.mutant.is("skips-a-number") && event == "resolved" {
            inner.1 += 1;
        }
        let mono = u64::try_from(self.begin.elapsed().as_millis()).unwrap_or(u64::MAX);
        let mut line = json!({
            "seq": inner.1, "at_ms": unix_ms(), "mono_ms": mono,
            "epoch": self.epoch, "event": event,
        });
        if let (Some(line), Value::Object(fields)) = (line.as_object_mut(), fields) {
            line.extend(fields);
        }
        let times = if self.mutant.is("writes-twice") && event == "applied" {
            2
        } else {
            1
        };
        let text = format!("{line}\n").repeat(times);
        inner
            .0
            .write_all(text.as_bytes())
            .and_then(|()| inner.0.sync_data())
            .map_err(|source| Error::Io {
                action: "write the record",
                source,
            })
    }
}
