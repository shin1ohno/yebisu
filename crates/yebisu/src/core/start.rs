//! What a new terminal is started with, besides the host's own shell: the
//! name other agents call it by (herdr-app #1942), its program, and the
//! space of the shared layout it opens in (herdr-app #1513).
use super::tab_program::TabProgram;
use crate::host_env::Variables;
use sheprd_core_client::wire::Run;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Start {
    /// The terminal's name in the core; empty for none. The core refuses
    /// one that another terminal has.
    pub(crate) name: String,
    /// The program and its arguments; empty for the host's shell.
    pub(crate) argv: Vec<String>,
    /// A machine this core added; `None` for the core's own.
    pub(crate) on: Option<String>,
    /// The space of the shared layout it opens in, which stays in the
    /// background when another one is drawn; `None` opens it where the user
    /// is and shows it.
    pub(crate) space: Option<String>,
}

impl From<TabProgram> for Start {
    fn from(TabProgram { argv, on }: TabProgram) -> Self {
        Self {
            argv,
            on,
            ..Self::default()
        }
    }
}

impl Start {
    /// The core's request for it, in `folder`, with the host's variables. A
    /// machine this core added has folders, variables and a shell of its own.
    pub(super) fn run<'a>(&'a self, env: &'a Variables, folder: Option<&'a str>) -> Run<'a> {
        let name = self.name.trim();
        let here = self.on.is_none();
        Run {
            argv: if here && self.argv.is_empty() {
                env.shell()
            } else {
                &self.argv
            },
            on: self.on.as_deref(),
            cwd: folder.filter(|_| here),
            env: if here {
                env.pairs()
            } else {
                Default::default()
            },
            keep: true,
            name: (!name.is_empty()).then_some(name),
            ..Run::default()
        }
    }
}

/// The words of a command line as typed: split at spaces, with quotes and
/// backslashes as a shell reads them. Nothing else is special, since no
/// shell runs it. `None` while a quote is open.
pub(crate) fn words(line: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (None | Some('"'), '\\') => word.get_or_insert_default().push(chars.next()?),
            (Some(_), c) => word.get_or_insert_default().push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (None, c) if c.is_whitespace() => words.extend(word.take()),
            (None, c) => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    quote.is_none().then_some(words)
}

/// `argv` as a line that `words`, or a shell, reads back.
pub(crate) fn line(argv: &[String]) -> String {
    let word = |word: &String| {
        let plain = |c: char| c.is_alphanumeric() || "-_./:=@%+,".contains(c);
        if !word.is_empty() && word.chars().all(plain) {
            word.clone()
        } else {
            format!("'{}'", word.replace('\'', r"'\''"))
        }
    };
    argv.iter().map(word).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
#[path = "start_tests.rs"]
mod tests;
