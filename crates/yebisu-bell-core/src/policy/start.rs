//! Programs that start other programs or run code: what they start is judged
//! like a command of its own, and what cannot be seen here counts as risky.

use super::{
    Risk,
    args::{Args, Takes},
    command::{Call, Piped, joined},
    shell::Word,
    wrappers::{SSH, WRAPPERS, Wrapper},
};

/// The wrapper called `name`.
pub(super) fn wrapper(name: &str) -> Option<&'static Wrapper> {
    WRAPPERS
        .iter()
        .find(|wrapper| wrapper.names.contains(&name))
}

/// The wrapper made of `name` and one of `args`, and where that word is.
pub(super) fn wrapper_within(name: &str, args: &[Word]) -> Option<(&'static Wrapper, usize)> {
    WRAPPERS.iter().find_map(|wrapper| {
        wrapper.names.iter().find_map(|known| {
            let word = known.strip_prefix(name)?.strip_prefix(' ')?;
            let at = args.iter().position(|given| given.text == word)?;
            Some((wrapper, at))
        })
    })
}

/// A name of the standard input.
pub(super) fn is_input(word: &Word) -> bool {
    matches!(
        &*word.text,
        "-" | "/dev/stdin" | "/dev/fd/0" | "/proc/self/fd/0"
    )
}

impl<'a> Call<'a> {
    /// The program behind the options of `wrapper`. An option that is not
    /// known may or may not take the next word, so both readings are judged.
    pub fn wrapped(self, wrapper: &Wrapper, args: &'a [Word]) -> Option<Risk> {
        // Where a word may stand that is not the value of the one before it.
        let mut open = vec![false; args.len() + 3];
        open[0] = true;
        let mut started = false;
        for (at, word) in args.iter().enumerate() {
            if !open[at] {
                continue;
            }
            let option = word.text.as_str();
            if matches!(option, "-" | "--") || !option.starts_with('-') {
                let start = at + usize::from(option == "--");
                started = true;
                if let Some(risk) = self.started(wrapper, args.get(start..)?) {
                    return Some(risk);
                }
                // `env - PATH=x make`
                open[at + 1] |= option == "-";
                continue;
            }
            if let Some(text) = Args(args).value(at, wrapper.text_letters, wrapper.text_names) {
                // `env -S` adds the words that follow.
                let rest = args.get(at + 1..).unwrap_or_default();
                let more = rest.first().is_some_and(|next| next.text == text);
                let text = if more {
                    joined(rest)
                } else {
                    format!("{text} {}", joined(rest))
                };
                if let Some(risk) = self.text(&text) {
                    return Some(risk);
                }
            }
            let takes = wrapper.options.takes(option);
            open[at + 1] |= takes != Takes::Next;
            open[at + 2] |= takes != Takes::Nothing;
        }
        if !started && wrapper.reads_commands {
            return self.standard_input();
        }
        None
    }

    fn started(self, wrapper: &Wrapper, words: &'a [Word]) -> Option<Risk> {
        let mut words = words.get(wrapper.own..)?;
        if wrapper.own > 0 {
            if words.first().is_some_and(|word| word.text == "--") {
                words = &words[1..];
            }
            // `flock FILE -c TEXT`
            let text = Args(words).value(0, wrapper.text_letters, wrapper.text_names);
            if let Some(text) = text {
                return self.text(text);
            }
        }
        let call = self.with(words, self.origin.many || wrapper.many);
        if !wrapper.joins {
            return call.risk();
        }
        // `parallel PROGRAM ::: VALUES`; without a program the values are commands.
        let values = words
            .iter()
            .position(|word| wrapper.reads_commands && word.text.starts_with(":::"));
        match values {
            Some(0) => words.iter().find_map(|word| call.text(&word.text)),
            values => call.text(&joined(&words[..values.unwrap_or(words.len())])),
        }
    }

    pub fn shell(self, args: &'a [Word]) -> Option<Risk> {
        let (mut text, mut input) = (false, false);
        let mut at = 0;
        while let Some(option) = args.get(at).map(|word| word.text.as_str()) {
            if matches!(option, "-" | "--") {
                at += 1;
                break;
            }
            if !option.starts_with(['-', '+']) {
                break;
            }
            at += 1;
            if let Some(long) = option.strip_prefix("--") {
                if let Some(command) = long.strip_prefix("command=") {
                    return self.text(command);
                }
                text |= long == "command";
                at += usize::from(matches!(long, "rcfile" | "init-file"));
                continue;
            }
            text |= option.starts_with('-') && option.contains('c');
            input |= option.starts_with('-') && option.contains('s');
            // `-euo pipefail`: each of these letters takes a word.
            at += option.matches(['o', 'O']).count();
        }
        match args.get(at) {
            // More words may follow, as for a script file.
            Some(command) if text => self.text(&command.text),
            Some(file) if !input && !is_input(file) => self.file(file),
            _ => self.standard_input(),
        }
    }

    /// `. FILE` and `source FILE`.
    pub fn sourced(self, args: &'a [Word]) -> Option<Risk> {
        let file = args.iter().find(|word| word.text != "--")?;
        if is_input(file) {
            self.standard_input()
        } else {
            self.file(file)
        }
    }

    /// A file that is run. Its content is not opened here, but some files are
    /// known to hold what nobody has seen.
    pub fn file(self, file: &Word) -> Option<Risk> {
        let unseen = file.fed || file.text.contains("://") || self.scene.is_fetched(&file.text);
        unseen.then_some(Risk::Unseen)
    }

    /// A file behind `<`, when it is run.
    pub fn read_file(self) -> Option<Risk> {
        if !self.scene.spend(self.reads().len() * 64) {
            return Some(Risk::Unreadable);
        }
        self.reads().iter().find_map(|file| self.file(file))
    }

    /// Commands that a shell reads from its standard input.
    fn standard_input(self) -> Option<Risk> {
        if self.piped() == Piped::Fetched {
            return Some(Risk::Unseen);
        }
        let read = self.read_file();
        if read.is_some() {
            return read;
        }
        if self.input().is_empty() {
            return (self.piped() != Piped::Nothing).then_some(Risk::Unseen);
        }
        let mut input = self.input().iter();
        input.find_map(|input| self.text_of_input(&input.text))
    }

    /// `trap COMMAND SIGNAL`
    pub fn trapped(self, args: &'a [Word]) -> Option<Risk> {
        let start = usize::from(args.first().is_some_and(|word| word.text == "--"));
        let [command, _, ..] = args.get(start..)? else {
            return None;
        };
        let runs = !command.text.starts_with('-');
        runs.then(|| self.text(&command.text)).flatten()
    }

    pub fn found_files(self, args: &'a [Word]) -> Option<Risk> {
        let mut at = 0;
        while let Some(word) = args.get(at) {
            at += 1;
            match word.text.as_str() {
                "-delete" => return Some(Risk::Deletes),
                "-exec" | "-execdir" | "-ok" | "-okdir" => {}
                _ => continue,
            }
            let rest = args.get(at..)?;
            let ends = |at: usize, word: &Word| {
                word.text == ";" || (word.text == "+" && at > 0 && rest[at - 1].text == "{}")
            };
            let end = (0..rest.len())
                .find(|at| ends(*at, &rest[*at]))
                .unwrap_or(rest.len());
            if let Some(risk) = self.with(&rest[..end], true).risk() {
                return Some(risk);
            }
            at += end + 1;
        }
        None
    }

    /// `ssh [options] HOST [options] [--] [COMMAND]`
    pub fn remote(self, args: &'a [Word]) -> Option<Risk> {
        let mut host = false;
        let mut at = 0;
        while let Some(option) = args.get(at).map(|word| word.text.as_str()) {
            if option == "--" {
                at += 1;
                if host {
                    break;
                }
            } else if option.starts_with('-') {
                at += 1 + usize::from(SSH.takes(option) == Takes::Next);
            } else if host {
                break;
            } else {
                host = true;
                at += 1;
            }
        }
        let command = joined(args.get(at..).unwrap_or_default());
        if command.is_empty() {
            return self.standard_input();
        }
        self.text(&command)
    }

    /// `tmux new-session 'rm -rf x'`, `tmux new-session rm -rf x`: any word with
    /// a blank may be a command, and any word may start one.
    pub fn carried(self, args: &'a [Word]) -> Option<Risk> {
        args.iter().enumerate().find_map(|(at, word)| {
            if word.text.contains([' ', '\n', '\t', ';']) {
                return self.text(&word.text);
            }
            let starts = !(word.text.starts_with('-') || word.expands || word.pattern);
            let rest = args.get(at..).filter(|rest| starts && rest.len() > 1)?;
            self.with(rest, self.origin.many).risk()
        })
    }
}
