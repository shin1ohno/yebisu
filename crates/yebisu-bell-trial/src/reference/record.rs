use std::fs::File;
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use serde_json::{Value, json};
use yebisu_bell_trial::book::unix_ms;
use yebisu_bell_trial::transcript::iso;
use yebisu_bell_trial::{Error, Result};

use crate::config::private_directory;
use crate::mutant::Mutant;

/// The append-only host record of one epoch.
pub struct Record {
    epoch: String,
    begin: Instant,
    /// The file and the number of the last line, over all starts.
    inner: Mutex<(File, u64)>,
    mutant: Mutant,
}

impl Record {
    pub fn open(state: &Path, epoch: String, last: u64, mutant: Mutant) -> Result<Self> {
        let month = iso(unix_ms()).chars().take(7).collect::<String>();
        let path = state.join(format!("record/{month}.jsonl"));
        let error = |source| Error::File {
            action: "open",
            path: path.clone(),
            source,
        };
        private_directory(&state.join("record")).map_err(error)?;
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
            inner: Mutex::new((file, last)),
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
        let is_shifted = self.mutant.is("shifts-the-times") && event == "push_sent";
        let at_ms = unix_ms() - if is_shifted { 60_000 } else { 0 };
        let mut line = json!({
            "seq": inner.1, "at_ms": at_ms, "mono_ms": mono,
            "epoch": self.epoch, "event": event,
        });
        if let (Some(line), Value::Object(fields)) = (line.as_object_mut(), fields) {
            line.extend(fields);
        }
        let times = if self.mutant.is("writes-twice") && event == "committed" {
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
