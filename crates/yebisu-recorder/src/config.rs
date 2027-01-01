//! Settings of the recorder: `config.toml` in its folder. It is written once with
//! safe defaults and belongs to the owner from then on; a running recorder read
//! it when it started.
//!
//! A file that does not read stops the recorder: to go on without a rule that
//! excludes something would record what the owner does not want recorded.

use crate::{
    Error, Result,
    store::{
        disk,
        root::{self, Root},
    },
};
use serde::Deserialize;
use std::path::Path;
use yebisu_recall::model::Record;

const MAX_FILE: u64 = 1 << 20;

/// What a new installation starts with.
pub const DEFAULT: &str = r#"# Settings of yebisu-recorder. After a change, start it again:
#   systemctl --user restart yebisu-recorder                            (Linux)
#   launchctl kickstart -k gui/$(id -u)/com.shin1ohno.yebisu-recorder   (macOS)

# How long the text of every terminal can be searched, and how long every
# moment can be replayed, in days.
text_days = 400
replay_days = 30

# Beyond this the oldest replay is removed first, then the oldest text.
max_gb = 50

# Whether the session records of Claude Code and Codex on this host become part
# of the search, the past ones and the new ones: masked, and only read.
import = false

# Terminals of which nothing is recorded. `*` stands for any characters.
[exclude]
# A directory and everything in it: "~/private"
directories = []
# Names given with `hc run --name`: "secret-*"
names = []
# Labels, by key or by key and value: "private", "client=acme"
labels = []
# Whole herdr-core sessions
sessions = []
"#;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub text_days: u32,
    pub replay_days: u32,
    pub max_gb: f64,
    pub import: bool,
    pub exclude: Exclude,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            text_days: 400,
            replay_days: 30,
            max_gb: 50.0,
            import: false,
            exclude: Exclude::default(),
        }
    }
}

impl Config {
    pub fn load(root: &Root) -> Result<Self> {
        let bytes =
            disk::read(&root.file("config.toml"), MAX_FILE).map_err(Error::io("config.toml"))?;
        let text = String::from_utf8(bytes.unwrap_or_default())
            .map_err(|_| Error::refused("config.toml is not UTF-8 text"))?;
        let mut config = Self::parse(&text)?;
        config.exclude.follow_links();
        Ok(config)
    }

    pub fn parse(text: &str) -> Result<Self> {
        let config: Self = toml::from_str(text).map_err(|error| {
            // Its message names the line and the setting.
            Error::refused(format!("config.toml: {}", error.message()))
        })?;
        if !(0.1..=1e6).contains(&config.max_gb) {
            return Err(Error::refused("config.toml: max_gb is not a sensible size"));
        }
        if config.text_days == 0 || config.replay_days == 0 {
            return Err(Error::refused(
                "config.toml: text_days and replay_days are at least 1; use [exclude] or `pause` to \
                 record less",
            ));
        }
        let rules = &config.exclude;
        let lists = [
            &rules.directories,
            &rules.names,
            &rules.labels,
            &rules.sessions,
        ];
        if lists
            .into_iter()
            .flatten()
            .any(|rule| rule.trim().is_empty())
        {
            return Err(Error::refused("config.toml: an empty rule in [exclude]"));
        }
        Ok(config)
    }

    pub fn max_bytes(&self) -> u64 {
        // Checked to be a sensible number above.
        (self.max_gb * 1e9) as u64
    }
}

/// Terminals that are not recorded at all.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Exclude {
    pub directories: Vec<String>,
    pub names: Vec<String>,
    pub labels: Vec<String>,
    pub sessions: Vec<String>,
}

impl Exclude {
    /// A core often has the real path of a directory where its owner writes one with a
    /// link in it, such as `/tmp` on a Mac. Then the rule is for both. Looked up once
    /// at the start: a disk that does not answer must not hold up the recording.
    fn follow_links(&mut self) {
        let real = |rule: &String| {
            let rule = at_home(rule);
            let path = Path::new(&rule);
            let is_plain = |above: &&Path| !above.to_string_lossy().contains('*');
            let (above, real) = path
                .ancestors()
                .filter(is_plain)
                .find_map(|above| Some((above, above.canonicalize().ok()?)))?;
            let real = real.join(path.strip_prefix(above).ok()?);
            (real != path).then(|| real.display().to_string())
        };
        let more: Vec<_> = self.directories.iter().filter_map(real).collect();
        self.directories.extend(more);
    }

    /// Whether a rule covers this terminal. `program` is the directory of the
    /// program in its foreground, empty when nobody knows it.
    pub fn applies(&self, record: &Record, program: &str) -> bool {
        let named = |rules: &[String], name: &str| rules.iter().any(|rule| fits(rule, name));
        named(&self.sessions, &record.session)
            || record
                .name
                .as_ref()
                .is_some_and(|name| named(&self.names, name))
            || [record.cwd.as_str(), program]
                .iter()
                .any(|cwd| self.directories.iter().any(|rule| holds(rule, cwd)))
            || record.labels.iter().any(|(key, value)| {
                self.labels.iter().any(|rule| match rule.split_once('=') {
                    Some((of, wanted)) => fits(of, key) && fits(wanted, value),
                    None => fits(rule, key),
                })
            })
    }
}

/// Whether `path` is the directory of a rule, or in it.
fn holds(rule: &str, path: &str) -> bool {
    let is_rooted = path.starts_with('/');
    let rule = at_home(rule);
    // The same directory can be written in many ways. What a link leads to is not
    // looked up here: a record can be of a directory that is gone.
    let (rule, path) = (&*clean(&rule), &*clean(path));
    let ends = path
        .match_indices('/')
        .map(|(at, _)| at)
        .skip(1)
        .chain([path.len()]);
    !path.is_empty() && ends.into_iter().any(|end| fits(rule, &path[..end]))
        // The rule for everything.
        || (rule.is_empty() && is_rooted)
}

/// A rule with the owner's home in place of its `~`.
fn at_home(rule: &str) -> String {
    match rule.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            format!("{}{rest}", root::home().display())
        }
        _ => rule.to_owned(),
    }
}

/// A path without `.`, `..`, empty parts and a slash at its end.
fn clean(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    let is_rooted = path.starts_with('/');
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => drop(parts.pop()),
            // Above the root there is nothing.
            ".." if is_rooted => {}
            part => parts.push(part),
        }
    }
    let root = if is_rooted && !parts.is_empty() {
        "/"
    } else {
        ""
    };
    format!("{root}{}", parts.join("/"))
}

/// Whether `text` is `rule`, where `*` stands for any characters.
fn fits(rule: &str, text: &str) -> bool {
    let mut parts = rule.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let mut parts = parts.peekable();
    if parts.peek().is_none() {
        return rest.is_empty();
    }
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            return rest.ends_with(part);
        }
        // The first place leaves the most for the parts after it.
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    true
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
