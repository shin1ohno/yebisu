//! Just enough JSON to walk a record without building it: a line may be 16 MB,
//! and most of it is one string.
//!
//! [`Raw`] is a value still in its source text. Nothing here stores a list whose
//! length the input decides.

use serde::{
    Deserializer,
    de::{MapAccess, SeqAccess, Visitor},
};
use serde_json::value::RawValue;
use std::{borrow::Cow, fmt};

pub(super) type Raw = RawValue;

/// Bytes of a name, an id, a path or a date. A longer one is not one of those.
const MAX_SMALL: usize = 64 << 10;

/// Calls `take` for every entry of an object. False when `raw` is not one.
pub(super) fn each_entry<'a>(raw: &'a Raw, take: impl FnMut(&str, &'a Raw)) -> bool {
    struct Entries<F>(F);
    impl<'de, F: FnMut(&str, &'de Raw)> Visitor<'de> for Entries<F> {
        type Value = ();
        fn expecting(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
            to.write_str("an object")
        }
        fn visit_map<A: MapAccess<'de>>(mut self, mut map: A) -> Result<(), A::Error> {
            // A name may hold half a character, which no string can.
            while let Some(name) = map.next_key::<&Raw>()? {
                let value = map.next_value()?;
                let name = inside(name).unwrap_or_default();
                if name.contains('\\') {
                    (self.0)(&unescaped(name), value);
                } else {
                    (self.0)(name, value);
                }
            }
            Ok(())
        }
    }
    serde_json::Deserializer::from_str(raw.get())
        .deserialize_map(Entries(take))
        .is_ok()
}

/// Calls `take` for every item of an array. False when `raw` is not one.
pub(super) fn each_item<'a>(raw: &'a Raw, take: impl FnMut(&'a Raw)) -> bool {
    struct Items<F>(F);
    impl<'de, F: FnMut(&'de Raw)> Visitor<'de> for Items<F> {
        type Value = ();
        fn expecting(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
            to.write_str("an array")
        }
        fn visit_seq<A: SeqAccess<'de>>(mut self, mut items: A) -> Result<(), A::Error> {
            while let Some(item) = items.next_element()? {
                (self.0)(item);
            }
            Ok(())
        }
    }
    serde_json::Deserializer::from_str(raw.get())
        .deserialize_seq(Items(take))
        .is_ok()
}

/// The value of one name in an object.
pub(super) fn field<'a>(raw: &'a Raw, name: &str) -> Option<&'a Raw> {
    let mut found = None;
    each_entry(raw, |key, value| {
        if key == name {
            found = Some(value);
        }
    });
    found
}

pub(super) fn is_true(raw: Option<&Raw>) -> bool {
    raw.is_some_and(|raw| raw.get() == "true")
}

pub(super) fn number(raw: Option<&Raw>) -> Option<i64> {
    raw?.get().parse().ok()
}

/// The inside of a string, still escaped.
pub(super) fn inside(raw: &Raw) -> Option<&str> {
    raw.get().strip_prefix('"')?.strip_suffix('"')
}

/// A short string: a name, an id, a path, a date.
pub(super) fn small(raw: Option<&Raw>) -> Option<Cow<'_, str>> {
    let inside = inside(raw?)?;
    if inside.len() > MAX_SMALL {
        None
    } else if inside.contains('\\') {
        Some(Cow::Owned(unescaped(inside)))
    } else {
        Some(Cow::Borrowed(inside))
    }
}

/// A whole string, however long the line lets it be.
pub(super) fn unescaped(inside: &str) -> String {
    let mut out = String::new();
    Text::escaped(inside).fill(&mut out, usize::MAX);
    out
}

/// Text to be read in pieces: plain, or the inside of a JSON string.
#[derive(Debug, Clone)]
pub(super) struct Text<'a> {
    rest: &'a str,
    escaped: bool,
}

impl<'a> Text<'a> {
    pub(super) fn plain(rest: &'a str) -> Self {
        Self {
            rest,
            escaped: false,
        }
    }

    pub(super) fn escaped(rest: &'a str) -> Self {
        Self {
            rest,
            escaped: true,
        }
    }

    /// Bytes of the whole text, read.
    pub(super) fn length(mut self) -> u64 {
        let mut piece = String::new();
        let mut length = 0;
        while !self.rest.is_empty() {
            piece.clear();
            self.fill(&mut piece, 4096);
            length += piece.len() as u64;
        }
        length
    }

    /// Appends text until `out` holds `goal` bytes, give or take one
    /// character. True while more is left.
    pub(super) fn fill(&mut self, out: &mut String, goal: usize) -> bool {
        while out.len() < goal && !self.rest.is_empty() {
            let window = self.rest.floor_char_boundary(goal - out.len()).max(1);
            let window = self.rest.ceil_char_boundary(window);
            let run = if self.escaped {
                self.rest[..window].find('\\').unwrap_or(window)
            } else {
                window
            };
            out.push_str(&self.rest[..run]);
            self.rest = &self.rest[run..];
            if run < window {
                out.push(self.escape());
            }
        }
        !self.rest.is_empty()
    }

    /// Reads one escape. Programs cut strings between the halves of a pair and
    /// write the half that is left; it reads as U+FFFD, not as a damaged line.
    fn escape(&mut self) -> char {
        let mut chars = self.rest.chars();
        chars.next();
        let kind = chars.next();
        self.rest = chars.as_str();
        match kind {
            Some('n') => '\n',
            Some('t') => '\t',
            Some('r') => '\r',
            Some('b') => '\u{8}',
            Some('f') => '\u{c}',
            Some('u') => self.code_point(),
            Some(same) => same,
            None => char::REPLACEMENT_CHARACTER,
        }
    }

    fn code_point(&mut self) -> char {
        let Some(first) = self.unit() else {
            return char::REPLACEMENT_CHARACTER;
        };
        if !(0xd800..0xdc00).contains(&first) {
            return char::from_u32(first).unwrap_or(char::REPLACEMENT_CHARACTER);
        }
        let after = self.rest;
        if let Some(rest) = after.strip_prefix("\\u") {
            self.rest = rest;
            if let Some(second @ 0xdc00..0xe000) = self.unit() {
                let joined = 0x1_0000 + ((first - 0xd800) << 10) + (second - 0xdc00);
                return char::from_u32(joined).unwrap_or(char::REPLACEMENT_CHARACTER);
            }
        }
        self.rest = after;
        char::REPLACEMENT_CHARACTER
    }

    fn unit(&mut self) -> Option<u32> {
        let (digits, rest) = self.rest.split_at_checked(4)?;
        let unit = u32::from_str_radix(digits, 16).ok()?;
        self.rest = rest;
        Some(unit)
    }
}

#[cfg(test)]
#[path = "json_tests.rs"]
mod tests;
