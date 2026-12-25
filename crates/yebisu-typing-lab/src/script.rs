//! What to record: a program and what a person does in it. The format is in
//! README.md.

use crate::{
    Error, Result, keys,
    net::Random,
    typist::{Sentence, Typist},
};
use serde::Deserialize;
use sheprd_backend::ClientPaneInputEvent;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

fn screen() -> (u16, u16) {
    (100, 30)
}

fn quarter_minute() -> u64 {
    15_000
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Script {
    pub name: String,
    /// Names `<programs>/<program>/run.sh` when `argv` is empty.
    pub program: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub variant: String,
    #[serde(default)]
    pub argv: Vec<String>,
    /// `{RUN_DIR}` in a value is the run's own empty directory.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default = "columns")]
    pub cols: u16,
    #[serde(default = "lines")]
    pub rows: u16,
    #[serde(default)]
    pub lang: String,
    /// The screen must match this before the first step.
    pub ready: String,
    #[serde(default = "quarter_minute")]
    pub timeout_ms: u64,
    /// Whose times to use where a step names nobody.
    #[serde(default)]
    pub typist: Option<String>,
    /// Settings for mock_llm.py, which every `run.sh` gets.
    #[serde(default)]
    pub mock: BTreeMap<String, String>,
    pub steps: Vec<Step>,
}

fn columns() -> u16 {
    screen().0
}

fn lines() -> u16 {
    screen().1
}

/// One step: exactly one of the first group of fields, then its settings.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// Text to type one character at a time; with `sentence`, what the
    /// typist typed instead.
    #[serde(default, rename = "type")]
    pub text: Option<String>,
    #[serde(default)]
    pub keys: Option<Vec<String>>,
    /// Text that an input method commits, a piece at a time.
    #[serde(default)]
    pub commit: Option<Vec<String>>,
    #[serde(default)]
    pub paste: Option<String>,
    #[serde(default)]
    pub wait_screen: Option<String>,
    #[serde(default)]
    pub wait_quiet_ms: Option<u64>,
    #[serde(default)]
    pub pause_ms: Option<u64>,
    /// The viewer's new columns and rows.
    #[serde(default)]
    pub resize: Option<(u16, u16)>,
    /// Text the host types with `hc send`, beside the user.
    #[serde(default)]
    pub host_send: Option<String>,

    #[serde(default)]
    pub sentence: Option<usize>,
    #[serde(default)]
    pub typist: Option<String>,
    /// A fixed interval instead of a person's.
    #[serde(default)]
    pub every_ms: Option<u64>,
    #[serde(default)]
    pub input: Option<bool>,
    #[serde(default)]
    pub secret: bool,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

/// What the recorder does for a step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Keys, each with the time since the key before it.
    Press(Vec<(u64, ClientPaneInputEvent)>),
    WaitScreen(String),
    WaitQuiet(u64),
    Pause(u64),
    HostSend(String),
    Resize(u16, u16),
}

impl Script {
    pub fn read(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).map_err(Error::at(path))?;
        serde_json::from_str(&text)
            .map_err(|error| Error::Script(format!("{}: {error}", path.display())))
    }

    /// Every step's action, and the ID of the first typist used.
    pub fn plan(&self, typists: &Path) -> Result<(Vec<Action>, Option<String>)> {
        let mut people = People {
            directory: typists.to_owned(),
            read: BTreeMap::new(),
            first: None,
            rhythm: BTreeMap::new(),
            random: None,
        };
        let mut actions = Vec::new();
        for (index, step) in self.steps.iter().enumerate() {
            let action = step
                .action(self, index, &mut people)
                .map_err(|error| Error::Script(format!("step {index}: {error}")))?;
            actions.push(action);
        }
        Ok((actions, people.first))
    }
}

struct People {
    directory: PathBuf,
    read: BTreeMap<String, Typist>,
    first: Option<String>,
    /// Where in each person's intervals the next key is.
    rhythm: BTreeMap<String, usize>,
    /// For intervals that nobody typed.
    random: Option<Random>,
}

/// `lognormal:<median ms>:<sigma>` stands for a typist without a file.
const MADE_UP: &str = "lognormal:";

impl People {
    fn person(&mut self, name: &str) -> Result<&Typist> {
        if !self.read.contains_key(name) {
            let path = if name.contains('/') {
                PathBuf::from(name)
            } else {
                self.directory.join(format!("{name}_keystrokes.txt"))
            };
            let typist = Typist::read(&path)?;
            self.first
                .get_or_insert_with(|| format!("aalto:{}", typist.id));
            self.read.insert(name.to_owned(), typist);
        }
        self.read
            .get(name)
            .ok_or_else(|| Error::Script(format!("no typist {name}")))
    }

    /// The person's next `count` real intervals. Where in the file they begin
    /// depends only on `seed`.
    fn intervals(&mut self, name: &str, count: usize, seed: &str) -> Result<Vec<u64>> {
        if let Some(rhythm) = name.strip_prefix(MADE_UP) {
            return self.made_up(rhythm, count, seed);
        }
        let all = self.person(name)?.intervals();
        if all.is_empty() {
            return Err(Error::Script(format!("typist {name} pressed one key")));
        }
        let next = self.rhythm.entry(name.to_owned()).or_insert_with(|| {
            let start = Random::stream(0, seed).bits() % all.len() as u64;
            usize::try_from(start).unwrap_or(0)
        });
        let taken = all
            .iter()
            .cycle()
            .skip(*next)
            .take(count)
            .copied()
            .collect();
        *next = (*next + count) % all.len();
        Ok(taken)
    }

    /// Intervals that nobody typed, for recordings that are published: the
    /// logarithm of a person's intervals is close to a normal distribution.
    fn made_up(&mut self, rhythm: &str, count: usize, seed: &str) -> Result<Vec<u64>> {
        let numbers = rhythm
            .split_once(':')
            .and_then(|(median, spread)| Some((median.parse().ok()?, spread.parse().ok()?)))
            .filter(|(median, spread): &(f64, f64)| *median > 0.0 && (0.0..=2.0).contains(spread));
        let Some((median, spread)) = numbers else {
            return Err(Error::Script(format!(
                "{MADE_UP}{rhythm} is not {MADE_UP}<median ms>:<sigma>"
            )));
        };
        self.first.get_or_insert_with(|| {
            format!(
                "nobody: key intervals drawn from a log-normal distribution \
                 (median {median} ms, sigma {spread})"
            )
        });
        let random = self
            .random
            .get_or_insert_with(|| Random::stream(0, &format!("rhythm/{seed}")));
        Ok((0..count)
            .map(|_| {
                let ms = median * (spread * random.normal()).exp();
                (ms.clamp(25.0, 2_000.0) * 1000.0) as u64
            })
            .collect())
    }

    fn sentence(&mut self, name: &str, number: usize) -> Result<Sentence> {
        let person = self.person(name)?;
        person
            .sentences
            .get(number)
            .cloned()
            .ok_or_else(|| Error::Script(format!("typist {name} has no sentence {number}")))
    }
}

/// How many keys a converter needs for `text`: two for each kana or kanji
/// read, and two to convert and accept it.
fn converter_keys(text: &str) -> usize {
    text.chars().count() * 2 + 2
}

impl Step {
    fn action(&self, script: &Script, index: usize, people: &mut People) -> Result<Action> {
        let kinds = [
            self.text.is_some() || (self.sentence.is_some() && self.keys.is_none()),
            self.keys.is_some(),
            self.commit.is_some(),
            self.paste.is_some(),
            self.wait_screen.is_some(),
            self.wait_quiet_ms.is_some(),
            self.pause_ms.is_some(),
            self.host_send.is_some(),
            self.resize.is_some(),
        ];
        if kinds.into_iter().filter(|set| *set).count() != 1 {
            return Err(Error::Script(
                "needs exactly one of type, keys, commit, paste, wait_screen, \
                 wait_quiet_ms, pause_ms, host_send, resize"
                    .to_owned(),
            ));
        }
        if let Some(pattern) = &self.wait_screen {
            return Ok(Action::WaitScreen(pattern.clone()));
        }
        if let Some(ms) = self.wait_quiet_ms {
            return Ok(Action::WaitQuiet(ms));
        }
        if let Some(ms) = self.pause_ms {
            return Ok(Action::Pause(ms));
        }
        if let Some((cols, rows)) = self.resize {
            return Ok(Action::Resize(cols, rows));
        }
        if let Some(text) = &self.host_send {
            return Ok(Action::HostSend(text.clone()));
        }
        let name = self.typist.as_ref().or(script.typist.as_ref());
        let seed = format!("{}/{index}", script.name);
        let mut gaps = |counts: Vec<usize>| -> Result<Vec<u64>> {
            if let Some(ms) = self.every_ms {
                return Ok(vec![ms * 1000; counts.len()]);
            }
            let name = name.ok_or(Error::Script("needs a typist or every_ms".to_owned()))?;
            counts
                .into_iter()
                .map(|count| Ok(people.intervals(name, count, &seed)?.iter().sum()))
                .collect()
        };
        if let Some(number) = self.sentence {
            let first = gaps(vec![1])?;
            let name = name.ok_or(Error::Script("needs a typist".to_owned()))?;
            let mut presses = people.sentence(name, number)?.presses;
            if let (Some((gap, _)), Some(first)) = (presses.first_mut(), first.first()) {
                *gap = *first;
            }
            return Ok(Action::Press(presses));
        }
        let events: Vec<ClientPaneInputEvent> = if let Some(text) = &self.text {
            text.chars().map(keys::text).collect()
        } else if let Some(names) = &self.keys {
            names
                .iter()
                .map(|name| keys::parse(name))
                .collect::<Result<_>>()?
        } else if let Some(pieces) = &self.commit {
            pieces.iter().map(keys::text).collect()
        } else {
            self.paste
                .iter()
                .cloned()
                .map(ClientPaneInputEvent::Paste)
                .collect()
        };
        let counts = match &self.commit {
            Some(pieces) => pieces.iter().map(|text| converter_keys(text)).collect(),
            None => vec![1; events.len()],
        };
        Ok(Action::Press(
            gaps(counts)?.into_iter().zip(events).collect(),
        ))
    }

    /// Whether `event` in this step edits an input line.
    pub fn is_input(&self, event: &ClientPaneInputEvent) -> bool {
        self.input.unwrap_or_else(|| !keys::leaves_input(event))
    }
}

#[cfg(test)]
#[path = "script_tests.rs"]
mod tests;
