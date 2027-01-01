//! An address of the host for Safari. The person decides from what the card
//! shows, so the card shows the very text that is opened, all of it, and the
//! name of the computer it leads to for itself.
use std::ops::Range;
use url::Url;

/// Longer than addresses for signing in, and short enough to be looked through.
const MAX_LENGTH: usize = 2048;

/// Reorders the letters around it: an address could look like another one.
pub(crate) fn reorders(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Takes no place, so nobody sees that it is there.
pub(crate) fn is_unseen(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{200b}'..='\u{200d}' | '\u{2060}'..='\u{2064}' | '\u{feff}')
}

/// An address that may be offered. Only ASCII is left of it: other letters are
/// written as Safari would send them, so none can look like another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Address {
    whole: String,
    site: String,
}

impl Address {
    /// `None` for anything but https, for one with a user name, which could pass
    /// for the site, and for one that is too long to be looked through.
    pub(crate) fn new(text: &str) -> Option<Self> {
        let odd = |c: char| c.is_control() || c.is_whitespace() || reorders(c) || is_unseen(c);
        if !text.starts_with("https://") || text.contains(odd) {
            return None;
        }
        // The rules of browsers, where a backslash is a slash and a host can be
        // written in many ways.
        let url = Url::parse(text).ok()?;
        let is_plain = url.scheme() == "https"
            && url.username().is_empty()
            && url.password().is_none()
            && url.as_str().len() <= MAX_LENGTH;
        let site = url.host_str().filter(|site| is_plain && !site.is_empty())?;
        Some(Self {
            site: site.to_owned(),
            whole: url.into(),
        })
    }

    /// What Safari opens.
    pub(crate) fn whole(&self) -> &str {
        &self.whole
    }

    /// The computer it leads to.
    pub(crate) fn site(&self) -> &str {
        &self.site
    }

    /// The end of [`site`](Self::site) that somebody has registered. What stands
    /// before it is chosen by its owner.
    ///
    /// Two names, or three under a country's own second level as in
    /// `example.co.jp`. Without the public list of such endings this is a guess,
    /// so it only decides what stands out; all of the site is always shown.
    pub(crate) fn registered(&self) -> Range<usize> {
        let whole = 0..self.site.len();
        if !self.site.contains(|c: char| c.is_ascii_alphabetic()) || self.site.starts_with('[') {
            return whole;
        }
        let names: Vec<&str> = self.site.trim_end_matches('.').rsplit('.').collect();
        let count = match names.as_slice() {
            [country, second, ..] if country.len() == 2 && second.len() <= 3 => 3,
            _ => 2,
        };
        let taken = names.iter().take(count);
        let length = taken.map(|name| name.len() + 1).sum::<usize>() - 1;
        let dots = self.site.len() - self.site.trim_end_matches('.').len();
        self.site.len().saturating_sub(length + dots)..self.site.len()
    }
}

#[cfg(test)]
#[path = "address_tests.rs"]
mod tests;
