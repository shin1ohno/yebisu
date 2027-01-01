//! Recordings made by record.py, as the entries a recorder would write, and
//! the questions to the other emulator.

use serde::Deserialize;
use std::{
    error::Error,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
use yebisu_recall::{
    Error as Fault,
    codec::Reader,
    model::{Entry, Event, Moment},
};

pub struct Capture {
    pub name: String,
    pub entries: Vec<Entry>,
    /// Bytes of output.
    pub raw: usize,
    pub output: Vec<u8>,
    /// Screens that a real herdr-core told while it was recorded.
    pub told: Vec<Screen>,
}

impl Capture {
    pub fn read(path: &Path) -> Result<Self, Box<dyn Error>> {
        let file = std::fs::read(path)?;
        let mut reader = Reader::new(&file);
        if reader.take(6, "magic")? != b"YCAP1\n" {
            return Err(Fault::Invalid("recording").into());
        }
        let mut capture = Self {
            name: path
                .file_stem()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            entries: Vec::new(),
            raw: 0,
            output: Vec::new(),
            told: Vec::new(),
        };
        let mut cols = 80;
        for seq in 0.. {
            if reader.is_empty() {
                break;
            }
            let at = u32::from_le_bytes(reader.array("moment")?);
            let kind = reader.byte("kind")?;
            let length = u32::from_le_bytes(reader.array("length")?);
            let bytes = reader.take(length as usize, "payload")?;
            let event = match kind {
                b'r' => {
                    cols = u16::from_le_bytes([bytes[0], bytes[1]]);
                    Event::Size {
                        cols,
                        rows: u16::from_le_bytes([bytes[2], bytes[3]]),
                    }
                }
                b't' => {
                    let told: Told = serde_json::from_slice(bytes)?;
                    capture.told.push(Screen {
                        moment: Some(u64::from(at)),
                        record: None,
                        cols: usize::from(cols),
                        // Not told; it only matters if lines divide the screen.
                        alt: true,
                        rows: told
                            .text
                            .lines()
                            .map(|row| Row::Text(row.to_owned()))
                            .collect(),
                    });
                    Event::Paused
                }
                b'o' => {
                    capture.raw += bytes.len();
                    capture.output.extend_from_slice(bytes);
                    Event::Output(bytes.to_vec())
                }
                _ => Event::Paused,
            };
            capture.entries.push(Entry {
                at: Moment(u64::from(at)),
                seq,
                event,
            });
        }
        Ok(capture)
    }

    pub fn end(&self) -> u64 {
        self.entries.last().map_or(0, |entry| entry.at.0)
    }
}

/// The answer of herdr-core's `terminal.read`.
#[derive(Deserialize)]
struct Told {
    text: String,
}

/// One answer of oracle.mjs.
#[derive(Deserialize, Clone)]
pub struct Screen {
    pub moment: Option<u64>,
    pub record: Option<u64>,
    #[serde(default)]
    pub cols: usize,
    /// A full-screen program shows it.
    #[serde(default)]
    pub alt: bool,
    pub rows: Vec<Row>,
}

#[derive(Deserialize, Clone)]
#[serde(untagged)]
pub enum Row {
    Shown(String, bool),
    Text(String),
}

impl Row {
    pub fn text(&self) -> &str {
        match self {
            Self::Shown(text, _) | Self::Text(text) => text,
        }
    }

    pub fn continues(&self) -> bool {
        matches!(self, Self::Shown(_, true))
    }
}

pub struct Oracle {
    pub script: String,
    pub modules: String,
}

impl Oracle {
    pub fn ask(
        &self,
        capture: &Path,
        moments: &[u64],
        records: &[u64],
        rows: u64,
    ) -> Result<Vec<Screen>, Box<dyn Error>> {
        let mut child = Command::new("node")
            .arg(&self.script)
            .arg(&self.modules)
            .arg(capture)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let question = serde_json::json!({"moments": moments, "records": records, "rows": rows});
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(question.to_string().as_bytes())?;
        }
        let answer = child.wait_with_output()?;
        if !answer.status.success() {
            return Err("oracle.mjs failed".into());
        }
        std::str::from_utf8(&answer.stdout)?
            .lines()
            .filter(|line| line.starts_with('{'))
            .map(|line| serde_json::from_str(line).map_err(Into::into))
            .collect()
    }
}
