//! The settings of an SSH config, and what they say about one name.
use super::super::{
    MAX_JUMPS, name,
    target::{checked_user, host_name, parse_port},
};
use super::{
    MAX_ALIASES, MAX_CONFIG_BYTES,
    syntax::{self, Pattern, Steps},
};
use crate::Result;
use std::collections::BTreeSet;

/// `ssh` stops at the same depth.
const MAX_DEPTH: usize = 16;
/// Files read, and unread names reported, at most.
const MAX_FILES: usize = 32;

/// When the settings below a `Host` or `Match` line count.
#[derive(Debug)]
enum Test {
    Always,
    /// A `Match` this crate does not evaluate.
    Never,
    Host(Vec<Pattern>),
}

/// The lines after one `Host` or `Match`, or the start of a file.
#[derive(Debug)]
struct Block {
    /// The block whose `Include` brought this file in. Both must hold.
    parent: Option<usize>,
    test: Test,
}

/// One jump of `ProxyJump`, as written.
#[derive(Clone, Debug)]
pub(super) struct Hop {
    pub(super) user: Option<String>,
    /// An alias or a host name.
    pub(super) name: String,
    pub(super) port: Option<u16>,
}

/// How `ssh` gets to the host. The first line of either keyword wins, except
/// that a command still counts after `ProxyJump none`.
#[derive(Clone, Debug)]
pub(super) enum Proxy {
    /// `ProxyJump none`.
    NoJump,
    /// `ProxyCommand none`.
    NoCommand,
    Command,
    Unreadable,
    TooMany,
    Jumps(Vec<Hop>),
}

#[derive(Debug)]
enum Setting {
    HostName(String),
    /// `None` when the text needs values that only `ssh` has.
    User(Option<String>),
    Port(u16),
    Proxy(Proxy),
    /// `None` when yebisu cannot pin a key under it.
    KeyAlias(Option<String>),
}

/// The values one name gets: the first of each keyword.
#[derive(Debug, Default)]
pub(super) struct Entry<'a> {
    pub(super) host_name: Option<&'a str>,
    pub(super) user: Option<Option<&'a str>>,
    pub(super) port: Option<u16>,
    pub(super) proxy: Option<&'a Proxy>,
    pub(super) key_alias: Option<Option<&'a str>>,
}

/// Every file of one config, read into blocks and settings.
#[derive(Debug, Default)]
pub(super) struct Rules {
    blocks: Vec<Block>,
    settings: Vec<(usize, Setting)>,
    seen: BTreeSet<String>,
    files: usize,
    bytes: usize,
    /// Names of machines, in file order.
    pub(super) aliases: Vec<String>,
    pub(super) unread_includes: Vec<String>,
    pub(super) skipped_matches: usize,
    pub(super) skipped_lines: usize,
    pub(super) left_out: usize,
}

/// Gives the texts of the files an `Include` names, or `None` when they
/// cannot be read.
pub(super) type Load<'a> = &'a mut dyn FnMut(&str) -> Option<Vec<String>>;

impl Rules {
    /// Reads the main file. The caller has checked its size.
    pub(super) fn read(text: &str, load: Load<'_>, steps: &mut Steps) -> Result<Self> {
        let mut rules = Self {
            bytes: text.len(),
            ..Self::default()
        };
        let whole = rules.block(None, Test::Always);
        rules.file(text, whole, 0, load, steps)?;
        Ok(rules)
    }

    fn block(&mut self, parent: Option<usize>, test: Test) -> usize {
        self.blocks.push(Block { parent, test });
        self.blocks.len() - 1
    }

    /// Reads one file, whose lines start inside the block `outer`.
    fn file(
        &mut self,
        text: &str,
        outer: usize,
        depth: usize,
        load: Load<'_>,
        steps: &mut Steps,
    ) -> Result<()> {
        let mut current = outer;
        for line in text.strip_prefix('\u{feff}').unwrap_or(text).lines() {
            let Some((keyword, words)) = syntax::line(line) else {
                continue;
            };
            let words = words.unwrap_or_default();
            match keyword.as_str() {
                "host" => {
                    let patterns = words.iter().map(|word| Pattern::new(word)).collect();
                    current = self.block(Some(outer), Test::Host(patterns));
                    self.skipped_lines += usize::from(words.is_empty());
                    for word in &words {
                        self.alias(word, current, steps)?;
                    }
                }
                "match" => {
                    let all = matches!(&words[..], [only] if only.eq_ignore_ascii_case("all"));
                    self.skipped_matches += usize::from(!all);
                    let test = if all { Test::Always } else { Test::Never };
                    current = self.block(Some(outer), test);
                }
                "include" => {
                    self.skipped_lines += usize::from(words.is_empty());
                    for word in &words {
                        self.include(word, current, depth, load, steps)?;
                    }
                }
                "hostname" | "user" | "port" | "proxyjump" | "proxycommand" | "hostkeyalias" => {
                    match setting(&keyword, &words) {
                        Some(setting) => self.settings.push((current, setting)),
                        None => self.skipped_lines += 1,
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Keeps the name of a machine that its own block and files allow.
    fn alias(&mut self, word: &str, block: usize, steps: &mut Steps) -> Result<()> {
        let pattern = Pattern::new(word);
        let Some(alias) = pattern.name() else {
            return Ok(());
        };
        if self.seen.contains(alias) {
            return Ok(());
        }
        let mut next = Some(block);
        while let Some(block) = next {
            if !self.holds(block, alias, steps)? {
                return Ok(());
            }
            next = self.blocks[block].parent;
        }
        self.seen.insert(alias.to_owned());
        if self.aliases.len() < MAX_ALIASES {
            self.aliases.push(alias.to_owned());
        } else {
            self.left_out += 1;
        }
        Ok(())
    }

    /// Reads the files of one `Include` argument inside the block `current`.
    fn include(
        &mut self,
        argument: &str,
        current: usize,
        depth: usize,
        load: Load<'_>,
        steps: &mut Steps,
    ) -> Result<()> {
        let mut read = false;
        if depth < MAX_DEPTH
            && self.files < MAX_FILES
            && let Some(texts) = load(argument)
        {
            read = true;
            for text in texts {
                if self.files >= MAX_FILES || self.bytes + text.len() > MAX_CONFIG_BYTES {
                    read = false;
                    break;
                }
                self.files += 1;
                self.bytes += text.len();
                self.file(&text, current, depth + 1, load, steps)?;
            }
        }
        if !read && self.unread_includes.len() < MAX_FILES {
            let shown = name::display(argument, "?");
            if !self.unread_includes.contains(&shown) {
                self.unread_includes.push(shown);
            }
        }
        Ok(())
    }

    /// Whether the block's own test accepts `alias`.
    fn holds(&self, block: usize, alias: &str, steps: &mut Steps) -> Result<bool> {
        let patterns = match &self.blocks[block].test {
            Test::Always => return Ok(true),
            Test::Never => return Ok(false),
            Test::Host(patterns) => patterns,
        };
        let mut holds = false;
        for pattern in patterns {
            if pattern.matches(alias, steps)? {
                if pattern.negated {
                    return Ok(false);
                }
                holds = true;
            }
        }
        Ok(holds)
    }

    /// What the config says about `alias`.
    pub(super) fn entry(&self, alias: &str, steps: &mut Steps) -> Result<Entry<'_>> {
        // A parent always comes before its blocks.
        let mut active = Vec::with_capacity(self.blocks.len());
        for (at, block) in self.blocks.iter().enumerate() {
            let allowed = block.parent.is_none_or(|parent| active[parent]);
            active.push(allowed && self.holds(at, alias, steps)?);
        }
        let mut entry = Entry::default();
        for (_, setting) in self.settings.iter().filter(|(block, _)| active[*block]) {
            match setting {
                Setting::HostName(name) => {
                    entry.host_name.get_or_insert(name);
                }
                Setting::User(user) => {
                    entry.user.get_or_insert(user.as_deref());
                }
                Setting::Port(port) => {
                    entry.port.get_or_insert(*port);
                }
                Setting::Proxy(proxy) => {
                    let command = matches!(proxy, Proxy::Command | Proxy::NoCommand);
                    let open = match entry.proxy {
                        None => true,
                        Some(Proxy::NoJump) => command,
                        Some(_) => false,
                    };
                    if open {
                        entry.proxy = Some(proxy);
                    }
                }
                Setting::KeyAlias(name) => {
                    entry.key_alias.get_or_insert(name.as_deref());
                }
            }
        }
        Ok(entry)
    }
}

/// The value of one keyword, or `None` when the line cannot be read.
fn setting(keyword: &str, words: &[String]) -> Option<Setting> {
    let first = words.first().filter(|word| !word.is_empty())?;
    let none = first.eq_ignore_ascii_case("none");
    Some(match keyword {
        "hostname" => Setting::HostName(first.clone()),
        "user" => {
            let needs_ssh = first.contains('%') || first.contains("${");
            Setting::User((!needs_ssh).then(|| first.clone()))
        }
        "port" => Setting::Port(parse_port(first).ok()?),
        "hostkeyalias" => Setting::KeyAlias(host_name(first).ok()),
        "proxycommand" if none => Setting::Proxy(Proxy::NoCommand),
        "proxycommand" => Setting::Proxy(Proxy::Command),
        _ if none => Setting::Proxy(Proxy::NoJump),
        _ => Setting::Proxy(jumps(first)),
    })
}

/// The jumps of a `ProxyJump` value, separated by commas.
fn jumps(value: &str) -> Proxy {
    let mut hops = Vec::new();
    for text in value.split(',') {
        if hops.len() == MAX_JUMPS {
            return Proxy::TooMany;
        }
        let Some(hop) = hop(text) else {
            return Proxy::Unreadable;
        };
        hops.push(hop);
    }
    Proxy::Jumps(hops)
}

/// `[user@]host[:port]`, or the same as an `ssh://` address.
fn hop(text: &str) -> Option<Hop> {
    let text = match text.strip_prefix("ssh://") {
        Some(rest) => rest.strip_suffix('/').unwrap_or(rest),
        None => text,
    };
    let (user, place) = match text.rsplit_once('@') {
        Some((user, place)) => (Some(checked_user(user).ok()?), place),
        None => (None, text),
    };
    let (name, port) = match place.strip_prefix('[') {
        Some(inner) => inner.split_once(']')?,
        None => place.split_at(place.find(':').unwrap_or(place.len())),
    };
    let port = match port.strip_prefix(':') {
        Some(digits) => Some(parse_port(digits).ok()?),
        None if port.is_empty() => None,
        None => return None,
    };
    (!name.is_empty() && !name.contains('%')).then(|| Hop {
        user,
        name: name.to_owned(),
        port,
    })
}
