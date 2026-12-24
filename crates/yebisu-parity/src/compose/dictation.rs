//! Speech as text: joining words, adding results, choosing the language.
use super::{MAX_TEXT_BYTES, clean};
use crate::{Error, Result};

/// The most preferred languages that `choose_locale` reads.
const MAX_PREFERRED: usize = 16;
/// The most languages of a recognizer that `choose_locale` reads.
const MAX_SUPPORTED: usize = 1024;
/// The longest language tag that `choose_locale` reads, in bytes.
const MAX_TAG_BYTES: usize = 64;

/// Names one dictation, so late results of an old one change nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DictationId {
    pub(super) sheet: u64,
    pub(super) take: u64,
}

/// What the microphone does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dictating {
    /// The microphone is off.
    #[default]
    Off,
    /// The microphone is on, or asks for permission.
    Listening(DictationId),
    /// The microphone is off and the last words are on their way.
    Finishing(DictationId),
}

impl Dictating {
    /// The dictation whose results count.
    pub fn session(self) -> Option<DictationId> {
        match self {
            Self::Off => None,
            Self::Listening(id) | Self::Finishing(id) => Some(id),
        }
    }
}

/// Why dictation stopped; the words heard before stay.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DictateFailure {
    /// The person did not allow the microphone or speech recognition.
    #[error("Dictation needs the microphone and speech recognition. Allow them in Settings.")]
    Denied,
    /// This device or browser has no recognizer.
    #[error("Dictation is not available here.")]
    Unavailable,
    /// The recognizer does not know the language.
    #[error("Dictation is not available in this language.")]
    Language,
    /// A call, another app or a changed microphone stopped it.
    #[error("Dictation was interrupted.")]
    Interrupted,
    /// The recognizer reported an error.
    #[error("Dictation failed.")]
    Failed,
}

/// The words of one dictation.
///
/// Apple's recognizer has two habits. On the device it can start again from
/// nothing after a pause, without a word about it; and after it said that an
/// utterance is over, its next text can still have that utterance in it. Both
/// would lose or repeat words, so `partial` looks for them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Transcript {
    settled: String,
    /// Where the utterance that ended last starts in `settled`, and its text.
    ended: Option<(usize, String)>,
    live: String,
}

impl Transcript {
    /// Takes the recognizer's text of the segment it listens to.
    ///
    /// `segment_end` says that the next result starts from nothing, so this
    /// text must stay.
    pub fn partial(&mut self, text: &str, segment_end: bool) -> Result<()> {
        if text.len().saturating_add(self.settled.len()) >= MAX_TEXT_BYTES {
            return Err(Error::TooLarge {
                what: "the text",
                limit: MAX_TEXT_BYTES,
            });
        }
        let new = clean(text).trim().to_owned();
        if restarted(&self.live, &new) {
            self.settle();
        }
        if self.live.is_empty()
            && let Some((start, ended)) = &self.ended
            && new.starts_with(ended.as_str())
        {
            // The same utterance goes on.
            self.settled.truncate(*start);
            self.ended = None;
        }
        self.live = new;
        if segment_end {
            self.settle();
        }
        Ok(())
    }

    /// All words heard so far.
    pub fn text(&self) -> String {
        let join = joiner(self.settled.chars().next_back(), self.live.chars().next());
        format!("{}{join}{}", self.settled, self.live)
    }

    /// Keeps the live words: what comes next is after them.
    fn settle(&mut self) {
        if self.live.is_empty() {
            return;
        }
        let start = self.settled.len();
        self.settled = self.text();
        self.ended = Some((start, std::mem::take(&mut self.live)));
    }
}

/// True when `new` is no later form of `old`: a recognizer changes words, but
/// it does not drop half of what it heard and begin with other words.
fn restarted(old: &str, new: &str) -> bool {
    let shared = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a.to_lowercase().eq(b.to_lowercase()))
        .count();
    let (before, after) = (old.chars().count(), new.chars().count());
    // A short text can turn into anything.
    before >= 8 && after > 0 && after * 2 <= before && shared * 2 < after.max(2)
}

/// What goes between dictated text and the characters beside it: one space
/// between words, and nothing beside a script that writes no spaces.
pub fn joiner(before: Option<char>, after: Option<char>) -> &'static str {
    let (Some(before), Some(after)) = (before, after) else {
        return "";
    };
    let together = before.is_whitespace()
        || after.is_whitespace()
        || without_spaces(before)
        || without_spaces(after)
        || "([{<@#$~/\\-_=“‘«¿¡".contains(before)
        || ".,;:!?)]}>%”’»…،؛؟".contains(after);
    if together { "" } else { " " }
}

/// Scripts that put no space between words. Korean does, so it is not here.
fn without_spaces(c: char) -> bool {
    matches!(u32::from(c),
        // Thai and Lao, Myanmar, Khmer.
        0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF
        // CJK radicals and punctuation, kana, Bopomofo.
        | 0x2E80..=0x312F | 0x3190..=0x31FF
        // Enclosed CJK, Han, full-width and half-width forms.
        | 0x3200..=0x9FFF | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF9F
        | 0x1B000..=0x1B16F | 0x20000..=0x3FFFF)
}

/// Chooses the recognizer's language: the last choice, then the iPad's order.
/// The answer is one of `supported`, as it is written there.
pub fn choose_locale(
    preferred: &[String],
    supported: &[String],
    last: Option<&str>,
) -> Option<String> {
    let mut supported: Vec<(Tag, &String)> = supported
        .iter()
        .take(MAX_SUPPORTED)
        .filter_map(|name| Some((Tag::read(name)?, name)))
        .collect();
    // The recognizer gives its list in no order.
    supported.sort_by_key(|(_, name)| *name);
    let exact = |want: &Tag| supported.iter().find(|(tag, _)| tag.same(want));
    let near = |want: &Tag| {
        let region = want.likely_region();
        let mut family = supported
            .iter()
            .filter(|(tag, _)| tag.language == want.language);
        family
            .clone()
            .find(|(tag, _)| tag.region == region)
            .or_else(|| family.next())
    };
    last.and_then(Tag::read)
        .and_then(|want| exact(&want))
        .or_else(|| {
            preferred
                .iter()
                .take(MAX_PREFERRED)
                .filter_map(|name| Tag::read(name))
                .find_map(|want| exact(&want).or_else(|| near(&want)))
        })
        .map(|(_, name)| (*name).clone())
}

/// The parts of a language tag, in lower case.
struct Tag {
    language: String,
    script: Option<String>,
    region: Option<String>,
}

impl Tag {
    fn read(name: &str) -> Option<Self> {
        if name.len() > MAX_TAG_BYTES {
            return None;
        }
        let name = name.to_ascii_lowercase();
        let mut parts = name.split(['-', '_', '@']);
        let language = parts.next().filter(|part| !part.is_empty())?.to_owned();
        let (mut script, mut region) = (None, None);
        for part in parts {
            match part.len() {
                4 if script.is_none() && region.is_none() => script = Some(part.to_owned()),
                2 | 3 if region.is_none() => region = Some(part.to_owned()),
                // An extension follows; it does not name the language.
                _ => break,
            }
        }
        Some(Self {
            language,
            script,
            region,
        })
    }

    /// The same language and region. A script counts only if both have one.
    fn same(&self, other: &Self) -> bool {
        self.language == other.language
            && self.region.is_some()
            && self.region == other.region
            && (self.script.is_none() || other.script.is_none() || self.script == other.script)
    }

    /// The region most people mean when the recognizer lacks theirs.
    fn likely_region(&self) -> Option<String> {
        let region = match self.language.as_str() {
            "en" => "us",
            "ja" => "jp",
            "ko" => "kr",
            "zh" if self.script.as_deref() == Some("hant") => "tw",
            "zh" => "cn",
            "pt" => "br",
            "ar" => "sa",
            "he" => "il",
            "hi" => "in",
            "uk" => "ua",
            "vi" => "vn",
            language => language,
        };
        Some(region.to_owned())
    }
}
