//! The words after a program's name, and which of them belong to an option.

use super::shell::Word;

/// The options of one program, as far as they are known.
#[derive(Clone, Copy)]
pub(super) struct Options {
    /// Letters that take a value.
    pub takes: &'static str,
    /// Letters that take none.
    pub alone: &'static str,
    /// Long names that take a value, without dashes.
    pub long_takes: &'static [&'static str],
    pub long_alone: &'static [&'static str],
}

/// Whether the word after an option is its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Takes {
    Nothing,
    Next,
    /// The option is not known, so the next word may be anything.
    Unclear,
}

impl Options {
    /// Judges one word that starts with `-`.
    pub fn takes(&self, option: &str) -> Takes {
        if let Some(name) = option.strip_prefix("--") {
            return if name.contains('=') || self.long_alone.contains(&name) {
                Takes::Nothing
            } else if self.long_takes.contains(&name) {
                Takes::Next
            } else {
                Takes::Unclear
            };
        }
        let letters = option.trim_start_matches('-');
        let last = letters.chars().next_back();
        let mut known = true;
        for (at, letter) in letters.char_indices() {
            if self.takes.contains(letter) {
                let attached = at + letter.len_utf8() < letters.len();
                return match (attached, known) {
                    (true, _) => Takes::Nothing,
                    (false, true) => Takes::Next,
                    (false, false) => Takes::Unclear,
                };
            }
            // `nice -5`: digits are a value of their own.
            known &= self.alone.contains(letter) || letter.is_ascii_digit();
        }
        let ends_known = last.is_none_or(|last| self.alone.contains(last) || last.is_ascii_digit());
        if ends_known {
            Takes::Nothing
        } else {
            Takes::Unclear
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Args<'a>(pub &'a [Word]);

impl<'a> Args<'a> {
    fn options(self) -> impl Iterator<Item = &'a str> {
        self.0
            .iter()
            .map(|word| word.text.as_str())
            .take_while(|word| *word != "--")
            .filter(|word| word.len() > 1 && word.starts_with('-'))
    }

    /// Any of these letters, also in a group such as `-xvf`.
    pub fn short(self, letters: &str) -> bool {
        self.short_before(letters, "")
    }

    /// The same, when letters after one of `valued` are that letter's value.
    pub fn short_before(self, letters: &str, valued: &str) -> bool {
        self.options().any(|option| {
            !option.starts_with("--")
                && option[1..]
                    .split_inclusive(|letter| valued.contains(letter))
                    .next()
                    .is_some_and(|own| own.contains(|letter| letters.contains(letter)))
        })
    }

    /// A long option, also shortened as GNU programs and git allow.
    pub fn long(self, option: &str) -> bool {
        self.options().any(|given| {
            let name = given.split('=').next().unwrap_or_default();
            name.len() >= 4 && name.starts_with("--") && option.starts_with(name)
        })
    }

    /// The value, if the option at `at` is one of `letters` or of the long
    /// `names`: `-o x`, `-ox`, `-vo x`, `--output=x`, `--output x`, `--out x`.
    pub fn value(self, at: usize, letters: &str, names: &[&str]) -> Option<&'a str> {
        let option = self.0.get(at)?.text.as_str();
        let next = || self.0.get(at + 1).map(|word| word.text.as_str());
        if names.contains(&option) {
            return next();
        }
        if option.starts_with("--") {
            let (name, value) = option
                .split_once('=')
                .map_or((option, None), |(name, value)| (name, Some(value)));
            let known = name.len() >= 4 && names.iter().any(|known| known.starts_with(name));
            return known.then(|| value.or_else(next)).flatten();
        }
        let group = option.strip_prefix('-')?;
        let found = group.find(|letter| letters.contains(letter))?;
        let rest = group[found..].chars().next()?.len_utf8() + found;
        match &group[rest..] {
            "" => next(),
            attached => Some(attached),
        }
    }

    /// All values of one option.
    pub fn values(self, letters: &str, names: &[&str]) -> impl Iterator<Item = &'a str> {
        (0..self.0.len()).filter_map(move |at| self.value(at, letters, names))
    }

    /// Everything that is neither an option nor the value of one of `valued`.
    pub fn words(self, valued: &[&str]) -> Vec<&'a str> {
        let mut words = Vec::new();
        let mut all = self.0.iter().map(|word| word.text.as_str());
        while let Some(word) = all.next() {
            if valued.contains(&word) {
                all.next();
            } else if !word.starts_with('-') {
                words.push(word);
            }
        }
        words
    }

    /// One of these words, as it stands.
    pub fn has(self, words: &[&str]) -> bool {
        self.0
            .iter()
            .any(|word| words.contains(&word.text.as_str()))
    }

    /// One of these verbs alone or in front, as in `delete-bucket`.
    pub fn verb(self, verbs: &[&str]) -> bool {
        self.0.iter().any(|word| {
            let first = word.text.split(['-', ':', '_']).next().unwrap_or_default();
            verbs.contains(&first) || verbs.contains(&word.text.as_str())
        })
    }
}
