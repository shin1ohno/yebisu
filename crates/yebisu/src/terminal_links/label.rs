//! Whether the words of a link pass for the address of another site. A link
//! in a pane shows its real address first (`preview.rs`, `menu.rs`); one in a
//! mod's text opens at the tap, so there such words are no link.
use super::{Target, plain};

/// The longest scheme and host read in words; a longer one is no real site.
const MAX_SITE_BYTES: usize = 1024;

/// Whether `words` hold a web address whose site is not the one `url` opens.
pub(crate) fn names_another_site(words: &str, url: &str) -> bool {
    // Neither the case of a letter nor a character nobody sees sets it apart.
    let shown: String = words.chars().filter(|c| !plain::unseen(*c)).collect();
    let shown = shown.to_lowercase();
    let url = url.to_lowercase();
    let mut addresses = shown.match_indices("http").filter_map(|(at, _)| {
        let rest = shown.get(at..)?;
        let after = rest
            .strip_prefix("http://")
            .or_else(|| rest.strip_prefix("https://"))?;
        // Only the site is read: the words may be long and full of addresses.
        let start = rest.len() - after.len();
        let head = after.get(..after.floor_char_boundary(MAX_SITE_BYTES))?;
        rest.get(..start + head.find(['/', '?', '#']).unwrap_or(head.len()))
    });
    addresses.any(|address| {
        let named = address.get(..plain::address_end(address));
        // A sentence's end, or cut short by its author.
        let named = named.map(|named| named.trim_end_matches(['…', '.']));
        let named = named.and_then(plain::web).map(plain::target);
        let Some(Target::Web(named)) = named else {
            return true;
        };
        site(&named) != site(&url)
    })
}

fn site(url: &str) -> Option<&str> {
    let host = plain::host(url)?;
    Some(host.strip_prefix("www.").unwrap_or(host))
}
