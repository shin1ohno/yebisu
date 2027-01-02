//! Code for interpreters. A few words of it are understood; code that is not in
//! the command itself is not seen at all.

use super::{
    Risk,
    command::{Call, Piped, is_version_of},
    shell::Word,
    start::is_input,
    tables::{CODE_MARKS, INTERPRETERS, Interpreter},
};

/// What an interpreter is told to run.
enum Source<'a> {
    /// Code on the command line.
    Inline {
        /// Only the shell knows all of it.
        expands: bool,
    },
    File(&'a Word),
    Input,
    /// A module that is installed here.
    Module,
}

/// Where the code is that an option holds.
enum Holder {
    ThisWord,
    NextWord,
}

/// What one option says, and whether the next word belongs to it.
enum Meaning {
    Code(Holder),
    Module,
    Other { next: bool },
}

impl Interpreter {
    fn option(&self, option: &str) -> Meaning {
        if let Some(name) = option.strip_prefix("--") {
            let (name, attached) = name
                .split_once('=')
                .map_or((name, false), |(name, _)| (name, true));
            return if !self.long_code.contains(&name) {
                Meaning::Other {
                    next: !attached && self.long_takes.contains(&name),
                }
            } else if attached {
                Meaning::Code(Holder::ThisWord)
            } else {
                Meaning::Code(Holder::NextWord)
            };
        }
        let letters = option.trim_start_matches('-');
        for (at, letter) in letters.char_indices() {
            let rest = &letters[at + letter.len_utf8()..];
            if self.code.contains(letter) {
                // `node -pe CODE`: the letters after it may mean the same.
                let rest = rest.trim_start_matches(|letter| self.code.contains(letter));
                return Meaning::Code(if rest.is_empty() {
                    Holder::NextWord
                } else {
                    Holder::ThisWord
                });
            }
            if self.module.contains(letter) {
                return Meaning::Module;
            }
            if self.takes.contains(letter) {
                return Meaning::Other {
                    next: rest.is_empty(),
                };
            }
            if self.attached.contains(letter) {
                break;
            }
        }
        Meaning::Other { next: false }
    }

    fn source<'a>(&self, args: &'a [Word]) -> Source<'a> {
        let mut inline = None;
        let mut at = 0;
        while let Some(word) = args.get(at) {
            at += 1;
            let option = word.text.as_str();
            if option == "eval" && self.verbs.contains(&option) {
                let mut code = args[at..].iter();
                return Source::Inline {
                    expands: code.any(|word| word.expands),
                };
            }
            if self.verbs.contains(&option) {
                continue;
            }
            if option == "-" || !option.starts_with('-') {
                return match inline {
                    Some(expands) => Source::Inline { expands },
                    None if is_input(word) => Source::Input,
                    None => Source::File(word),
                };
            }
            match self.option(option) {
                Meaning::Module if inline.is_none() => return Source::Module,
                Meaning::Module => {}
                Meaning::Other { next } => at += usize::from(next),
                Meaning::Code(holder) => {
                    let holder = match holder {
                        Holder::ThisWord => Some(word),
                        Holder::NextWord => {
                            at += 1;
                            args.get(at - 1)
                        }
                    };
                    let expands = holder.is_some_and(|word| word.expands);
                    inline = Some(expands || inline == Some(true));
                }
            }
        }
        inline.map_or(Source::Input, |expands| Source::Inline { expands })
    }
}

impl<'a> Call<'a> {
    pub fn interpreter(self, name: &str, args: &'a [Word]) -> Option<Risk> {
        let known = INTERPRETERS
            .iter()
            .find(|known| is_version_of(name, known.name))?;
        match known.source(args) {
            Source::Inline { expands: true } => Some(Risk::Unseen),
            Source::Inline { expands: false } => self.code_marks(args),
            Source::Module => self.code_marks(&[]),
            Source::File(file) => self.file(file).or_else(|| self.code_marks(&[])),
            Source::Input => {
                let unseen = self.piped() == Piped::Fetched
                    || self.input().iter().any(|input| input.expands);
                unseen
                    .then_some(Risk::Unseen)
                    .or_else(|| self.read_file())
                    .or_else(|| self.code_marks(&[]))
            }
        }
    }

    /// Words of code in `args` and on the standard input that delete files or
    /// start programs.
    fn code_marks(self, args: &[Word]) -> Option<Risk> {
        let size = self.input().iter().map(|input| input.text.len()).sum();
        if !self.scene.spend(size) {
            return Some(Risk::Unreadable);
        }
        args.iter().chain(self.input()).find_map(|code| {
            let code = code.text.to_lowercase();
            let mark = CODE_MARKS.iter().find(|(mark, _)| code.contains(mark));
            mark.map(|(_, risk)| *risk)
        })
    }
}
